use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Result;

const DIRECTORY: &str = "translation";
const RECORD: usize = size_of::<u32>();

struct Library {
    addresses: Range<u64>,
    remembered: HashSet<u64>,
    file: File,
}

static LIBRARIES: Mutex<Vec<Library>> = Mutex::new(Vec::new());

fn open(name: &str, code: &[u8]) -> Result<(File, Vec<u8>)> {
    let directory = crate::directories::cache_home().join(crate::directories::NAME).join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    let mut hasher = DefaultHasher::new();
    code.hash(&mut hasher);
    open_file(&directory.join(format!("{name}-{:016x}", hasher.finish())))
}

fn open_file(path: &Path) -> Result<(File, Vec<u8>)> {
    let mut known = fs::read(path).unwrap_or_default();
    known.truncate(known.len() / RECORD * RECORD);
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    file.set_len(known.len() as u64)?;
    Ok((file, known))
}

pub fn recall(name: &str, addresses: Range<u64>) -> Vec<u64> {
    let code = unsafe { std::slice::from_raw_parts(addresses.start as *const u8, (addresses.end - addresses.start) as usize) };
    let (file, known) = match open(name, code) {
        Ok(found) => found,
        Err(error) => {
            crate::log!("translation: what {name} needs will not be remembered ({error:#})");
            return Vec::new();
        }
    };
    let mut remembered = HashSet::new();
    let entries = known
        .as_chunks::<RECORD>()
        .0
        .iter()
        .map(|record| addresses.start + u32::from_le_bytes(*record) as u64)
        .filter(|entry| entry % 4 == 0 && addresses.contains(entry) && remembered.insert(*entry))
        .collect();
    LIBRARIES.lock().unwrap_or_else(|e| e.into_inner()).push(Library { addresses, remembered, file });
    entries
}

pub fn remember(address: u64) {
    let mut libraries = LIBRARIES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(library) = libraries.iter_mut().find(|library| library.addresses.contains(&address))
        && library.remembered.insert(address)
    {
        let _ = library.file.write_all(&((address - library.addresses.start) as u32).to_le_bytes());
    }
}
