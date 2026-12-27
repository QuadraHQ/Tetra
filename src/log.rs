use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

pub static ECHO: AtomicBool = AtomicBool::new(true);
static FILE: OnceLock<Option<Mutex<File>>> = OnceLock::new();

pub fn state_dir() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"));
    state.join("tetra")
}

pub fn log_dir() -> PathBuf {
    state_dir().join("logs")
}

fn open(directory: &Path, new_run: bool) -> std::io::Result<File> {
    let latest = directory.join("latest.log");
    if new_run {
        let _ = std::fs::rename(&latest, directory.join("previous.log"));
    }
    File::options().create(true).append(true).open(latest)
}

fn file() -> Option<&'static Mutex<File>> {
    if cfg!(test) {
        return None;
    }
    FILE.get_or_init(|| {
        let dir = log_dir();
        std::fs::create_dir_all(&dir).ok()?;
        open(&dir, std::env::args().nth(1).as_deref() == Some("run")).ok().map(Mutex::new)
    })
    .as_ref()
}

pub fn write(line: &str) {
    if let Some(f) = file() {
        let mut f = f.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(f, "{line}");
        let _ = f.flush();
    }
    if ECHO.load(Ordering::Relaxed) {
        eprintln!("{line}");
    }
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_run_starts_a_new_log_and_keeps_the_last_one() {
        let directory = std::env::temp_dir().join(format!("tetra-log-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        writeln!(open(&directory, true).unwrap(), "crash").unwrap();
        writeln!(open(&directory, false).unwrap(), "cleared").unwrap();
        assert_eq!(std::fs::read_to_string(directory.join("latest.log")).unwrap(), "crash\ncleared\n");
        open(&directory, true).unwrap();
        assert_eq!(std::fs::read_to_string(directory.join("latest.log")).unwrap(), "");
        assert_eq!(std::fs::read_to_string(directory.join("previous.log")).unwrap(), "crash\ncleared\n");
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
