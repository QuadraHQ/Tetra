mod advanced;
mod field;
pub mod gui;
mod in_game;
mod overlay;
mod playtime;
mod process;
mod reopen;
mod session;
mod settings;
mod view;

pub use advanced::Advanced;
pub use overlay::OverlaySettings;
pub use reopen::reopen_when_roblox_closes;
pub use settings::{Mirror, PreferredGpu, Settings, Vsync, flags_path, live};

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::device;
use crate::install::Installed;
use advanced::TEXT_SETTINGS;
use in_game::InGame;
use process::Ending;
use settings::{PRESETS, SECTIONS, WhilePlaying};

const CHILD_ENV: &str = "TETRA_LAUNCHER_CHILD";
const MAX_LOG_LINES: usize = 500;
const FRAME_INTERVAL: Duration = Duration::from_millis(65);
const PLAYING_FRAME_INTERVAL: Duration = Duration::from_millis(500);
const INSTALL_SOURCES: [(&str, &str); 2] = [
    ("download it", "get the latest roblox from google play through quadra's manifest server"),
    ("use my own apks", "a roblox file or folder you already have. it must be the version for your processor"),
];
const LOOK_INTERVAL: Duration = Duration::from_secs(1);
const STOP_GRACE: Duration = Duration::from_secs(5);
pub const VR_WARNING: &str = "VR is EXPERIMENTAL and may be buggy";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Launch,
    Install,
    Presets,
    Section(usize),
    Overlay,
    InGame,
    Advanced,
    ClearCache,
    ClearData,
    Quit,
}

pub const ALL_DATA: &[&str] = &["files", "cache", "external", "shared_prefs"];
pub const CACHE: &[&str] = &["cache"];

pub enum Start {
    Menu,
    Roblox(Option<i64>),
    Returning,
}

const ACTIONS: [Action; 16] = [
    Action::Launch,
    Action::Install,
    Action::Presets,
    Action::Section(0),
    Action::Section(1),
    Action::Section(2),
    Action::InGame,
    Action::Overlay,
    Action::Section(3),
    Action::Section(4),
    Action::Section(5),
    Action::Section(6),
    Action::Advanced,
    Action::ClearCache,
    Action::ClearData,
    Action::Quit,
];

impl Action {
    fn label(self, app: &Launcher) -> &'static str {
        match self {
            Self::Launch if app.running(JobKind::Roblox) => "stop",
            Self::Launch => "launch",
            Self::Install if app.running(JobKind::Install) => "cancel install",
            Self::Install if app.installed.is_none() => "install roblox",
            Self::Install if app.roblox_update => "update roblox",
            Self::Install => "check roblox",
            Self::Presets => "presets",
            Self::Section(index) => SECTIONS[index].title,
            Self::Overlay => "overlay",
            Self::InGame => "in game",
            Self::Advanced => "advanced",
            Self::ClearCache => "clear cache",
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
    Install,
    ClearCache,
    ClearData,
}

impl JobKind {
    fn command(self) -> &'static str {
        match self {
            Self::Roblox => "run",
            Self::Install => "install",
            Self::ClearCache => "launcher-clear-cache",
            Self::ClearData => "launcher-clear-data",
        }
    }

    fn initial_status(self) -> &'static str {
        match self {
            Self::Roblox => "Starting Roblox",
            Self::Install => "Installing Roblox",
            Self::ClearCache => "Clearing the Roblox cache",
            Self::ClearData => "Clearing Roblox data",
        }
    }

    fn completion(self) -> &'static str {
        match self {
            Self::Roblox => "Roblox closed",
            Self::Install => "Roblox is ready to launch",
            Self::ClearCache => "Roblox cache cleared",
            Self::ClearData => "Local Roblox data cleared",
        }
    }

    fn stopped(self) -> &'static str {
        match self {
            Self::Install => "Install cancelled",
            _ => "Roblox stopped",
        }
    }
}

pub fn available() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && std::env::var_os("TERM").is_some_and(|term| term != "dumb")
}

pub fn is_child() -> bool {
    std::env::var_os(CHILD_ENV).is_some()
}

pub fn report_closed() {
    if is_child() {
        eprintln!("{}", session::CLOSED);
    }
}

pub fn report_status(status: &str) {
    playtime::count_while_running();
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

pub fn clear(folders: &[&str]) -> Result<()> {
    let _lock = lock_data(true)?;
    for name in folders {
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
    InGame(usize),
    Advanced(usize),
    EditText(usize),
    InstallSource(usize),
    OwnApks,
    ConfirmClear,
    ConfirmStop,
    ConfirmVr,
}

struct Launcher {
    given_library: Option<PathBuf>,
    installed: Option<Installed>,
    roblox_update: bool,
    update_check: Option<Receiver<bool>>,
    own_apks: String,
    advanced: Advanced,
    draft: String,
    draft_mistake: Option<String>,
    joining: Option<i64>,
    looked_for_roblox: Instant,
    loading_screen: bool,
    selected: usize,
    page: Page,
    settings: Settings,
    job: Option<process::Job>,
    status: String,
    failed: bool,
    ready: bool,
    stays_open: bool,
    windowed: bool,
    progress: Option<u8>,
    logs: VecDeque<String>,
    problems_only: bool,
    scroll: usize,
}

impl Launcher {
    fn new(library: Option<PathBuf>) -> Self {
        let loaded = Settings::load();
        let installed = crate::install::current();
        let ready = match (&library, &installed) {
            (Some(_), _) => String::from("Ready to launch"),
            (None, Some(installed)) => format!("Roblox {} is ready to launch", installed.version),
            (None, None) => String::from("Choose install roblox to get started"),
        };
        Self {
            given_library: library,
            installed,
            roblox_update: false,
            update_check: None,
            own_apks: String::new(),
            advanced: Advanced::load(),
            draft: String::new(),
            draft_mistake: None,
            joining: None,
            looked_for_roblox: Instant::now(),
            loading_screen: false,
            selected: 0,
            page: Page::Home,
            settings: loaded.as_ref().copied().unwrap_or_default(),
            job: None,
            status: loaded
                .as_ref()
                .err()
                .map_or(ready, |error| format!("{error:#}")),
            failed: loaded.is_err(),
            ready: false,
            stays_open: false,
            windowed: false,
            progress: None,
            logs: VecDeque::new(),
            problems_only: false,
            scroll: 0,
        }
    }

    fn begin(&mut self, start_with: Start) {
        let running = self.watch_running_roblox();
        match start_with {
            Start::Roblox(Some(_)) if running => self.add_log("Roblox is already running; stop it, then open the link again to join"),
            _ if running => {}
            Start::Roblox(place) => {
                self.joining = place;
                self.start(JobKind::Roblox);
            }
            Start::Menu if self.settings.start_roblox && self.library().is_some() => self.start(JobKind::Roblox),
            Start::Menu | Start::Returning => {}
        }
    }

    fn library(&self) -> Option<PathBuf> {
        self.given_library.clone().or_else(|| Some(crate::install::chosen(self.settings.use_previous_roblox())?.library))
    }

    fn check_for_roblox_update(&mut self) {
        if self.given_library.is_some() || self.installed.is_none() || !self.settings.update_check {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || sender.send(crate::install::update_available().unwrap_or(false)));
        self.update_check = Some(receiver);
    }

    fn poll_roblox_update(&mut self) {
        let Some(found) = self.update_check.as_ref().and_then(|check| check.try_recv().ok()) else { return };
        self.update_check = None;
        self.roblox_update = found;
        if found {
            self.add_log("A newer Roblox is available; choose update roblox");
            if self.job.is_none() {
                self.status = "A newer Roblox is available".into();
            }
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
        let library = if kind == JobKind::Roblox { self.library() } else { None };
        self.start_with(kind, library);
    }

    fn start_with(&mut self, kind: JobKind, target: Option<PathBuf>) {
        self.page = Page::Home;
        if kind == JobKind::Install && session::Session::running().is_some() {
            self.watch_running_roblox();
            self.add_log("Stop Roblox before installing");
            return;
        }
        if kind != JobKind::Install && self.watch_running_roblox() {
            return;
        }
        self.ready = false;
        self.loading_screen = matches!(kind, JobKind::Roblox | JobKind::Install);
        self.failed = false;
        self.progress = None;
        self.scroll = 0;
        if self.loading_screen {
            self.logs.clear();
        }
        self.status = kind.initial_status().into();
        self.add_log(kind.initial_status());
        let place = if kind == JobKind::Roblox { self.joining.take() } else { None };
        match process::Job::start(kind, &self.settings, target.as_deref(), place) {
            Ok(job) => self.job = Some(job),
            Err(error) => self.failure(format!("{error:#}")),
        }
    }

    fn failure(&mut self, message: String) {
        self.add_log(&message);
        self.status = self.clean(&message);
        self.failed = true;
    }

    fn watch_running_roblox(&mut self) -> bool {
        self.looked_for_roblox = Instant::now();
        let Some(job) = process::Job::already_running() else { return false };
        self.job = Some(job);
        self.ready = false;
        self.failed = false;
        self.progress = None;
        self.loading_screen = self.page == Page::Home;
        self.scroll = 0;
        self.logs.clear();
        self.status = "Roblox is already running".into();
        true
    }

    fn look_for_running_roblox(&mut self) {
        if self.job.is_none() && self.looked_for_roblox.elapsed() >= LOOK_INTERVAL {
            self.watch_running_roblox();
        }
    }

    fn poll_job(&mut self) {
        let Some(mut job) = self.job.take() else { return };
        job.sample();
        match job.read(|line| self.receive(line)) {
            Ok(None) => self.job = Some(job),
            Ok(Some(ending)) => {
                self.progress = None;
                if job.kind == JobKind::Install {
                    self.installed = crate::install::current();
                    self.roblox_update &= !matches!(ending, Ending::Completed);
                }
                if let Some(summary) = job.summary() {
                    self.add_log(&summary);
                }
                if job.kind == JobKind::Roblox && self.ready {
                    self.add_log(&playtime::describe(playtime::total()));
                }
                let status = match ending {
                    Ending::Stopped => job.kind.stopped(),
                    Ending::Completed => job.kind.completion(),
                    Ending::Failed(_) if job.kind == JobKind::Roblox && self.ready => return self.failure("Roblox closed unexpectedly. See the logs below.".into()),
                    Ending::Failed(reason) => return self.failure(format!("{} failed ({reason}). See the logs below.", job.kind.initial_status())),
                };
                self.status = status.into();
                self.add_log(status);
            }
            Err(error) => self.failure(format!("{error:#}")),
        }
    }

    fn playing(&self) -> bool {
        self.ready && self.running(JobKind::Roblox)
    }

    fn leaves_while_playing(&mut self) -> bool {
        let just_started = self.playing() && self.job.as_ref().is_some_and(process::Job::started_here);
        if !just_started || self.stays_open {
            return false;
        }
        match self.settings.while_playing() {
            WhilePlaying::StayOpen => false,
            WhilePlaying::Close => true,
            WhilePlaying::ReopenAfter => match reopen::watch_for_the_end(self.windowed) {
                Ok(()) => true,
                Err(error) => {
                    self.stays_open = true;
                    self.add_log(&format!("{error:#}"));
                    false
                }
            },
        }
    }

    fn running(&self, kind: JobKind) -> bool {
        self.job.as_ref().is_some_and(|job| job.kind == kind)
    }

    fn unavailable(&self, action: Action) -> bool {
        match action {
            Action::Launch => self.job.is_some() && !self.running(JobKind::Roblox),
            Action::Install => self.given_library.is_some() || (self.job.is_some() && !self.running(JobKind::Install)),
            Action::ClearCache | Action::ClearData => self.job.is_some(),
            Action::Quit => self.job.is_some() && !self.running(JobKind::Roblox),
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
        let before = settings;
        change(&mut settings);
        if settings.vr && !before.vr && !crate::arch::SUPPORTS_VR {
            self.failure(format!("VR does not work on {} yet", crate::arch::NAME));
            self.page = Page::Home;
            return;
        }
        if settings.vr && !before.vr && self.page != Page::ConfirmVr {
            self.page = Page::ConfirmVr;
            return;
        }
        match apply_outside_the_launcher(before, settings).and_then(|()| settings.save()) {
            Ok(()) => self.settings = settings,
            Err(error) => self.failure(format!("{error:#}")),
        }
    }

    fn open(&mut self, action: Action) -> bool {
        if self.unavailable(action) {
            return action == Action::Quit && self.can_quit();
        }
        match action {
            Action::Launch if self.running(JobKind::Roblox) => self.page = Page::ConfirmStop,
            Action::Launch => self.start(JobKind::Roblox),
            Action::Install => match self.job.as_mut() {
                Some(job) => job.stop(),
                None => self.page = Page::InstallSource(0),
            },
            Action::Presets => self.page = Page::Presets(0),
            Action::Section(index) => self.page = Page::Section(index, 0),
            Action::Overlay => self.page = Page::Overlay(0),
            Action::InGame => self.page = Page::InGame(0),
            Action::Advanced => self.page = Page::Advanced(0),
            Action::ClearCache => self.start(JobKind::ClearCache),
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
        if self.page == Page::ConfirmVr {
            if confirmed {
                self.change_settings(|settings| settings.vr = true);
            }
            self.page = SECTIONS.iter().position(|section| section.title == "vr").map_or(Page::Home, |vr| Page::Section(vr, 0));
            return;
        }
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

    fn own_apks_key(&mut self, event: KeyEvent) {
        match event.code {
            KeyCode::Esc => self.page = Page::InstallSource(1),
            KeyCode::Enter if !self.own_apks.trim().is_empty() => self.start_with(JobKind::Install, Some(typed_path(&self.own_apks))),
            _ => edit(&mut self.own_apks, event),
        }
    }

    fn text_key(&mut self, row: usize, event: KeyEvent) {
        match event.code {
            KeyCode::Esc => self.page = Page::Advanced(row),
            KeyCode::Enter => match self.advanced.set(&TEXT_SETTINGS[row], &self.draft) {
                Ok(()) => self.page = Page::Advanced(row),
                Err(error) => self.draft_mistake = Some(format!("{error:#}")),
            },
            _ => {
                self.draft_mistake = None;
                edit(&mut self.draft, event);
            }
        }
    }

    fn edit_text(&mut self, row: usize) {
        self.draft = self.advanced.text(TEXT_SETTINGS[row].key).to_owned();
        self.draft_mistake = None;
        self.page = Page::EditText(row);
    }

    fn clear_text(&mut self, row: usize) {
        if let Err(error) = self.advanced.set(&TEXT_SETTINGS[row], "") {
            self.failure(format!("{error:#}"));
        }
    }

    fn list_key(&mut self, code: KeyCode) {
        let page = self.page;
        let (Page::InstallSource(row) | Page::Presets(row) | Page::Section(_, row) | Page::Overlay(row) | Page::InGame(row) | Page::Advanced(row)) = page else { return };
        let count = match page {
            Page::Presets(_) => PRESETS.len(),
            Page::InstallSource(_) => INSTALL_SOURCES.len(),
            Page::Section(section, _) => SECTIONS[section].rows.len(),
            Page::InGame(_) => InGame::options().len(),
            Page::Advanced(_) => TEXT_SETTINGS.len(),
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
            Page::InstallSource(_) => Page::InstallSource(row),
            Page::Section(section, _) => Page::Section(section, row),
            Page::InGame(_) => Page::InGame(row),
            Page::Advanced(_) => Page::Advanced(row),
            _ => Page::Overlay(row),
        };
        let reset = code == KeyCode::Char('r');
        let backwards = code == KeyCode::Left;
        let change = matches!(code, KeyCode::Left | KeyCode::Right | KeyCode::Enter | KeyCode::Char(' '));
        match page {
            Page::InstallSource(_) if code == KeyCode::Enter && row == 0 => self.start(JobKind::Install),
            Page::InstallSource(_) if code == KeyCode::Enter => self.page = Page::OwnApks,
            Page::Presets(_) if code == KeyCode::Enter => self.change_settings(|settings| *settings = PRESETS[row].applied_to(*settings)),
            Page::Section(section, _) if reset => self.change_settings(|settings| SECTIONS[section].rows[row].reset(settings)),
            Page::Section(section, _) if change => self.change_settings(|settings| SECTIONS[section].rows[row].change(settings, backwards)),
            Page::InGame(_) if reset => self.change_settings(|settings| InGame::options()[row].reset(&mut settings.in_game)),
            Page::InGame(_) if change => self.change_settings(|settings| InGame::options()[row].change(&mut settings.in_game, backwards)),
            Page::Advanced(_) if code == KeyCode::Enter => self.edit_text(row),
            Page::Advanced(_) if reset => self.clear_text(row),
            Page::Overlay(_) if reset => self.change_settings(|settings| OverlaySettings::options()[row].reset(&mut settings.overlay)),
            Page::Overlay(_) if change => {
                self.change_settings(|settings| OverlaySettings::options()[row].change(&mut settings.overlay, backwards));
            }
            _ => {}
        }
    }

    fn shows_loading_screen(&self) -> bool {
        self.loading_screen && self.page == Page::Home && self.progress.is_some() && self.job.is_some()
    }

    fn key(&mut self, event: KeyEvent) -> bool {
        let code = event.code;
        if self.shows_loading_screen() {
            match (code, self.job.as_mut()) {
                (KeyCode::Char('s'), Some(job)) => job.stop(),
                (KeyCode::Char('q'), Some(job)) if job.kind == JobKind::Roblox => return true,
                (KeyCode::Esc | KeyCode::Enter, _) => self.loading_screen = false,
                _ => {}
            }
            return false;
        }
        match self.page {
            Page::ConfirmClear | Page::ConfirmStop | Page::ConfirmVr => self.confirm(code),
            Page::OwnApks => self.own_apks_key(event),
            Page::EditText(row) => self.text_key(row, event),
            Page::InstallSource(_) | Page::Presets(_) | Page::Section(..) | Page::Overlay(_) | Page::InGame(_) | Page::Advanced(_) => self.list_key(code),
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
            let message = match job.kind {
                JobKind::Roblox => return true,
                JobKind::Install => "Cancel the install before quitting.",
                JobKind::ClearCache | JobKind::ClearData => "Wait for maintenance to finish before quitting.",
            };
            self.add_log(message);
            return false;
        }
        true
    }
}

fn edit(text: &mut String, event: KeyEvent) {
    let control = event.modifiers.contains(KeyModifiers::CONTROL);
    match event.code {
        KeyCode::Backspace => drop(text.pop()),
        KeyCode::Char('u') if control => text.clear(),
        KeyCode::Char(typed) if !control => text.push(typed),
        _ => {}
    }
}

fn apply_outside_the_launcher(before: Settings, after: Settings) -> Result<()> {
    let switched = after.opens_window() != before.opens_window();
    if after.menu_entry != before.menu_entry || (switched && after.menu_entry) {
        crate::desktop_entry::set_menu_entry(after.menu_entry, after.opens_window())?;
    }
    if after.link_handler != before.link_handler || (switched && after.link_handler) {
        crate::desktop_entry::set_link_handler(after.link_handler, after.opens_window())?;
    }
    if after.mods_folder && !before.mods_folder {
        crate::mods::create_folder()?;
    }
    Ok(())
}

fn typed_path(text: &str) -> PathBuf {
    let text = text.trim();
    let quoted = ['\'', '"'].iter().find_map(|&quote| text.strip_prefix(quote)?.strip_suffix(quote));
    let text = quoted.unwrap_or(text);
    match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(text),
    }
}

fn wait_for_terminal(timeout: Duration) -> bool {
    let mut terminal = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut terminal, 1, timeout.as_millis() as i32) };
    terminal.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) == 0
}

fn refresh_app_entries(settings: Settings) -> Result<()> {
    if settings.menu_entry {
        crate::desktop_entry::set_menu_entry(true, settings.opens_window())?;
    }
    if settings.link_handler {
        crate::desktop_entry::set_link_handler(true, settings.opens_window())?;
    }
    Ok(())
}

pub fn add_shortcut() -> Result<()> {
    let mut settings = Settings::load()?;
    settings.menu_entry = true;
    refresh_app_entries(settings)?;
    settings.save()
}

pub fn open() -> Result<()> {
    let window = gui::available() && Settings::load().map_or(true, Settings::opens_window);
    if window || (!available() && gui::available()) {
        gui::run(None, Start::Menu)
    } else {
        run(None, Start::Menu)
    }
}

pub fn run(library: Option<PathBuf>, start_with: Start) -> Result<()> {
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
    let _open = reopen::mark_open()?;
    let mut terminal = ratatui::try_init()?;
    let mut launcher = Launcher::new(library);
    if let Err(error) = refresh_app_entries(launcher.settings) {
        launcher.add_log(&format!("{error:#}"));
    }
    launcher.check_for_roblox_update();
    let played = playtime::total();
    if !played.is_zero() {
        launcher.add_log(&playtime::describe(played));
    }
    launcher.begin(start_with);
    let start = Instant::now();
    let color = std::env::var_os("NO_COLOR").is_none();
    while !stop.load(Ordering::Relaxed) {
        launcher.look_for_running_roblox();
        launcher.poll_job();
        launcher.poll_roblox_update();
        if launcher.leaves_while_playing() {
            return Ok(());
        }
        terminal.draw(|frame| view::draw(frame, &launcher, start.elapsed(), color))?;
        if !wait_for_terminal(if launcher.playing() { PLAYING_FRAME_INTERVAL } else { FRAME_INTERVAL }) {
            break;
        }
        while event::poll(Duration::ZERO)? {
            if let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
                && launcher.key(key)
            {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_or_dropped_path_is_understood() {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert_eq!(typed_path(" ~/Downloads/Roblox.xapk "), home.join("Downloads/Roblox.xapk"));
        assert_eq!(typed_path("'/tmp/my apks'"), PathBuf::from("/tmp/my apks"));
        assert_eq!(typed_path("/tmp/it's here"), PathBuf::from("/tmp/it's here"));
    }

    #[test]
    fn declining_vr_leaves_it_off() {
        for declined in [KeyCode::Char('n'), KeyCode::Esc, KeyCode::Enter] {
            let mut app = Launcher::new(None);
            app.settings.vr = false;
            app.page = Page::ConfirmVr;
            app.key(KeyEvent::new(declined, KeyModifiers::NONE));
            assert!(!app.settings.vr);
            assert!(matches!(app.page, Page::Section(section, 0) if SECTIONS[section].title == "vr"));
        }
    }

    #[test]
    fn typing_a_path_never_triggers_shortcuts() {
        let mut app = Launcher::new(None);
        app.page = Page::OwnApks;
        for typed in "/q/e".chars() {
            assert!(!app.key(KeyEvent::new(KeyCode::Char(typed), KeyModifiers::NONE)));
        }
        assert_eq!(app.own_apks, "/q/e");
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.page == Page::InstallSource(1));
    }
}
