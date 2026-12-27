use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use super::session::{self, Session};
use super::{Advanced, CHILD_ENV, JobKind, STOP_GRACE, Settings};

const READS_PER_FRAME: usize = 256;

enum Output {
    Pipe(UnixStream),
    Session(File),
}

pub struct Job {
    pub kind: JobKind,
    child: Option<Child>,
    session: Option<Session>,
    output: Output,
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
    stopped_elsewhere: bool,
    closed: bool,
}

pub enum Ending {
    Completed,
    Stopped,
    Failed(String),
}

fn leave_the_terminal() -> io::Result<()> {
    if unsafe { libc::setsid() } < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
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
        let (output, stdout, stderr) = if kind == JobKind::Roblox {
            let (reader, writer) = session::new_output()?;
            (Output::Session(reader), OwnedFd::from(writer.try_clone()?), OwnedFd::from(writer))
        } else {
            let (reader, writer) = UnixStream::pair()?;
            reader.set_nonblocking(true)?;
            (Output::Pipe(reader), OwnedFd::from(writer.try_clone()?), OwnedFd::from(writer))
        };
        let executable = crate::directories::executable()?;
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
            unsafe { command.pre_exec(leave_the_terminal) };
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
        let session = if kind == JobKind::Roblox { Session::of(child.id()) } else { None };
        let job = Self::watching(kind, child.id(), Some(child), session, output);
        if let Some(session) = session
            && let Err(error) = session.save()
        {
            session.signal(libc::SIGKILL);
            return Err(error.context("remembering the Roblox that is running"));
        }
        Ok(job)
    }

    pub fn already_running() -> Option<Self> {
        let session = Session::running()?;
        let output = session::existing_output().ok()?;
        Some(Self::watching(JobKind::Roblox, session.pid, None, Some(session), Output::Session(output)))
    }

    fn watching(kind: JobKind, pid: u32, child: Option<Child>, session: Option<Session>, output: Output) -> Self {
        let now = Instant::now();
        Self {
            kind,
            child,
            session,
            output,
            pending: Vec::new(),
            started: now,
            sampled: now,
            usage: crate::metrics::ProcessUsage::new(pid),
            cpu: None,
            ram: None,
            peak_ram: 0,
            cpu_total: 0.0,
            cpu_samples: 0,
            stopping: None,
            stopped_elsewhere: false,
            closed: false,
        }
    }

    pub fn started_here(&self) -> bool {
        self.child.is_some()
    }

    pub fn elapsed(&self) -> Duration {
        self.session.map_or_else(|| self.started.elapsed(), |session| session.elapsed())
    }

    pub fn stop(&mut self) {
        if self.stopping.is_none() {
            if let Some(session) = &self.session {
                session.note_stopping();
            }
            self.signal(libc::SIGTERM);
            self.stopping = Some(Instant::now());
        }
    }

    fn signal(&self, signal: i32) {
        match (&self.session, &self.child) {
            (Some(session), _) => session.signal(signal),
            (None, Some(child)) => drop(unsafe { libc::kill(child.id() as i32, signal) }),
            (None, None) => {}
        }
    }

    fn ending(&mut self) -> Result<Option<Ending>> {
        let exit = match self.child.as_mut() {
            Some(child) => match child.try_wait()? {
                None => return Ok(None),
                exit => exit,
            },
            None => None,
        };
        Ok(Some(if self.stopping.is_some() || self.stopped_elsewhere {
            Ending::Stopped
        } else if self.closed || exit.is_some_and(|exit| exit.success()) {
            Ending::Completed
        } else {
            Ending::Failed(exit.map_or_else(|| String::from("closed unexpectedly"), |exit| exit.to_string()))
        }))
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
            self.signal(libc::SIGKILL);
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

    fn is_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => self.session.is_some_and(|session| session.is_alive()),
        }
    }

    fn take_line(&mut self, forward: &mut impl FnMut(&str)) {
        match String::from_utf8_lossy(&self.pending).trim_end_matches(['\r', '\n']) {
            session::CLOSED if self.session.is_some() => self.closed = true,
            session::STOPPING if self.session.is_some() => self.stopped_elsewhere = true,
            line => forward(line),
        }
        self.pending.clear();
    }

    pub fn read(&mut self, mut line: impl FnMut(&str)) -> Result<Option<Ending>> {
        let mut buffer = [0; 8192];
        let was_running = self.is_running();
        for _ in 0..READS_PER_FRAME {
            let read = match &mut self.output {
                Output::Pipe(output) => output.read(&mut buffer),
                Output::Session(output) => output.read(&mut buffer),
            };
            let read = match read {
                Ok(0) if was_running && matches!(self.output, Output::Session(_)) => return Ok(None),
                Ok(0) => {
                    if !self.pending.is_empty() {
                        self.take_line(&mut line);
                    }
                    return self.ending();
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
                    self.take_line(&mut line);
                }
            }
        }
        Ok(None)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.session.is_some() {
            return;
        }
        if let Some(child) = self.child.as_mut()
            && !matches!(child.try_wait(), Ok(Some(_)))
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watched(session: Session, output: File) -> Job {
        Job::watching(JobKind::Roblox, session.pid, None, Some(session), Output::Session(output))
    }

    fn follow(mut job: Job) -> (Vec<String>, Ending) {
        let mut lines = Vec::new();
        for _ in 0..500 {
            if let Some(ending) = job.read(|line| lines.push(line.to_owned())).unwrap() {
                return (lines, ending);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the session never ended");
    }

    #[test]
    fn a_second_launcher_sees_everything_and_leaving_does_not_stop_roblox() {
        let path = std::env::temp_dir().join(format!("tetra-session-{}", std::process::id()));
        for (last, completed) in [("echo tetra-closed", true), ("exit 0", false)] {
            let script = format!("echo tetra-ready Roblox is running; sleep 0.4; echo later; {last}");
            let mut child = Command::new("sh").args(["-c", &script]).stdout(File::create(&path).unwrap()).spawn().unwrap();
            let session = Session::of(child.id()).unwrap();
            let mut first = watched(session, File::open(&path).unwrap());
            assert!(first.read(|_| {}).unwrap().is_none());
            drop(first);
            assert!(session.is_alive());
            let output = File::open(&path).unwrap();
            let second = std::thread::spawn(move || follow(watched(session, output)));
            child.wait().unwrap();
            let (lines, ending) = second.join().unwrap();
            assert_eq!(lines, ["tetra-ready Roblox is running", "later"]);
            assert_eq!(matches!(ending, Ending::Completed), completed);
        }
        std::fs::remove_file(&path).unwrap();
    }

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
