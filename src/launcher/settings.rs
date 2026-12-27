use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use serde_json::{Map, Value};

use super::OverlaySettings;
use super::field::{Setting, choice, toggle};

const RELOAD_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub(super) flat: bool,
    pub(super) menu_transparent: bool,
    pub(super) overlay: OverlaySettings,
    pub update_check: bool,
    pub fullscreen: bool,
    pub gamemode: bool,
    pub mangohud: bool,
    pub floating_menu: bool,
    pub close_on_leave: bool,
    pub fps_counter: bool,
    pub grass: bool,
    pub menu_blur: bool,
    pub dynamic_resolution: bool,
    pub background_saver: bool,
    pub usage_stats: bool,
    fps: usize,
    vsync: usize,
    window_size: usize,
    background_fps: usize,
    memory_limit: usize,
    render_scale: usize,
    mirror: usize,
    haptics: usize,
    stick_deadzone: usize,
    hand_pose: usize,
    antialiasing: usize,
    texture_detail: usize,
    theme: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            flat: true,
            menu_transparent: true,
            overlay: OverlaySettings::default(),
            update_check: true,
            fullscreen: false,
            gamemode: true,
            mangohud: false,
            floating_menu: true,
            close_on_leave: false,
            fps_counter: false,
            grass: true,
            menu_blur: true,
            dynamic_resolution: true,
            background_saver: false,
            usage_stats: true,
            fps: 0,
            vsync: 0,
            window_size: 0,
            background_fps: 0,
            memory_limit: 0,
            render_scale: 3,
            mirror: 2,
            haptics: 3,
            stick_deadzone: 0,
            hand_pose: 0,
            antialiasing: 0,
            texture_detail: 0,
            theme: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vsync {
    Auto,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirror {
    Off,
    Capped(u32),
    Full,
}

pub(super) struct Section {
    pub title: &'static str,
    pub rows: &'static [Setting<Settings>],
}

pub(super) const SECTIONS: [Section; 5] = [
    Section {
        title: "display",
        rows: &[
            toggle("flat", "flat screen", "play on the desktop without a headset", |s| &mut s.flat),
            choice("fps", "frame rate", "display follows the monitor, or the headset in vr", |s| &mut s.fps, &["display", "60", "72", "90", "120", "144", "165", "240", "unlimited"]),
            choice("vsync", "vsync", "off has the lowest lag but can tear", |s| &mut s.vsync, &["auto", "on", "off"]),
            toggle("fullscreen", "fullscreen", "fill the screen at launch", |s| &mut s.fullscreen),
            choice("window_size", "window size", "size of the window at launch", |s| &mut s.window_size, &["1280x720", "1600x900", "1920x1080", "2560x1440"]),
            choice("background_fps", "background fps", "flat screen limit while another window is in use", |s| &mut s.background_fps, &["full", "60", "30", "15"]),
        ],
    },
    Section {
        title: "performance",
        rows: &[
            toggle("gamemode", "gamemode", "ask feral gamemode for full processor speed", |s| &mut s.gamemode),
            choice("memory_limit", "memory limit", "close roblox instead of filling memory. needs systemd", |s| &mut s.memory_limit, &["off", "4 gib", "6 gib", "8 gib", "12 gib", "16 gib"]),
            toggle("background_saver", "background saver", "less processor use while roblox is in the background", |s| &mut s.background_saver),
            choice("texture_detail", "texture detail", "lower uses less graphics memory", |s| &mut s.texture_detail, &["full", "reduced", "low"]),
            toggle("grass", "grass", "off draws less in games with grass", |s| &mut s.grass),
            toggle("menu_blur", "menu blur", "blur the game behind the roblox menu", |s| &mut s.menu_blur),
            toggle("dynamic_resolution", "dynamic resolution", "let roblox lower the resolution to keep up. off is sharper", |s| &mut s.dynamic_resolution),
            choice("antialiasing", "antialiasing", "smooth jagged edges. higher costs more", |s| &mut s.antialiasing, &["roblox", "off", "2x", "4x"]),
            toggle("mangohud", "mangohud", "show the mangohud overlay if it is installed", |s| &mut s.mangohud),
        ],
    },
    Section {
        title: "vr",
        rows: &[
            choice("render_scale", "render scale", "eye resolution. lower is faster and blurrier", |s| &mut s.render_scale, &["50%", "70%", "85%", "100%", "120%", "150%"]),
            choice("mirror", "desktop mirror", "the left eye on the desktop. less leaves more for the headset", |s| &mut s.mirror, &["off", "30 fps", "full"]),
            choice("haptics", "vibration", "controller vibration strength", |s| &mut s.haptics, &["off", "low", "medium", "full"]),
            choice("stick_deadzone", "stick deadzone", "ignore small stick movement and drift", |s| &mut s.stick_deadzone, &["0%", "5%", "10%", "15%", "20%"]),
            choice("hand_pose", "hand direction", "aim points where the controller points. grip follows how you hold it", |s| &mut s.hand_pose, &["aim", "grip"]),
            toggle("floating_menu", "floating menu", "use roblox's movable vr menu", |s| &mut s.floating_menu),
        ],
    },
    Section {
        title: "roblox",
        rows: &[
            choice("theme", "theme", "colors of the roblox app", |s| &mut s.theme, &["dark", "light"]),
            toggle("fps_counter", "fps counter", "roblox's own counter in the corner", |s| &mut s.fps_counter),
            toggle("usage_stats", "usage stats", "off stops some of the statistics roblox sends", |s| &mut s.usage_stats),
            toggle("close_on_leave", "close on leave", "quit when you leave a game", |s| &mut s.close_on_leave),
        ],
    },
    Section {
        title: "launcher",
        rows: &[
            toggle("update_check", "check for updates", "look for a new tetra at launch", |s| &mut s.update_check),
            toggle("menu_transparent", "transparent", "use the terminal's own background", |s| &mut s.menu_transparent),
        ],
    },
];

pub(super) struct Preset {
    pub label: &'static str,
    pub help: &'static str,
    apply: fn(&mut Settings),
}

pub(super) const PRESETS: [Preset; 3] = [
    Preset { label: "roblox default", help: "leave graphics to roblox", apply: |_| {} },
    Preset {
        label: "performance",
        help: "highest frame rate on a weaker computer",
        apply: |s| {
            s.background_saver = true;
            s.grass = false;
            s.menu_blur = false;
            s.background_fps = 2;
            s.texture_detail = 1;
            s.antialiasing = 1;
            s.render_scale = 1;
            s.mirror = 0;
        },
    },
    Preset {
        label: "quality",
        help: "sharper picture on a strong graphics card",
        apply: |s| {
            s.dynamic_resolution = false;
            s.antialiasing = 3;
            s.render_scale = 4;
        },
    },
];

impl Preset {
    pub fn applied_to(&self, mut settings: Settings) -> Settings {
        let defaults = Settings::default();
        settings.background_saver = defaults.background_saver;
        settings.grass = defaults.grass;
        settings.menu_blur = defaults.menu_blur;
        settings.background_fps = defaults.background_fps;
        settings.texture_detail = defaults.texture_detail;
        settings.antialiasing = defaults.antialiasing;
        settings.render_scale = defaults.render_scale;
        settings.mirror = defaults.mirror;
        settings.dynamic_resolution = defaults.dynamic_resolution;
        (self.apply)(&mut settings);
        settings
    }
}

fn config_dir() -> PathBuf {
    crate::directories::config_home().join(crate::directories::NAME)
}

pub fn flags_path() -> PathBuf {
    config_dir().join("flags.json")
}

fn path() -> PathBuf {
    config_dir().join("launcher.json")
}

impl Settings {
    pub fn load() -> Result<Self> {
        Self::load_from(&path())
    }

    fn load_from(path: &Path) -> Result<Self> {
        let contents = match fs::read(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        };
        let stored: Value = serde_json::from_slice(&contents).with_context(|| format!("reading {}", path.display()))?;
        Ok(Self::from_json(&stored))
    }

    fn from_json(stored: &Value) -> Self {
        let mut settings = Self { overlay: OverlaySettings::load(&stored["vr_overlay"]), ..Self::default() };
        for setting in SECTIONS.iter().flat_map(|section| section.rows) {
            setting.load(&mut settings, stored);
        }
        settings
    }

    fn to_json(self) -> Value {
        let mut stored = Map::new();
        for setting in SECTIONS.iter().flat_map(|section| section.rows) {
            setting.save(self, &mut stored);
        }
        stored.insert("vr_overlay".into(), self.overlay.save());
        Value::Object(stored)
    }

    pub(super) fn save(self) -> Result<()> {
        let path = path();
        fs::create_dir_all(path.parent().context("missing launcher settings directory")?)?;
        let temporary = path.with_extension(format!("{}.new", std::process::id()));
        let result = fs::write(&temporary, self.to_json().to_string()).and_then(|()| fs::rename(&temporary, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.with_context(|| format!("saving {}", path.display()))
    }

    pub(super) fn fps_argument(self) -> &'static str {
        ["display", "60", "72", "90", "120", "144", "165", "240", "unlimited"][self.fps]
    }

    pub fn vsync(self) -> Vsync {
        [Vsync::Auto, Vsync::On, Vsync::Off][self.vsync]
    }

    pub fn window_size(self) -> (f64, f64) {
        [(1280.0, 720.0), (1600.0, 900.0), (1920.0, 1080.0), (2560.0, 1440.0)][self.window_size]
    }

    pub fn background_fps(self) -> Option<u32> {
        [None, Some(60), Some(30), Some(15)][self.background_fps]
    }

    pub(super) fn memory_limit_gib(self) -> Option<u32> {
        [None, Some(4), Some(6), Some(8), Some(12), Some(16)][self.memory_limit]
    }

    pub fn render_scale(self) -> f32 {
        [0.5, 0.7, 0.85, 1.0, 1.2, 1.5][self.render_scale]
    }

    pub fn mirror(self) -> Mirror {
        [Mirror::Off, Mirror::Capped(30), Mirror::Full][self.mirror]
    }

    pub fn haptic_strength(self) -> f32 {
        [0.0, 0.35, 0.7, 1.0][self.haptics]
    }

    pub fn stick_deadzone(self) -> f32 {
        [0.0, 0.05, 0.1, 0.15, 0.2][self.stick_deadzone]
    }

    pub fn hands_follow_grip(self) -> bool {
        self.hand_pose == 1
    }

    pub fn antialiasing_samples(self) -> Option<u32> {
        [None, Some(0), Some(2), Some(4)][self.antialiasing]
    }

    pub fn skipped_texture_levels(self) -> u32 {
        self.texture_detail as u32
    }

    pub fn theme(self) -> &'static str {
        ["dark", "light"][self.theme]
    }

    pub fn overlay(self) -> OverlaySettings {
        self.overlay
    }
}

struct Live {
    settings: Settings,
    modified: Option<SystemTime>,
    checked: Instant,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

pub fn live() -> Settings {
    if cfg!(test) {
        return Settings::default();
    }
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(live) = live.as_ref()
        && now.duration_since(live.checked) < RELOAD_INTERVAL
    {
        return live.settings;
    }
    let modified = fs::metadata(path()).and_then(|file| file.modified()).ok();
    if let Some(live) = live.as_mut()
        && live.modified == modified
    {
        live.checked = now;
        return live.settings;
    }
    let settings = Settings::load().unwrap_or_else(|error| {
        crate::log!("settings: {error:#}; keeping the previous settings");
        live.as_ref().map_or_else(Settings::default, |live| live.settings)
    });
    *live = Some(Live { settings, modified, checked: now });
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_setting() -> impl Iterator<Item = &'static Setting<Settings>> {
        SECTIONS.iter().flat_map(|section| section.rows)
    }

    #[test]
    fn every_setting_survives_saving_in_every_state() {
        let mut settings = Settings::default();
        for _ in 0..9 {
            for setting in every_setting() {
                setting.change(&mut settings, false);
            }
            assert!(Settings::from_json(&settings.to_json()) == settings);
        }
    }

    #[test]
    fn settings_saved_by_older_versions_still_load() {
        let old = serde_json::json!({"flat": true, "fps": "72", "menu_transparent": false, "vr_overlay": {"cpu": false}});
        let loaded = Settings::from_json(&old);
        assert!(loaded.flat && !loaded.menu_transparent && !loaded.overlay.cpu);
        assert_eq!(loaded.fps_argument(), "72");
        assert_eq!(loaded.render_scale(), 1.0);
        assert_eq!(loaded.mirror(), Mirror::Full);
    }

    #[test]
    fn choices_match_the_values_the_runtime_uses() {
        let mut settings = Settings::default();
        for setting in every_setting() {
            for _ in 0..9 {
                setting.change(&mut settings, true);
                let _ = (settings.vsync(), settings.window_size(), settings.background_fps(), settings.memory_limit_gib());
                let _ = (settings.mirror(), settings.haptic_strength(), settings.stick_deadzone(), settings.theme());
                assert_eq!(settings.antialiasing_samples().is_none(), settings.antialiasing == 0);
                assert!(crate::options::FpsLimit::parse(settings.fps_argument()).is_ok());
                let shown = every_setting().find(|s| s.key == "render_scale").unwrap().value(settings);
                assert_eq!(shown, format!("{:.0}%", settings.render_scale() * 100.0));
            }
        }
    }

    #[test]
    fn presets_only_touch_graphics_and_the_default_preset_undoes_the_others() {
        let start = Settings { flat: true, haptics: 1, ..Settings::default() };
        let [default, performance, quality] = &PRESETS;
        let changed = quality.applied_to(performance.applied_to(start));
        assert!(changed.flat && changed.haptics == 1 && changed.grass);
        assert!(changed != start);
        assert!(default.applied_to(changed) == start);
    }

    #[test]
    fn resetting_a_row_restores_its_default() {
        let mut settings = Settings::default();
        for setting in every_setting() {
            setting.change(&mut settings, false);
            setting.reset(&mut settings);
        }
        assert!(settings == Settings::default());
    }
}
