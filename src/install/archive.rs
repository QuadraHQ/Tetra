use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path};

use anyhow::{Context, Result, ensure};
use flate2::read::DeflateDecoder;

const END_RECORD: &[u8] = b"PK\x05\x06";
const END_RECORD_SIZE: usize = 22;
const LONGEST_COMMENT: usize = 0xffff;
const DIRECTORY_ENTRY: &[u8] = b"PK\x01\x02";
const DIRECTORY_ENTRY_SIZE: usize = 46;
const LOCAL_HEADER_SIZE: usize = 30;
const STORED: usize = 0;
const DEFLATED: usize = 8;

pub struct Entry<'a> {
    pub name: &'a str,
    method: usize,
    size: u64,
    content: &'a [u8],
}

fn field<const SIZE: usize>(bytes: &[u8], at: usize) -> Result<usize> {
    let bytes = at.checked_add(SIZE).and_then(|end| bytes.get(at..end)).context("the APK's file list is damaged")?;
    Ok(bytes.iter().rev().fold(0, |value, byte| value << 8 | *byte as usize))
}

pub fn entries(apk: &[u8]) -> Result<Vec<Entry<'_>>> {
    let last = apk.len().checked_sub(END_RECORD_SIZE).context("the file is too small to be an APK")?;
    let end = (last.saturating_sub(LONGEST_COMMENT)..=last).rev().find(|&at| apk[at..].starts_with(END_RECORD)).context("the file is not an APK or a complete bundle")?;
    let count = field::<2>(apk, end + 10)?;
    let mut at = field::<4>(apk, end + 16)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        ensure!(apk.get(at..at + 4) == Some(DIRECTORY_ENTRY), "the APK's file list is damaged");
        let (name_length, extra, comment) = (field::<2>(apk, at + 28)?, field::<2>(apk, at + 30)?, field::<2>(apk, at + 32)?);
        let name = apk.get(at + DIRECTORY_ENTRY_SIZE..at + DIRECTORY_ENTRY_SIZE + name_length).context("the APK's file list is damaged")?;
        let local = field::<4>(apk, at + 42)?;
        let start = local + LOCAL_HEADER_SIZE + field::<2>(apk, local + 26)? + field::<2>(apk, local + 28)?;
        entries.push(Entry {
            name: std::str::from_utf8(name).context("the APK has an unreadable file name")?,
            method: field::<2>(apk, at + 10)?,
            size: field::<4>(apk, at + 24)? as u64,
            content: apk.get(start..start + field::<4>(apk, at + 20)?).context("the APK's file list is damaged")?,
        });
        at += DIRECTORY_ENTRY_SIZE + name_length + extra + comment;
    }
    Ok(entries)
}

impl Entry<'_> {
    pub fn read(&self, limit: u64) -> Result<Vec<u8>> {
        ensure!(self.size <= limit, "{} is unexpectedly large", self.name);
        let mut bytes = Vec::new();
        self.reader()?.take(self.size).read_to_end(&mut bytes).with_context(|| format!("unpacking {}", self.name))?;
        Ok(bytes)
    }

    fn reader(&self) -> Result<Box<dyn Read + '_>> {
        match self.method {
            STORED => Ok(Box::new(self.content)),
            DEFLATED => Ok(Box::new(DeflateDecoder::new(self.content))),
            _ => anyhow::bail!("{} uses an unsupported compression", self.name),
        }
    }

    pub fn unpack_into(&self, directory: &Path, relative: &str) -> Result<()> {
        let relative = Path::new(relative);
        ensure!(relative.components().all(|part| matches!(part, Component::Normal(_))), "the APK has an unsafe file name: {}", self.name);
        let target = directory.join(relative);
        fs::create_dir_all(target.parent().context("the APK has an unnamed file")?)?;
        let mut file = File::create(&target).with_context(|| format!("writing {}", target.display()))?;
        let written = io::copy(&mut self.reader()?.take(self.size + 1), &mut file).with_context(|| format!("unpacking {}", self.name))?;
        ensure!(written == self.size, "{} unpacked to the wrong size", self.name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APK: &[u8] = include_bytes!("testdata/signed.apk");

    #[test]
    fn stored_and_compressed_files_unpack_and_escapes_are_refused() {
        let directory = std::env::temp_dir().join(format!("tetra-unpack-{}", std::process::id()));
        let entries = entries(APK).unwrap();
        let find = |name: &str| entries.iter().find(|entry| entry.name == name).unwrap();
        find("assets/content/repeated.txt").unpack_into(&directory, "content/repeated.txt").unwrap();
        find("lib/x86_64/libroblox.so").unpack_into(&directory, "libroblox.so").unwrap();
        assert_eq!(fs::read_to_string(directory.join("content/repeated.txt")).unwrap(), "tetra ".repeat(200));
        assert_eq!(fs::read(directory.join("libroblox.so")).unwrap(), b"library");
        for name in ["../escape", "/escape", "content/../../escape", ""] {
            assert!(find("lib/x86_64/libroblox.so").unpack_into(&directory, name).is_err(), "{name}");
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
