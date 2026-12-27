use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use ratatui::style::Color;
use serde_json::{Map, Value};

use super::in_game::InGame;
use super::OverlaySettings;
use super::field::{Setting, choice, toggle};

const RELOAD_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub(super) vr: bool,
    pub(super) roblox_version: usize,
    pub(super) menu_transparent: bool,
    pub(super) overlay: OverlaySettings,
    pub(super) in_game: InGame,
    pub(super) start_roblox: bool,
    while_playing: usize,
    pub(super) interface: usize,
    pub(super) window_scale: usize,
    pub(super) logo: bool,
    pub(super) rounded: bool,
    pub(super) compact: bool,
    pub(super) menu_entry: bool,
    pub(super) link_handler: bool,
    pub mods_folder: bool,
    pub discord: bool,
    pub block_telemetry: bool,
    pub gray_sky: bool,
    pub lighting_updates: bool,
    pub system_scaling: bool,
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
    gpu: usize,
    cpu_cores: usize,
    model_detail: usize,
    fixed_quality: usize,
    cursor: usize,
    font: usize,
    accent: usize,
    animation: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            vr: false,
            roblox_version: 0,
            menu_transparent: true,
            overlay: OverlaySettings::default(),
            in_game: InGame::default(),
            start_roblox: false,
            while_playing: 0,
            interface: 0,
            window_scale: 1,
            logo: true,
            rounded: true,
            compact: false,
            menu_entry: false,
            link_handler: false,
            mods_folder: false,
            discord: false,
            block_telemetry: false,
            gray_sky: false,
            lighting_updates: true,
            system_scaling: true,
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
            gpu: 0,
            cpu_cores: 0,
            model_detail: 0,
            fixed_quality: 0,
            cursor: 0,
            font: 0,
            accent: 0,
            animation: 0,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferredGpu {
    Integrated,
    Discrete,
}

pub(super) struct Section {
    pub title: &'static str,
    pub rows: &'static [Setting<Settings>],
}

pub(super) const WINDOW_SCALES: [&str; 6] = ["75%", "100%", "125%", "150%", "175%", "200%"];

pub(super) const SECTIONS: [Section; 7] = [
    Section {
        title: "display",
        rows: &[
            choice("fps", "frame rate", "display follows the monitor, or the headset in vr", |s| &mut s.fps, &["display", "60", "72", "90", "120", "144", "165", "240", "unlimited"]),
            choice("vsync", "vsync", "off has the lowest lag but can tear", |s| &mut s.vsync, &["auto", "on", "off"]),
            toggle("fullscreen", "fullscreen", "fill the screen at launch", |s| &mut s.fullscreen),
            choice("window_size", "window size", "size of the window at launch", |s| &mut s.window_size, &["1280x720", "1600x900", "1920x1080", "2560x1440"]),
            choice("background_fps", "background fps", "desktop limit while another window is in use", |s| &mut s.background_fps, &["full", "60", "30", "15"]),
            choice("gpu", "graphics card", "which one draws roblox, if you have two", |s| &mut s.gpu, &["automatic", "integrated", "discrete"]),
            toggle("system_scaling", "system scaling", "let roblox follow the display scale. off keeps its own size", |s| &mut s.system_scaling),
        ],
    },
    Section {
        title: "performance",
        rows: &[
            toggle("gamemode", "gamemode", "ask feral gamemode for full processor speed", |s| &mut s.gamemode),
            choice("memory_limit", "memory limit", "close roblox instead of filling memory. needs systemd", |s| &mut s.memory_limit, &["off", "4 gib", "6 gib", "8 gib", "12 gib", "16 gib"]),
            toggle("background_saver", "background saver", "less processor use while roblox is in the background", |s| &mut s.background_saver),
            choice("cpu_cores", "processor cores", "the most cores roblox may use", |s| &mut s.cpu_cores, &["all", "2", "4", "6", "8", "12", "16"]),
            toggle("mangohud", "mangohud", "show the mangohud overlay if it is installed", |s| &mut s.mangohud),
        ],
    },
    Section {
        title: "graphics",
        rows: &[
            choice("texture_detail", "texture detail", "lower uses less graphics memory", |s| &mut s.texture_detail, &["full", "reduced", "low"]),
            toggle("grass", "grass", "off draws less in games with grass", |s| &mut s.grass),
            toggle("menu_blur", "menu blur", "blur the game behind the roblox menu", |s| &mut s.menu_blur),
            toggle("dynamic_resolution", "dynamic resolution", "let roblox lower the resolution to keep up. off is sharper", |s| &mut s.dynamic_resolution),
            choice("antialiasing", "antialiasing", "smooth jagged edges. higher costs more", |s| &mut s.antialiasing, &["roblox", "off", "2x", "4x"]),
            choice("model_detail", "model detail", "how far away models keep their detail", |s| &mut s.model_detail, &["roblox", "low", "high", "highest"]),
            choice("fixed_quality", "fixed quality", "hold one graphics level, from 1 to 21, whatever roblox picks", |s| &mut s.fixed_quality, &["roblox", "1", "3", "6", "10", "14", "18", "21"]),
            toggle("lighting_updates", "lighting updates", "off freezes some lighting, which is faster but can look wrong", |s| &mut s.lighting_updates),
            toggle("gray_sky", "gray sky", "replace the sky with plain gray", |s| &mut s.gray_sky),
        ],
    },
    Section {
        title: "vr",
        rows: &[
            toggle("vr", "vr", "on plays in your headset, off plays on the desktop. experimental", |s| &mut s.vr),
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
            choice("roblox_version", "version", "previous goes back if a roblox update causes trouble", |s| &mut s.roblox_version, &["current", "previous"]),
            choice("theme", "theme", "colors of the roblox app", |s| &mut s.theme, &["dark", "light"]),
            toggle("fps_counter", "fps counter", "roblox's own counter in the corner", |s| &mut s.fps_counter),
            toggle("usage_stats", "usage stats", "off stops some of the statistics roblox sends", |s| &mut s.usage_stats),
            toggle("block_telemetry", "block telemetry", "refuse connections to roblox's statistics and crash servers", |s| &mut s.block_telemetry),
            toggle("discord", "discord status", "show the game you are playing on discord", |s| &mut s.discord),
            toggle("close_on_leave", "close on leave", "quit when you leave a game", |s| &mut s.close_on_leave),
        ],
    },
    Section {
        title: "mods",
        rows: &[
            choice("cursor", "cursor", "the mouse pointer in games. set the custom file under advanced", |s| &mut s.cursor, &["roblox", "2006", "2013", "purple cross", "dot", "modern", "dark", "neon", "crosshair", "ring", "custom"]),
            choice("font", "font", "the text in roblox. set the custom file under advanced", |s| &mut s.font, &["roblox", "comic neue", "press start", "bangers", "vt323", "patrick hand", "atkinson", "custom"]),
            toggle("mods_folder", "mods folder", "use your own files from the mods folder in tetra's config folder", |s| &mut s.mods_folder),
        ],
    },
    Section {
        title: "launcher",
        rows: &[
            toggle("start_roblox", "start roblox", "launch roblox as soon as tetra opens", |s| &mut s.start_roblox),
            choice("while_playing", "while playing", "close the launcher once roblox runs. reopen brings it back afterwards", |s| &mut s.while_playing, &["stay open", "close", "reopen after"]),
            choice("interface", "opens as", "what tetra, the app menu entry and roblox links open", |s| &mut s.interface, &["window", "terminal"]),
            choice("window_scale", "interface size", "size of everything in the window. ctrl plus, minus and 0 change it too", |s| &mut s.window_scale, &WINDOW_SCALES),
            toggle("menu_entry", "app menu entry", "list tetra with your other apps", |s| &mut s.menu_entry),
            toggle("link_handler", "roblox links", "open the play button on roblox.com with tetra", |s| &mut s.link_handler),
            choice("accent", "accent", "color of the launcher", |s| &mut s.accent, &["tetra", "ocean", "forest", "sunset", "mono"]),
            choice("animation", "animation", "speed of the spinning logo", |s| &mut s.animation, &["normal", "slow", "fast", "off"]),
            toggle("logo", "logo", "show the logo on the main page", |s| &mut s.logo),
            toggle("rounded", "rounded borders", "round the corners of each panel", |s| &mut s.rounded),
            toggle("compact", "compact", "shorter logs and no logo", |s| &mut s.compact),
            toggle("update_check", "check for updates", "look for a new tetra and a new roblox", |s| &mut s.update_check),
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

pub(super) fn config_dir() -> PathBuf {
    crate::directories::config_home().join(crate::directories::NAME)
}

pub fn flags_path() -> PathBuf {
    config_dir().join("flags.json")
}

pub(super) fn replace_file(path: &Path, contents: &str) -> Result<()> {
    fs::create_dir_all(path.parent().context("missing launcher settings directory")?)?;
    let temporary = path.with_extension(format!("{}.new", std::process::id()));
    let result = fs::write(&temporary, contents).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.with_context(|| format!("saving {}", path.display()))
}

fn path() -> PathBuf {
    config_dir().join("launcher.json")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Zoom {
    In,
    Out,
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WhilePlaying {
    StayOpen,
    Close,
    ReopenAfter,
}

impl Settings {
    pub(super) fn zoom(self) -> f32 {
        [0.75, 1.0, 1.25, 1.5, 1.75, 2.0][self.window_scale]
    }

    pub(super) fn zoomed(mut self, key: Zoom) -> Self {
        self.window_scale = match key {
            Zoom::In => (self.window_scale + 1).min(WINDOW_SCALES.len() - 1),
            Zoom::Out => self.window_scale.saturating_sub(1),
            Zoom::Reset => Self::default().window_scale,
        };
        self
    }

    pub(super) fn opens_window(self) -> bool {
        self.interface == 0
    }

    pub(super) fn while_playing(self) -> WhilePlaying {
        [WhilePlaying::StayOpen, WhilePlaying::Close, WhilePlaying::ReopenAfter][self.while_playing]
    }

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
        let vr_before_0_4_1 = stored["flat"].as_bool().is_some_and(|flat| !flat);
        let mut settings = Self { vr: vr_before_0_4_1, overlay: OverlaySettings::load(&stored["vr_overlay"]), in_game: InGame::load(&stored["in_game"]), ..Self::default() };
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
        stored.insert("in_game".into(), self.in_game.save());
        stored.insert("vr_overlay".into(), self.overlay.save());
        Value::Object(stored)
    }

    pub(super) fn save(self) -> Result<()> {
        self.save_to(&path())
    }

    fn save_to(self, path: &Path) -> Result<()> {
        let mut stored = fs::read(path).ok().and_then(|contents| serde_json::from_slice::<Map<String, Value>>(&contents).ok()).unwrap_or_default();
        if let Value::Object(known) = self.to_json() {
            stored.extend(known);
        }
        replace_file(path, &Value::Object(stored).to_string())
    }

    pub fn in_game(self) -> InGame {
        self.in_game
    }

    pub fn preferred_gpu(self) -> Option<PreferredGpu> {
        [None, Some(PreferredGpu::Integrated), Some(PreferredGpu::Discrete)][self.gpu]
    }

    pub fn most_cpu_cores(self) -> Option<usize> {
        [None, Some(2), Some(4), Some(6), Some(8), Some(12), Some(16)][self.cpu_cores]
    }

    pub fn model_detail_distances(self) -> Option<[u32; 4]> {
        [None, Some([100, 200, 300, 400]), Some([500, 1000, 1500, 2000]), Some([1000, 2000, 3000, 4000])][self.model_detail]
    }

    pub fn fixed_quality(self) -> Option<u32> {
        [None, Some(1), Some(3), Some(6), Some(10), Some(14), Some(18), Some(21)][self.fixed_quality]
    }

    pub fn cursor_style(self) -> Option<usize> {
        self.cursor.checked_sub(1)
    }

    pub fn font_style(self) -> Option<usize> {
        self.font.checked_sub(1)
    }

    pub(super) fn accent(self) -> Color {
        [Color::Magenta, Color::Cyan, Color::Green, Color::LightRed, Color::Reset][self.accent]
    }

    pub(super) fn animation_speed(self) -> f32 {
        [1.0, 0.4, 2.0, 0.0][self.animation]
    }

    pub fn use_previous_roblox(self) -> bool {
        self.roblox_version == 1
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

    #[test]
    fn zooming_stops_at_both_ends_and_resets() {
        let settings = Settings::default();
        assert_eq!(settings.zoom(), 1.0);
        assert_eq!((0..9).fold(settings, |settings, _| settings.zoomed(Zoom::In)).zoom(), 2.0);
        assert_eq!((0..9).fold(settings, |settings, _| settings.zoomed(Zoom::Out)).zoom(), 0.75);
        assert_eq!(settings.zoomed(Zoom::In).zoomed(Zoom::Reset).zoom(), 1.0);
    }

    fn every_setting() -> impl Iterator<Item = &'static Setting<Settings>> {
        SECTIONS.iter().flat_map(|section| section.rows)
    }

    #[test]
    fn every_setting_survives_saving_in_every_state() {
        let mut settings = Settings::default();
        for _ in 0..12 {
            for setting in every_setting() {
                setting.change(&mut settings, false);
            }
            assert!(Settings::from_json(&settings.to_json()) == settings);
        }
    }

    #[test]
    fn settings_saved_by_older_versions_still_load() {
        let old = serde_json::json!({"flat": false, "fps": "72", "menu_transparent": false, "vr_overlay": {"cpu": false}});
        let loaded = Settings::from_json(&old);
        assert!(loaded.vr && !loaded.menu_transparent && !loaded.overlay.cpu);
        assert_eq!(loaded.fps_argument(), "72");
        assert_eq!(loaded.render_scale(), 1.0);
        assert_eq!(loaded.mirror(), Mirror::Full);
    }

    #[test]
    fn choices_match_the_values_the_runtime_uses() {
        let mut settings = Settings::default();
        for setting in every_setting() {
            for _ in 0..12 {
                setting.change(&mut settings, true);
                let _ = (settings.preferred_gpu(), settings.most_cpu_cores(), settings.model_detail_distances(), settings.fixed_quality());
                let _ = (settings.accent(), settings.animation_speed());
                assert!(settings.cursor_style().is_none_or(crate::mods::cursor_exists) && settings.font_style().is_none_or(crate::mods::font_exists));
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
        let start = Settings { vr: true, haptics: 1, ..Settings::default() };
        let [default, performance, quality] = &PRESETS;
        let changed = quality.applied_to(performance.applied_to(start));
        assert!(changed.vr && changed.haptics == 1 && changed.grass);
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
