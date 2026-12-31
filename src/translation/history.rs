use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Result;

const RECORD: usize = size_of::<u32>();

struct Library {
    addresses: Range<u64>,
    remembered: HashSet<u64>,
    file: File,
}

static LIBRARIES: Mutex<Vec<Library>> = Mutex::new(Vec::new());

fn open(path: &Path) -> Result<(File, Vec<u8>)> {
    let mut known = fs::read(path).unwrap_or_default();
    known.truncate(known.len() / RECORD * RECORD);
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    file.set_len(known.len() as u64)?;
    Ok((file, known))
}

pub fn recall(path: &Path, addresses: Range<u64>) -> Vec<u64> {
    let (file, known) = match open(path) {
        Ok(found) => found,
        Err(error) => {
            crate::log!("translation: what this library needs will not be remembered ({error:#})");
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
