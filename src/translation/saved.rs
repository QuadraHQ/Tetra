use std::cmp::Reverse;
use std::ffi::CString;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::hash::Hasher;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use microlift::core::fingerprint::StableHasher;
use microlift::core::symbol::HostSymbol;
use microlift::image::RegionObject;
use microlift::image::file::Writer;
use microlift::runtime::Translation;
use microlift::runtime::image::{MappedImage, SymbolResolver};

use super::digest::{self, Digest};
use super::placement;
use crate::loader::FileMap;

const MOST_IMAGES: usize = 16;
const IMAGES_KEPT_WHEN_THERE_ARE_MORE: usize = 4;
pub const FIRST_SAVE_AFTER: Duration = Duration::from_secs(30);
const CHECKED_BY_THE_SEAL: u64 = 0;
const WRITABLE_BY_OTHERS: u32 = 0o022;
const ONLY_FOR_THIS_USER: u32 = 0o600;
const ONLY_OPENED_BY_THIS_USER: u32 = 0o700;

#[derive(Clone, Copy, PartialEq)]
struct Source {
    length: u64,
    digest: u64,
}

impl Source {
    const SIZE: usize = 2 * size_of::<u64>();

    fn of(code: &[u8]) -> Source {
        let mut hasher = StableHasher::new();
        hasher.write(code);
        Source { length: code.len() as u64, digest: hasher.finish() }
    }

    fn encode(self) -> [u8; Self::SIZE] {
        (self.length as u128 | (self.digest as u128) << u64::BITS).to_le_bytes()
    }

    fn decode(bytes: [u8; Self::SIZE]) -> Source {
        let both = u128::from_le_bytes(bytes);
        Source { length: both as u64, digest: (both >> u64::BITS) as u64 }
    }

    unsafe fn is_at(self, address: u64) -> bool {
        Source::of(unsafe { std::slice::from_raw_parts(address as *const u8, self.length as usize) }) == self
    }
}

pub struct NewRegion {
    object: RegionObject,
    source: Source,
}

impl NewRegion {
    pub fn new(object: RegionObject, code: &[u8]) -> NewRegion {
        NewRegion { object, source: Source::of(code) }
    }
}

struct Host {
    slide: u64,
}

impl SymbolResolver for Host {
    fn resolve(&self, symbol: &HostSymbol) -> Option<usize> {
        placement::address_of(symbol).map(|address| address as usize)
    }

    fn guest_slide(&self) -> u64 {
        self.slide
    }
}

struct Image {
    number: usize,
    mapped: MappedImage,
}

impl Image {
    fn open(path: &Path, identity: &Digest, slide: u64) -> Result<MappedImage> {
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file() && metadata.uid() == unsafe { libc::geteuid() }, "it belongs to someone else");
        ensure!(metadata.mode() & WRITABLE_BY_OTHERS == 0, "others can change it");
        let bytes = FileMap::new(&file)?;
        let (image, digest) = bytes.split_last_chunk().context("it is incomplete")?;
        ensure!(*digest == digest::seal(identity, image), "its contents are damaged or made for something else");
        let mut mapped = MappedImage::open(&file).map_err(|error| anyhow!("{error}"))?;
        mapped.bind(&Host { slide }).map_err(|error| anyhow!("{error}"))?;
        mapped.map_code().map_err(|error| anyhow!("{error}"))?;
        Ok(mapped)
    }

    fn load(&self, address: u64) -> Option<Translation> {
        let index = self.mapped.lookup(address)?;
        let source = Source::decode(*self.mapped.user().as_chunks().0.get(index as usize)?);
        let region = self.mapped.region(index).ok()??;
        unsafe { source.is_at(region.lift_base) }.then_some(region.translation)
    }
}

fn create_private(directory: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(ONLY_OPENED_BY_THIS_USER).create(directory).with_context(|| format!("creating {}", directory.display()))?;
    let metadata = fs::symlink_metadata(directory)?;
    ensure!(metadata.is_dir() && metadata.uid() == unsafe { libc::geteuid() }, "{} belongs to someone else", directory.display());
    fs::set_permissions(directory, Permissions::from_mode(ONLY_OPENED_BY_THIS_USER))?;
    Ok(())
}

pub fn folder_for(library: &Path, contents: &Digest) -> Result<PathBuf> {
    create_private(library)?;
    let folder = library.join(digest::short(contents));
    for other in fs::read_dir(library)?.flatten().map(|entry| entry.path()).filter(|path| *path != folder) {
        let _ = fs::remove_dir_all(&other);
    }
    create_private(&folder)?;
    Ok(folder)
}

pub struct Shelf {
    directory: PathBuf,
    identity: Digest,
}

impl Shelf {
    pub fn new(folder: &Path, identity: Digest) -> Shelf {
        Shelf { directory: folder.join("code"), identity }
    }

    fn path(&self, number: usize) -> PathBuf {
        self.directory.join(format!("{}{number}", self.prefix()))
    }

    fn prefix(&self) -> String {
        format!("{}.", digest::short(&self.identity))
    }

    fn number_of(&self, path: &Path) -> Option<usize> {
        path.file_name()?.to_str()?.strip_prefix(&self.prefix())?.parse().ok()
    }

    fn open(&self, slide: u64) -> Vec<Image> {
        let mut images = Vec::new();
        for path in fs::read_dir(&self.directory).into_iter().flatten().flatten().map(|entry| entry.path()) {
            let Some(number) = self.number_of(&path) else {
                let _ = fs::remove_file(&path);
                continue;
            };
            match Image::open(&path, &self.identity, slide) {
                Ok(mapped) => images.push(Image { number, mapped }),
                Err(error) => {
                    crate::log!("translation: compiling again what {} held ({error:#})", path.display());
                    let _ = fs::remove_file(&path);
                }
            }
        }
        images.sort_by_key(|image| Reverse(image.mapped.region_count()));
        if images.len() > MOST_IMAGES {
            images.drain(IMAGES_KEPT_WHEN_THERE_ARE_MORE..).for_each(|image| {
                let _ = fs::remove_file(self.path(image.number));
            });
        }
        images
    }

    fn temporary_file(&self) -> Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_TMPFILE)
            .mode(ONLY_FOR_THIS_USER)
            .open(&self.directory)
            .with_context(|| format!("creating a file in {}", self.directory.display()))
    }

    fn save(&self, number: usize, regions: impl IntoIterator<Item = NewRegion>) -> Result<Summary> {
        let [out, metadata] = [self.temporary_file()?, self.temporary_file()?];
        let mut writer = Writer::new(out, metadata, CHECKED_BY_THE_SEAL, CHECKED_BY_THE_SEAL)?;
        let mut sources = Vec::new();
        for region in regions {
            writer.add(&region.object).map_err(|error| anyhow!("{error}"))?;
            sources.extend(region.source.encode());
        }
        let started = Instant::now();
        let count = writer.region_count();
        let mut file = writer.finish(&sources).map_err(|error| anyhow!("{error}"))?;
        let digest = digest::seal(&self.identity, &FileMap::new(&file)?);
        file.write_all(&digest)?;
        publish(&file, &self.path(number))?;
        Ok(Summary { regions: count, bytes: file.metadata()?.len(), finishing: started.elapsed() })
    }

    fn save_as_they_come(self, mut number: usize, mut wait: Duration, compiled: Receiver<NewRegion>) -> Result<()> {
        while let Ok(first) = compiled.recv() {
            let save_at = Instant::now() + wait;
            let rest = std::iter::from_fn(|| compiled.recv_timeout(save_at.saturating_duration_since(Instant::now())).ok());
            let Summary { regions, bytes, finishing } = self.save(number, std::iter::once(first).chain(rest))?;
            crate::log!("translation: saved {regions} compiled regions, {} KiB, finished in {} ms", bytes >> 10, finishing.as_millis());
            number += 1;
            wait *= 2;
        }
        Ok(())
    }
}

struct Summary {
    regions: u32,
    bytes: u64,
    finishing: Duration,
}

fn publish(file: &File, path: &Path) -> Result<()> {
    let unnamed = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    let name = CString::new(path.as_os_str().as_bytes())?;
    let status = unsafe { libc::linkat(libc::AT_FDCWD, unnamed.as_ptr(), libc::AT_FDCWD, name.as_ptr(), libc::AT_SYMLINK_FOLLOW) };
    ensure!(status == 0, "naming {}: {}", path.display(), std::io::Error::last_os_error());
    Ok(())
}

pub struct SavedCode {
    images: Vec<Image>,
    compiled: Sender<NewRegion>,
}

impl SavedCode {
    pub fn open(shelf: Shelf, slide: u64, first_save_after: Duration) -> Result<SavedCode> {
        create_private(&shelf.directory)?;
        let images = shelf.open(slide);
        let number = images.iter().map(|image| image.number + 1).max().unwrap_or(0);
        let (compiled, received) = mpsc::channel();
        std::thread::Builder::new()
            .name("translate-save".into())
            .spawn(move || {
                if let Err(error) = shelf.save_as_they_come(number, first_save_after, received) {
                    crate::log!("translation: compiled code is no longer saved ({error:#})");
                }
            })
            .expect("starting the thread that saves compiled code");
        Ok(SavedCode { images, compiled })
    }

    pub fn regions(&self) -> u32 {
        self.images.iter().map(|image| image.mapped.region_count()).sum()
    }

    pub fn holds(&self, address: u64) -> bool {
        self.images.iter().any(|image| image.mapped.lookup(address).is_some())
    }

    pub fn load(&self, address: u64) -> Option<Translation> {
        self.images.iter().find_map(|image| image.load(address))
    }

    pub fn add(&self, region: NewRegion) {
        let _ = self.compiled.send(region);
    }
}

#[cfg(test)]
pub mod tests;
