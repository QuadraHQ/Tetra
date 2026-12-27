use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use super::{Advanced, CHILD_ENV, JobKind, STOP_GRACE, Settings};

pub struct Job {
    pub kind: JobKind,
    child: Child,
    output: UnixStream,
    pending: Vec<u8>,
    started: Instant,
    sampled: Instant,
    usage: crate::metrics::ProcessUsage,
    pub cpu: Option<f64>,
    pub ram: Option<u64>,
    peak_ram: u64,
    cpu_total: f64,
    cpu_samples: u32,
    stopping: Option<Instant>,
}

fn runtime_command(settings: &Settings, executable: &Path, limiter: Option<&Path>, wrapper: &[String]) -> Command {
    let limit = settings.memory_limit_gib().zip(limiter);
    let mut launched = wrapper.iter().map(PathBuf::from).chain([executable.to_owned()]);
    let Some((gib, limiter)) = limit else {
        let mut command = Command::new(launched.next().unwrap_or_default());
        command.args(launched);
        return command;
    };
    let mut command = Command::new(limiter);
    command
        .args(["--user", "--scope", "--quiet", "--collect"])
        .arg(format!("--property=MemoryMax={gib}G"))
        .arg("--property=MemorySwapMax=0")
        .arg("--")
        .args(launched);
    command
}

pub(super) fn find_program(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|directory| directory.join(name)).find(|path| path.is_file())
}

impl Job {
    pub fn start(kind: JobKind, settings: &Settings, target: Option<&Path>, place: Option<i64>) -> Result<Self> {
        if kind == JobKind::Roblox && target.is_none() {
            bail!("Roblox is not installed yet; choose install roblox first");
        }
        let (output, writer) = UnixStream::pair()?;
        output.set_nonblocking(true)?;
        let stderr = OwnedFd::from(writer.try_clone()?);
        let stdout = OwnedFd::from(writer);
        let executable = std::env::current_exe()?;
        let mut command = if kind == JobKind::Roblox {
            let limiter = find_program("systemd-run");
            if settings.memory_limit_gib().is_some() && limiter.is_none() {
                bail!("the memory limit needs systemd-run; turn it off under performance to launch");
            }
            let advanced = Advanced::load();
            let mut command = runtime_command(settings, &executable, limiter.as_deref(), &advanced.launch_wrapper()?);
            command.envs(advanced.environment());
            command
        } else {
            Command::new(executable)
        };
        command
            .arg(kind.command())
            .env(CHILD_ENV, "1")
            .env("TETRA_NO_SPLASH", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        if let Some(target) = target {
            command.arg(target);
        }
        if kind == JobKind::Roblox {
            command.args(["--fps", settings.fps_argument()]);
            if let Some(place) = place {
                command.args(["--place", &place.to_string()]);
            }
            if settings.vr {
                command.arg("--vr");
            }
            if settings.mangohud {
                command.env("MANGOHUD", "1");
            }
            if !settings.update_check {
                command.env("TETRA_NO_UPDATE", "1");
            }
        }
        let child = command.spawn().context("starting the launcher task")?;
        let now = Instant::now();
        let usage = crate::metrics::ProcessUsage::new(child.id());
        Ok(Self {
            kind,
            child,
            output,
            pending: Vec::new(),
            started: now,
            sampled: now,
            usage,
            cpu: None,
            ram: None,
            peak_ram: 0,
            cpu_total: 0.0,
            cpu_samples: 0,
            stopping: None,
        })
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn stop(&mut self) {
        if self.stopping.is_none() {
            unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
            self.stopping = Some(Instant::now());
        }
    }

    pub fn stop_requested(&self) -> bool {
        self.stopping.is_some()
    }

    pub fn summary(&self) -> Option<String> {
        if self.kind != JobKind::Roblox || self.cpu_samples == 0 {
            return None;
        }
        let seconds = self.elapsed().as_secs();
        let cpu = self.cpu_total / f64::from(self.cpu_samples);
        let ram = self.peak_ram / 1024 / 1024;
        Some(format!("session {}:{:02}, average cpu {cpu:.0}%, peak ram {ram} mib", seconds / 60, seconds % 60))
    }

    pub fn sample(&mut self) {
        let now = Instant::now();
        if self.stopping.is_some_and(|since| now.duration_since(since) > STOP_GRACE) {
            let _ = self.child.kill();
        }
        if now.duration_since(self.sampled) < Duration::from_millis(500) {
            return;
        }
        self.sampled = now;
        (self.cpu, self.ram) = self.usage.sample(now, true, true);
        self.peak_ram = self.peak_ram.max(self.ram.unwrap_or(0));
        if let Some(cpu) = self.cpu {
            self.cpu_total += cpu;
            self.cpu_samples += 1;
        }
    }

    pub fn read(&mut self, mut line: impl FnMut(&str)) -> Result<Option<ExitStatus>> {
        let mut buffer = [0; 8192];
        for _ in 0..32 {
            let read = match self.output.read(&mut buffer) {
                Ok(0) => {
                    if !self.pending.is_empty() {
                        line(&String::from_utf8_lossy(&self.pending));
                        self.pending.clear();
                    }
                    return Ok(self.child.try_wait()?);
                }
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error).context("reading runtime output"),
            };
            for part in buffer[..read].split_inclusive(|&byte| byte == b'\n') {
                let remaining = 8192usize.saturating_sub(self.pending.len());
                self.pending.extend_from_slice(&part[..part.len().min(remaining)]);
                if part.ends_with(b"\n") {
                    line(String::from_utf8_lossy(&self.pending).trim_end_matches(['\r', '\n']));
                    self.pending.clear();
                }
            }
        }
        Ok(None)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_limit_and_a_wrapper_go_in_front_of_the_runtime() {
        let executable = Path::new("/opt/tetra");
        let limiter = Some(Path::new("/usr/bin/systemd-run"));
        let mut settings = Settings::default();
        assert_eq!(runtime_command(&settings, executable, limiter, &[]).get_program(), "/opt/tetra");
        let wrapped = runtime_command(&settings, executable, limiter, &["gamescope".into(), "--".into()]);
        assert_eq!(wrapped.get_program(), "gamescope");
        assert_eq!(wrapped.get_args().collect::<Vec<_>>(), ["--", "/opt/tetra"]);
        let limit = super::super::SECTIONS.iter().flat_map(|s| s.rows).find(|s| s.key == "memory_limit").unwrap();
        limit.change(&mut settings, false);
        let command = runtime_command(&settings, executable, limiter, &["gamemoderun".into()]);
        assert_eq!(command.get_program(), "/usr/bin/systemd-run");
        assert!(command.get_args().any(|argument| argument == "--property=MemoryMax=4G"));
        assert!(command.get_args().collect::<Vec<_>>().ends_with(&["--".as_ref(), "gamemoderun".as_ref(), "/opt/tetra".as_ref()]));
    }
}
