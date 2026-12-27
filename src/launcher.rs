mod field;
mod overlay;
mod process;
mod settings;
mod view;

pub use overlay::OverlaySettings;
pub use settings::{Mirror, Settings, Vsync, flags_path, live};

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::device;
use settings::{PRESETS, SECTIONS};

const CHILD_ENV: &str = "TETRA_LAUNCHER_CHILD";
const MAX_LOG_LINES: usize = 500;
const FRAME_INTERVAL: Duration = Duration::from_millis(65);
const STOP_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Launch,
    Presets,
    Section(usize),
    Overlay,
    ClearData,
    Quit,
}

const ACTIONS: [Action; 10] = [
    Action::Launch,
    Action::Presets,
    Action::Section(0),
    Action::Section(1),
    Action::Section(2),
    Action::Section(3),
    Action::Overlay,
    Action::Section(4),
    Action::ClearData,
    Action::Quit,
];

impl Action {
    fn label(self, running: bool) -> &'static str {
        match self {
            Self::Launch if running => "stop",
            Self::Launch => "launch",
            Self::Presets => "presets",
            Self::Section(index) => SECTIONS[index].title,
            Self::Overlay => "overlay",
            Self::ClearData => "clear data",
            Self::Quit => "quit",
        }
    }
}

fn cycle(index: usize, count: usize, backwards: bool) -> usize {
    (index + if backwards { count - 1 } else { 1 }) % count
}

fn is_problem(line: &str) -> bool {
    let line = line.to_lowercase();
    ["error", "failed", "could not", "crash", "warning"].iter().any(|word| line.contains(word))
}

fn on_off(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Roblox,
    ClearData,
}

impl JobKind {
    fn command(self) -> &'static str {
        match self {
            Self::Roblox => "run",
            Self::ClearData => "launcher-clear-data",
        }
    }

    fn initial_status(self) -> &'static str {
        match self {
            Self::Roblox => "Starting Roblox",
            Self::ClearData => "Clearing Roblox data",
        }
    }

    fn completion(self) -> &'static str {
        match self {
            Self::Roblox => "Roblox closed",
            Self::ClearData => "Local Roblox data cleared",
        }
    }
}

pub fn available() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && std::env::var_os("TERM").is_some_and(|term| term != "dumb")
}

pub fn is_child() -> bool {
    std::env::var_os(CHILD_ENV).is_some()
}

pub fn report_status(status: &str) {
    if is_child() {
        eprintln!("tetra-ready {status}");
    }
}

pub fn lock_data(exclusive: bool) -> Result<File> {
    let dir = device::data_dir();
    fs::create_dir_all(&dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(crate::directories::RUNTIME_LOCK))?;
    let mode = if exclusive { libc::LOCK_EX } else { libc::LOCK_SH };
    loop {
        if unsafe { libc::flock(lock.as_raw_fd(), mode | libc::LOCK_NB) } == 0 {
            return Ok(lock);
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => continue,
            io::ErrorKind::WouldBlock => anyhow::bail!("close Roblox and let any launcher maintenance finish before trying again"),
            _ => return Err(error).context("locking Tetra data"),
        }
    }
}

pub fn clear_data() -> Result<()> {
    let _lock = lock_data(true)?;
    for name in ["files", "cache", "external", "shared_prefs"] {
        let path = device::data_dir().join(name);
        match fs::remove_dir_all(&path) {
            Ok(()) => crate::log!("cleared {}", path.display()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| format!("clearing {}", path.display())),
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Presets(usize),
    Section(usize, usize),
    Overlay(usize),
    ConfirmClear,
    ConfirmStop,
}

struct Launcher {
    library: Option<PathBuf>,
    selected: usize,
    page: Page,
    settings: Settings,
    job: Option<process::Job>,
    status: String,
    failed: bool,
    ready: bool,
    progress: Option<u8>,
    logs: VecDeque<String>,
    problems_only: bool,
    scroll: usize,
}

impl Launcher {
    fn new(library: Option<PathBuf>) -> Self {
        let loaded = Settings::load();
        Self {
            library,
            selected: 0,
            page: Page::Home,
            settings: loaded.as_ref().copied().unwrap_or_default(),
            job: None,
            status: loaded
                .as_ref()
                .err()
                .map_or_else(|| "Ready to launch".into(), |error| format!("{error:#}")),
            failed: loaded.is_err(),
            ready: false,
            progress: None,
            logs: VecDeque::new(),
            problems_only: false,
            scroll: 0,
        }
    }

    fn add_log(&mut self, line: &str) {
        if self.logs.len() == MAX_LOG_LINES {
            self.logs.pop_front();
        }
        if self.scroll > 0 && (!self.problems_only || is_problem(line)) {
            self.scroll = (self.scroll + 1).min(MAX_LOG_LINES - 1);
        }
        self.logs.push_back(self.clean(line));
    }

    fn clean(&self, line: &str) -> String {
        line.chars().filter(|ch| !ch.is_control()).collect()
    }

    fn receive(&mut self, line: &str) {
        if let Some(progress) = line
            .strip_prefix("tetra-progress ")
            .and_then(|value| value.parse::<u8>().ok())
        {
            self.progress = Some(progress.min(100));
        } else if let Some(status) = line.strip_prefix("tetra-ready ") {
            self.ready = true;
            self.progress = None;
            self.status = self.clean(status);
            self.add_log(status);
        } else {
            if let Some(status) = line.strip_prefix("tetra: ") {
                self.status = self.clean(status);
            }
            self.add_log(line);
        }
    }

    fn start(&mut self, kind: JobKind) {
        self.page = Page::Home;
        self.ready = false;
        self.failed = false;
        self.progress = None;
        self.scroll = 0;
        if kind == JobKind::Roblox {
            self.logs.clear();
        }
        self.status = kind.initial_status().into();
        self.add_log(kind.initial_status());
        match process::Job::start(kind, &self.settings, self.library.as_deref()) {
            Ok(job) => self.job = Some(job),
            Err(error) => self.failure(format!("{error:#}")),
        }
    }

    fn failure(&mut self, message: String) {
        self.add_log(&message);
        self.status = self.clean(&message);
        self.failed = true;
    }

    fn poll_job(&mut self) {
        let Some(mut job) = self.job.take() else { return };
        job.sample();
        match job.read(|line| self.receive(line)) {
            Ok(None) => self.job = Some(job),
            Ok(Some(exit)) => {
                self.progress = None;
                if let Some(summary) = job.summary() {
                    self.add_log(&summary);
                }
                if job.stop_requested() {
                    self.status = "Roblox stopped".into();
                    self.add_log("Roblox stopped");
                } else if exit.success() {
                    self.status = job.kind.completion().into();
                    self.add_log(job.kind.completion());
                } else {
                    self.failure(format!("{} failed ({exit}). See the logs below.", job.kind.initial_status()));
                }
            }
            Err(error) => self.failure(format!("{error:#}")),
        }
    }

    fn running_roblox(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.kind == JobKind::Roblox)
    }

    fn unavailable(&self, action: Action) -> bool {
        match action {
            Action::Launch => self.job.is_some() && !self.running_roblox(),
            Action::ClearData | Action::Quit => self.job.is_some(),
            _ => false,
        }
    }

    fn visible_logs(&self) -> impl DoubleEndedIterator<Item = &String> {
        self.logs.iter().filter(|line| !self.problems_only || is_problem(line))
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = match Settings::load() {
            Ok(settings) => settings,
            Err(error) => return self.failure(format!("{error:#}")),
        };
        change(&mut settings);
        match settings.save() {
            Ok(()) => self.settings = settings,
            Err(error) => self.failure(format!("{error:#}")),
        }
    }

    fn open(&mut self, action: Action) -> bool {
        if self.unavailable(action) {
            return action == Action::Quit && self.can_quit();
        }
        match action {
            Action::Launch if self.running_roblox() => self.page = Page::ConfirmStop,
            Action::Launch => self.start(JobKind::Roblox),
            Action::Presets => self.page = Page::Presets(0),
            Action::Section(index) => self.page = Page::Section(index, 0),
            Action::Overlay => self.page = Page::Overlay(0),
            Action::ClearData => self.page = Page::ConfirmClear,
            Action::Quit => return true,
        }
        false
    }

    fn confirm(&mut self, code: KeyCode) {
        let confirmed = match code {
            KeyCode::Char('y' | 'Y') => true,
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('n' | 'N') => false,
            _ => return,
        };
        let page = std::mem::replace(&mut self.page, Page::Home);
        if !confirmed {
            return;
        }
        if page == Page::ConfirmClear {
            self.start(JobKind::ClearData);
        } else if let Some(job) = self.job.as_mut().filter(|job| job.kind == JobKind::Roblox) {
            job.stop();
            self.status = "Stopping Roblox".into();
        }
    }

    fn list_key(&mut self, code: KeyCode) {
        let page = self.page;
        let (Page::Presets(row) | Page::Section(_, row) | Page::Overlay(row)) = page else { return };
        let count = match page {
            Page::Presets(_) => PRESETS.len(),
            Page::Section(section, _) => SECTIONS[section].rows.len(),
            _ => OverlaySettings::options().len(),
        };
        let row = match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.page = Page::Home;
                return;
            }
            KeyCode::Down | KeyCode::Char('j') => cycle(row, count, false),
            KeyCode::Up | KeyCode::Char('k') => cycle(row, count, true),
            KeyCode::Home => 0,
            KeyCode::End => count - 1,
            _ => row,
        };
        self.page = match page {
            Page::Presets(_) => Page::Presets(row),
            Page::Section(section, _) => Page::Section(section, row),
            _ => Page::Overlay(row),
        };
        let reset = code == KeyCode::Char('r');
        let backwards = code == KeyCode::Left;
        let change = matches!(code, KeyCode::Left | KeyCode::Right | KeyCode::Enter | KeyCode::Char(' '));
        match page {
            Page::Presets(_) if code == KeyCode::Enter => self.change_settings(|settings| *settings = PRESETS[row].applied_to(*settings)),
            Page::Section(section, _) if reset => self.change_settings(|settings| SECTIONS[section].rows[row].reset(settings)),
            Page::Section(section, _) if change => self.change_settings(|settings| SECTIONS[section].rows[row].change(settings, backwards)),
            Page::Overlay(_) if reset => self.change_settings(|settings| OverlaySettings::options()[row].reset(&mut settings.overlay)),
            Page::Overlay(_) if change => {
                self.change_settings(|settings| OverlaySettings::options()[row].change(&mut settings.overlay, backwards));
            }
            _ => {}
        }
    }

    fn key(&mut self, event: KeyEvent) -> bool {
        let code = event.code;
        match self.page {
            Page::ConfirmClear | Page::ConfirmStop => self.confirm(code),
            Page::Presets(_) | Page::Section(..) | Page::Overlay(_) => self.list_key(code),
            Page::Home => match code {
                KeyCode::Char('q') => return self.can_quit(),
                KeyCode::Char('c') if event.modifiers.contains(KeyModifiers::CONTROL) => return self.can_quit(),
                KeyCode::Up | KeyCode::Char('k') => self.selected = cycle(self.selected, ACTIONS.len(), true),
                KeyCode::Down | KeyCode::Char('j') => self.selected = cycle(self.selected, ACTIONS.len(), false),
                KeyCode::PageUp => self.scroll = (self.scroll + 5).min(self.visible_logs().count().saturating_sub(1)),
                KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(5),
                KeyCode::End => self.scroll = 0,
                KeyCode::Char('e') => {
                    self.problems_only = !self.problems_only;
                    self.scroll = 0;
                }
                KeyCode::Enter => return self.open(ACTIONS[self.selected]),
                _ => {}
            },
        }
        false
    }

    fn can_quit(&mut self) -> bool {
        if let Some(job) = &self.job {
            let message = if job.kind == JobKind::Roblox {
                "Stop Roblox before quitting."
            } else {
                "Wait for maintenance to finish before quitting."
            };
            self.add_log(message);
            return false;
        }
        true
    }
}

fn wait_for_terminal(timeout: Duration) -> bool {
    let mut terminal = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut terminal, 1, timeout.as_millis() as i32) };
    terminal.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) == 0
}

pub fn run(library: Option<PathBuf>) -> Result<()> {
    ensure!(available(), "the launcher requires an interactive terminal");
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(&stop))?;
    }
    struct RestoreTerminal;
    impl Drop for RestoreTerminal {
        fn drop(&mut self) {
            ratatui::restore();
        }
    }

    let _restore = RestoreTerminal;
    let mut terminal = ratatui::try_init()?;
    let mut launcher = Launcher::new(library);
    let start = Instant::now();
    let color = std::env::var_os("NO_COLOR").is_none();
    while !stop.load(Ordering::Relaxed) {
        launcher.poll_job();
        terminal.draw(|frame| view::draw(frame, &launcher, start.elapsed(), color))?;
        if !wait_for_terminal(FRAME_INTERVAL) {
            break;
        }
        if event::poll(Duration::ZERO)?
            && let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
            && launcher.key(key)
        {
            break;
        }
    }
    Ok(())
}
