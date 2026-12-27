use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde_json::{Value, json};

pub(super) const CLOSED: &str = "tetra-closed";
pub(super) const STOPPING: &str = "tetra-stopping";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Session {
    pub pid: u32,
    began: u64,
    started: Duration,
}

fn directory() -> PathBuf {
    crate::log::state_dir()
}

fn record() -> PathBuf {
    directory().join("session.json")
}

fn output() -> PathBuf {
    directory().join("session.log")
}

pub(super) fn new_output() -> Result<(File, File)> {
    let path = output();
    fs::create_dir_all(directory()).with_context(|| format!("creating {}", directory().display()))?;
    let _ = fs::remove_file(&path);
    let writer = OpenOptions::new().append(true).create_new(true).open(&path).with_context(|| format!("creating {}", path.display()))?;
    Ok((File::open(&path)?, writer))
}

pub(super) fn existing_output() -> Result<File> {
    File::open(output()).with_context(|| format!("opening {}", output().display()))
}

fn began(stat: &str) -> Option<u64> {
    let (_, fields) = stat.rsplit_once(") ")?;
    let mut fields = fields.split_whitespace();
    if fields.next()? == "Z" {
        return None;
    }
    fields.nth(18)?.parse().ok()
}

fn process_began(pid: u32) -> Option<u64> {
    began(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

impl Session {
    pub fn of(pid: u32) -> Option<Self> {
        Some(Self { pid, began: process_began(pid)?, started: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default() })
    }

    pub fn save(&self) -> Result<()> {
        let stored = json!({ "pid": self.pid, "began": self.began, "started": self.started.as_secs() });
        super::settings::replace_file(&record(), &stored.to_string())
    }

    pub fn running() -> Option<Self> {
        Self::parse(&fs::read(record()).ok()?).filter(Self::is_alive)
    }

    fn parse(stored: &[u8]) -> Option<Self> {
        let stored: Value = serde_json::from_slice(stored).ok()?;
        let pid = u32::try_from(stored["pid"].as_u64()?).ok().filter(|&pid| pid > 1 && pid <= i32::MAX as u32)?;
        Some(Self { pid, began: stored["began"].as_u64()?, started: Duration::from_secs(stored["started"].as_u64()?) })
    }

    pub fn is_alive(&self) -> bool {
        process_began(self.pid) == Some(self.began)
    }

    pub fn elapsed(&self) -> Duration {
        SystemTime::now().duration_since(UNIX_EPOCH + self.started).unwrap_or_default()
    }

    pub fn signal(&self, signal: i32) {
        if self.is_alive() {
            unsafe { libc::kill(-(self.pid as i32), signal) };
        }
    }

    pub fn note_stopping(&self) {
        if let Ok(mut output) = OpenOptions::new().append(true).open(output()) {
            let _ = writeln!(output, "{STOPPING}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    #[test]
    fn a_session_follows_its_process_and_not_a_later_one_with_the_same_number() {
        let mut child = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let session = Session::of(child.id()).unwrap();
        assert!(session.is_alive());
        assert!(!Session { began: session.began + 1, ..session }.is_alive());
        session.signal(libc::SIGTERM);
        for _ in 0..200 {
            if !session.is_alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!session.is_alive());
        child.wait().unwrap();
        assert!(!session.is_alive());
    }

    #[test]
    fn a_damaged_record_is_no_session() {
        assert_eq!(Session::parse(br#"{"pid":42,"began":7,"started":9}"#).unwrap(), Session { pid: 42, began: 7, started: Duration::from_secs(9) });
        for wrong in ["", "{}", r#"{"pid":0,"began":7,"started":9}"#, r#"{"pid":-5,"began":7,"started":9}"#, r#"{"pid":4294967295,"began":7,"started":9}"#] {
            assert!(Session::parse(wrong.as_bytes()).is_none(), "{wrong}");
        }
        assert_eq!(began("5 (a) b) Z 1"), None);
    }
}
