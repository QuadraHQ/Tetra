use std::fs::File;
use std::ops::Deref;
use std::os::fd::AsRawFd;
use std::path::Path;

use anyhow::{Context, Result, bail};

pub struct FileMap {
    address: *mut libc::c_void,
    length: usize,
}

impl FileMap {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::new(&file).with_context(|| format!("mapping {}", path.display()))
    }

    pub fn new(file: &File) -> Result<Self> {
        let length = file.metadata()?.len() as usize;
        if length == 0 {
            bail!("the file is empty");
        }
        let address = unsafe { libc::mmap(std::ptr::null_mut(), length, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        if address == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self { address, length })
    }
}

impl Deref for FileMap {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.address.cast(), self.length) }
    }
}

impl Drop for FileMap {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.address, self.length) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mapped_file_reads_the_same_as_the_file() {
        let path = std::env::current_exe().unwrap();
        assert!(*FileMap::open(&path).unwrap() == *std::fs::read(&path).unwrap());
        assert!(FileMap::open(Path::new("/dev/null")).is_err());
    }
}
