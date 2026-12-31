mod archive;
mod manifest;
mod signature;

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, ensure};

use crate::arch::{self, InstructionSet, MANIFEST_URL};
use crate::loader::FileMap;
use crate::log;
use crate::splash::Splash;
use crate::update;

const MANIFEST_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(1800);
const LARGEST_APK: u64 = 1 << 30;
const LIBRARY: &str = "libroblox.so";
const ASSETS: &str = "assets/";
const PACKAGE: &str = "com.roblox.client";
const PACKAGE_MANIFEST: &str = "AndroidManifest.xml";
const LARGEST_MANIFEST: u64 = 16 << 20;
const VERSION_FILE: &str = "version";
const APKS: &str = ".apks";
const PARTIAL: &str = ".partial";
const VERSIONS_KEPT: usize = 2;

const DOWNLOADED: f32 = 0.85;
const VERIFIED: f32 = 0.9;

struct Offer {
    version_code: u64,
    base_url: String,
    library_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version_code: u64,
    pub version: String,
    pub library: PathBuf,
    instructions: InstructionSet,
    installed_at: SystemTime,
}

fn parse_offer(body: &str) -> Result<Offer> {
    let offer: serde_json::Value = serde_json::from_str(body).context("the manifest server's answer is not JSON")?;
    let url = |value: &serde_json::Value| value.as_str().filter(|url| url.starts_with("https://")).map(str::to_owned).context("the manifest server gave no secure download link");
    Ok(Offer {
        version_code: offer["versionCode"].as_u64().context("the manifest server gave no Roblox version")?,
        base_url: url(&offer["base"])?,
        library_url: url(&offer["config"]["url"])?,
    })
}

fn latest_offer() -> Result<Offer> {
    let mut response = update::agent(MANIFEST_TIMEOUT).get(MANIFEST_URL).call().context("could not ask the manifest server for Roblox")?;
    parse_offer(&response.body_mut().read_to_string()?)
}

fn root() -> PathBuf {
    crate::device::data_dir().join("roblox")
}

fn directory_name(version_code: u64, instructions: InstructionSet) -> String {
    if instructions.is_native() { version_code.to_string() } else { format!("{version_code}-{}", instructions.android_abi()) }
}

fn parse_directory_name(name: &str) -> Option<(u64, InstructionSet)> {
    let version_code = name.split('-').next()?.parse().ok()?;
    let instructions = InstructionSet::all_that_run_here().find(|&instructions| directory_name(version_code, instructions) == name)?;
    Some((version_code, instructions))
}

fn installed_in(root: &Path) -> Vec<Installed> {
    let mut found: Vec<Installed> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let library = entry.path().join(LIBRARY);
            let version_file = entry.path().join(VERSION_FILE);
            let (version_code, instructions) = parse_directory_name(entry.file_name().to_str()?)?;
            Some(Installed {
                version_code,
                instructions,
                version: fs::read_to_string(&version_file).ok()?,
                library: library.is_file().then_some(library)?,
                installed_at: version_file.metadata().ok()?.modified().ok()?,
            })
        })
        .collect();
    found.sort_by_key(|installed| std::cmp::Reverse((installed.installed_at, installed.version_code)));
    found
}

pub fn current() -> Option<Installed> {
    installed_in(&root()).into_iter().next()
}

pub fn chosen(use_previous: bool) -> Option<Installed> {
    choose(installed_in(&root()), use_previous)
}

fn choose(installed: Vec<Installed>, use_previous: bool) -> Option<Installed> {
    let wanted = if use_previous { installed.len().min(VERSIONS_KEPT).saturating_sub(1) } else { 0 };
    installed.into_iter().nth(wanted)
}

pub fn update_available() -> Result<bool> {
    let offer = latest_offer()?;
    Ok(current().is_some_and(|installed| installed.instructions.is_native() && offer.version_code > installed.version_code))
}

fn download(offer: &Offer, directory: &Path, splash: &Splash) -> Result<[PathBuf; 2]> {
    let agent = update::agent(DOWNLOAD_TIMEOUT);
    let open = |url: &str| agent.get(url).call().context("Google Play refused the download; try again in a few minutes");
    let mut responses = [open(&offer.base_url)?, open(&offer.library_url)?];
    let sizes = responses.each_ref().map(|response| response.body().content_length());
    let total = sizes[0].zip(sizes[1]).map(|(base, library)| base + library);
    let files = ["base.apk", "library.apk"].map(|name| directory.join(name));
    let mut finished = 0;
    for ((response, path), size) in responses.iter_mut().zip(&files).zip(sizes) {
        let mut file = File::create(path).with_context(|| format!("writing {}", path.display()))?;
        let part = size.zip(total).map_or(0.0, |(size, total)| size as f32 / total.max(1) as f32);
        let before = total.map_or(0.0, |total| finished as f32 / total.max(1) as f32);
        let mut reader = response.body_mut().as_reader().take(LARGEST_APK + 1);
        let written = update::copy_reporting(&mut reader, &mut file, size, &|fraction| splash.set_progress((before + part * fraction) * DOWNLOADED)).context("downloading Roblox")?;
        ensure!(written <= LARGEST_APK, "the download is far larger than Roblox");
        ensure!(size.is_none_or(|size| size == written), "the download stopped early; try again");
        finished += written;
    }
    Ok(files)
}

fn library_entry(instructions: InstructionSet) -> String {
    format!("lib/{}/{LIBRARY}", instructions.android_abi())
}

struct Apk {
    content: FileMap,
    package: manifest::Package,
    libraries: Vec<InstructionSet>,
}

impl Apk {
    fn open(path: &Path) -> Result<Apk> {
        let content = FileMap::open(path)?;
        let entries = archive::entries(&content)?;
        let xml = entries.iter().find(|entry| entry.name == PACKAGE_MANIFEST).with_context(|| format!("{} is not an APK", path.display()))?;
        let package = manifest::parse(&xml.read(LARGEST_MANIFEST)?).with_context(|| format!("reading {}", path.display()))?;
        ensure!(package.name == PACKAGE, "{} is {}, not Roblox", path.display(), package.name);
        let libraries = InstructionSet::all_that_run_here().filter(|&instructions| entries.iter().any(|entry| entry.name == library_entry(instructions))).collect();
        Ok(Apk { content, package, libraries })
    }
}

struct Pair {
    base: Apk,
    split: Option<Apk>,
    instructions: InstructionSet,
}

impl Pair {
    fn from(apks: Vec<Apk>) -> Result<Pair> {
        let (mut splits, mut bases): (Vec<_>, Vec<_>) = apks.into_iter().partition(|apk| apk.package.is_split);
        ensure!(bases.len() < 2, "there is more than one Roblox version here; choose one");
        let base = bases.pop().context("the main Roblox APK is missing; only a split was given")?;
        let instructions = InstructionSet::all_that_run_here()
            .find(|instructions| std::iter::once(&base).chain(&splits).any(|apk| apk.libraries.contains(instructions)))
            .with_context(|| format!("there is no {} Roblox library here; these APKs are for another kind of processor", arch::NAME))?;
        let split = if base.libraries.contains(&instructions) { None } else { splits.iter().position(|apk| apk.libraries.contains(&instructions)).map(|index| splits.swap_remove(index)) };
        ensure!(split.as_ref().is_none_or(|split| split.package.version_code == base.package.version_code), "the APKs are from different Roblox versions");
        Ok(Pair { base, split, instructions })
    }

    fn verify(&self) -> Result<()> {
        for apk in std::iter::once(&self.base).chain(&self.split) {
            signature::verify_roblox(&apk.content).context("the APK was refused")?;
        }
        Ok(())
    }

    fn unpack(&self, directory: &Path, progress: &dyn Fn(f32)) -> Result<()> {
        let entries = archive::entries(&self.split.as_ref().unwrap_or(&self.base).content)?;
        entries.iter().find(|entry| entry.name == library_entry(self.instructions)).with_context(|| format!("the APK has no {} Roblox library", self.instructions.android_abi()))?.unpack_into(directory, LIBRARY)?;
        let entries = archive::entries(&self.base.content)?;
        let assets: Vec<_> = entries.iter().filter(|entry| entry.name.starts_with(ASSETS) && !entry.name.ends_with('/')).collect();
        ensure!(!assets.is_empty(), "the APK has no Roblox assets");
        for (index, asset) in assets.iter().enumerate() {
            asset.unpack_into(directory, asset.name)?;
            if index % 64 == 0 {
                progress(index as f32 / assets.len() as f32);
            }
        }
        Ok(())
    }
}

fn is_apk_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".apk")
}

fn apks_in(source: &Path, unpacked: &Path) -> Result<Vec<PathBuf>> {
    if source.is_dir() {
        let mut files = Vec::new();
        for entry in fs::read_dir(source).with_context(|| format!("opening {}", source.display()))? {
            let path = entry?.path();
            if path.is_file() && path.to_str().is_some_and(is_apk_name) {
                files.push(path);
            }
        }
        ensure!(!files.is_empty(), "{} has no .apk files", source.display());
        return Ok(files);
    }
    let content = FileMap::open(source)?;
    let entries = archive::entries(&content).with_context(|| format!("reading {}", source.display()))?;
    if entries.iter().any(|entry| entry.name == PACKAGE_MANIFEST) {
        return Ok(vec![source.to_path_buf()]);
    }
    let mut files = Vec::new();
    for (index, entry) in entries.iter().filter(|entry| is_apk_name(entry.name)).enumerate() {
        let name = format!("{index}.apk");
        entry.unpack_into(unpacked, &name)?;
        files.push(unpacked.join(name));
    }
    ensure!(!files.is_empty(), "{} has no APKs inside", source.display());
    Ok(files)
}

fn remove_if_present(directory: &Path) -> Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error).with_context(|| format!("removing {}", directory.display())),
        _ => Ok(()),
    }
}

fn remove_old_versions(root: &Path) -> Result<()> {
    for old in installed_in(root).iter().skip(VERSIONS_KEPT) {
        remove_if_present(&root.join(directory_name(old.version_code, old.instructions)))?;
        log!("install: removed Roblox {}", old.version);
    }
    Ok(())
}

fn with_partial_directory(work: impl FnOnce(&Path, &Path) -> Result<()>) -> Result<()> {
    let _lock = crate::launcher::lock_data(true)?;
    let root = root();
    let partial = root.join(PARTIAL);
    remove_if_present(&partial)?;
    fs::create_dir_all(partial.join(APKS)).with_context(|| format!("creating {}", partial.display()))?;
    let outcome = work(&root, &partial);
    let _ = remove_if_present(&partial);
    outcome
}

fn download_latest(splash: &Splash) -> Result<()> {
    splash.set_status("looking for the latest Roblox");
    let offer = latest_offer()?;
    if let Some(installed) = current().filter(|installed| installed.instructions.is_native() && installed.version_code >= offer.version_code) {
        splash.set_status(&format!("Roblox {} is the latest version", installed.version));
        return Ok(());
    }
    with_partial_directory(|root, partial| {
        if let Some(installed) = installed_in(root).into_iter().find(|installed| installed.instructions.is_native() && installed.version_code == offer.version_code) {
            File::options().write(true).open(installed.library.with_file_name(VERSION_FILE))?.set_modified(SystemTime::now())?;
            splash.set_status(&format!("Roblox {} is in use again", installed.version));
            return Ok(());
        }
        splash.set_status("downloading Roblox from Google Play");
        let files = download(&offer, &partial.join(APKS), splash)?;
        install_files(&files, root, partial, splash)
    })
}

fn install_own(sources: &[PathBuf], splash: &Splash) -> Result<()> {
    with_partial_directory(|root, partial| {
        splash.set_status("reading your APKs");
        let mut files = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            files.extend(apks_in(source, &partial.join(APKS).join(index.to_string()))?);
        }
        install_files(&files, root, partial, splash)
    })
}

fn install_files(files: &[PathBuf], root: &Path, partial: &Path, splash: &Splash) -> Result<()> {
    splash.set_status("checking Roblox's signature");
    let pair = Pair::from(files.iter().map(|file| Apk::open(file)).collect::<Result<_>>()?)?;
    pair.verify()?;
    splash.set_progress(VERIFIED);
    splash.set_status("unpacking Roblox");
    pair.unpack(partial, &|fraction| splash.set_progress(VERIFIED + (1.0 - VERIFIED) * fraction))?;
    let version = crate::device::library_version(&partial.join(LIBRARY)).context("the APK has no Roblox version")?;
    remove_if_present(&partial.join(APKS))?;
    fs::write(partial.join(VERSION_FILE), &version)?;
    let finished = root.join(directory_name(pair.base.package.version_code, pair.instructions));
    remove_if_present(&finished)?;
    fs::rename(partial, &finished).with_context(|| format!("moving Roblox to {}", finished.display()))?;
    remove_old_versions(root)?;
    splash.set_progress(1.0);
    splash.set_status(&format!("Roblox {version} is installed"));
    Ok(())
}

pub fn run_command(sources: &[PathBuf]) -> Result<()> {
    let splash = Splash::start("preparing to install Roblox");
    let outcome = if sources.is_empty() { download_latest(&splash) } else { install_own(sources, &splash) };
    match outcome {
        Ok(()) => {
            drop(splash);
            if !crate::launcher::is_child() && let Some(installed) = current() {
                println!("Roblox {} is ready in {}", installed.version, root().display());
            }
            Ok(())
        }
        Err(error) => {
            splash.fail(&format!("{error:#}"));
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_version(root: &Path, code: &str, age: u64) {
        fs::create_dir_all(root.join(code)).unwrap();
        fs::write(root.join(code).join(LIBRARY), "").unwrap();
        let version = File::create(root.join(code).join(VERSION_FILE)).unwrap();
        version.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
    }

    #[test]
    fn the_last_two_installed_versions_stay_whatever_their_number() {
        let root = std::env::temp_dir().join(format!("tetra-versions-{}", std::process::id()));
        assert!(installed_in(&root).is_empty());
        for (code, age) in [("30000", 90), ("25104", 60), ("24086", 0), (PARTIAL, 0)] {
            add_version(&root, code, age);
        }
        fs::create_dir_all(root.join("99999")).unwrap();
        let codes = |root: &Path| installed_in(root).iter().map(|installed| installed.version_code).collect::<Vec<_>>();
        assert_eq!(codes(&root), [24086, 25104, 30000]);
        remove_old_versions(&root).unwrap();
        assert_eq!(codes(&root), [24086, 25104]);
        assert_eq!(choose(installed_in(&root), false).unwrap().version_code, 24086);
        assert_eq!(choose(installed_in(&root), true).unwrap().version_code, 25104);
        fs::remove_dir_all(root.join("25104")).unwrap();
        assert_eq!(choose(installed_in(&root), true).unwrap().version_code, 24086);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_translated_build_is_kept_apart_from_the_native_one_with_the_same_number() {
        let root = std::env::temp_dir().join(format!("tetra-translated-{}", std::process::id()));
        add_version(&root, "27600", 60);
        add_version(&root, "27600-arm64-v8a", 0);
        let found: Vec<_> = installed_in(&root).iter().map(|installed| (installed.version_code, installed.instructions)).collect();
        let translated = (!InstructionSet::Arm64.is_native() && InstructionSet::Arm64.runs_here()).then_some((27600, InstructionSet::Arm64));
        assert_eq!(found, translated.into_iter().chain([(27600, arch::NATIVE)]).collect::<Vec<_>>());
        fs::remove_dir_all(&root).unwrap();
    }

    fn apk(is_split: bool, libraries: &[InstructionSet]) -> Apk {
        let content = FileMap::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/install/testdata/signed.apk")).unwrap();
        let package = manifest::Package { name: PACKAGE.into(), version_code: 25104, is_split };
        Apk { content, package, libraries: libraries.to_vec() }
    }

    #[test]
    fn the_library_comes_from_the_main_apk_or_a_split_and_a_native_one_is_preferred() {
        let (native, arm64) = (arch::NATIVE, InstructionSet::Arm64);
        let chosen = |apks| Pair::from(apks).map(|pair| (pair.instructions, pair.split.is_some()));
        assert_eq!(chosen(vec![apk(false, &[arm64])]).ok(), arm64.runs_here().then_some((arm64, false)));
        assert_eq!(chosen(vec![apk(false, &[]), apk(true, &[native])]).unwrap(), (native, true));
        assert_eq!(chosen(vec![apk(true, &[native]), apk(false, &[]), apk(true, &[]), apk(true, &[arm64])]).unwrap(), (native, true));
        assert!(chosen(vec![apk(false, &[]), apk(true, &[])]).is_err());
    }

    #[test]
    fn an_offer_needs_a_version_and_secure_links() {
        let offer = parse_offer(r#"{"versionCode":25104,"base":"https://a/","config":{"name":"config.x86_64","url":"https://b/"}}"#).unwrap();
        assert_eq!((offer.version_code, offer.library_url.as_str()), (25104, "https://b/"));
        for wrong in ["", "{}", r#"{"error":"not found"}"#, r#"{"versionCode":1,"base":"http://a/","config":{"url":"https://b/"}}"#] {
            assert!(parse_offer(wrong).is_err(), "{wrong}");
        }
    }
}
