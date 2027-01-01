use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub const NAME: &str = "tetra";
const NAME_BEFORE_0_4: &str = "quadrahq-vr";
pub const RUNTIME_LOCK: &str = ".runtime.lock";
const REPLACED_MARK: &str = " (deleted)";

fn home(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback))
}

pub fn data_home() -> PathBuf {
    home("XDG_DATA_HOME", ".local/share")
}

pub fn config_home() -> PathBuf {
    home("XDG_CONFIG_HOME", ".config")
}

#[cfg(all(feature = "arm64-translation", target_arch = "x86_64"))]
pub fn cache_home() -> PathBuf {
    home("XDG_CACHE_HOME", ".cache")
}

fn installed_path(running: PathBuf) -> PathBuf {
    match running.to_str().and_then(|path| path.strip_suffix(REPLACED_MARK)) {
        Some(path) if !running.exists() => PathBuf::from(path),
        _ => running,
    }
}

pub fn executable() -> io::Result<PathBuf> {
    std::env::current_exe().map(installed_path)
}

fn in_use(directory: &Path) -> bool {
    let Ok(lock) = File::open(directory.join(RUNTIME_LOCK)) else { return false };
    unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) != 0 && io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock }
}

fn move_old_directory(home: &Path) -> Result<()> {
    let (old, new) = (home.join(NAME_BEFORE_0_4), home.join(NAME));
    if new.exists() || !old.is_dir() {
        return Ok(());
    }
    if in_use(&old) {
        bail!("close the running Quadra VR before starting Tetra for the first time");
    }
    fs::rename(&old, &new).with_context(|| format!("moving {} to {}", old.display(), new.display()))?;
    crate::log!("moved {} to {}", old.display(), new.display());
    Ok(())
}

pub fn adopt_quadra_vr() -> Result<()> {
    move_old_directory(&data_home())?;
    move_old_directory(&config_home())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_program_is_found_where_it_was_installed() {
        assert_eq!(installed_path("/nowhere/tetra (deleted)".into()), Path::new("/nowhere/tetra"));
        assert_eq!(installed_path("/nowhere/tetra".into()), Path::new("/nowhere/tetra"));
    }

    #[test]
    fn old_directories_move_once_and_never_replace_new_ones_or_a_running_game() {
        let home = std::env::temp_dir().join(format!("tetra-move-{}", std::process::id()));
        let (old, new) = (home.join(NAME_BEFORE_0_4), home.join(NAME));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("launcher.json"), "saved").unwrap();
        let lock = File::create(old.join(RUNTIME_LOCK)).unwrap();
        assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_SH) }, 0);
        assert!(move_old_directory(&home).is_err() && old.exists());
        drop(lock);
        move_old_directory(&home).unwrap();
        assert!(!old.exists());
        fs::create_dir_all(&old).unwrap();
        move_old_directory(&home).unwrap();
        assert_eq!(fs::read_to_string(new.join("launcher.json")).unwrap(), "saved");
        fs::remove_dir_all(&home).unwrap();
    }
}
