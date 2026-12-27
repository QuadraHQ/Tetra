use std::time::Duration;

use eframe::egui::{self, Color32, Key, Modifiers, Ui};
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Color;

use super::widgets::{self, BRIGHT, MUTED, PROBLEM, TEXT, button, checkbox, dropdown, group, slider};
use crate::launcher::advanced::TEXT_SETTINGS;
use crate::splash;
use crate::launcher::field::{Field, Setting};
use crate::launcher::in_game::InGame;
use crate::launcher::settings::{PRESETS, SECTIONS, Settings, Zoom};
use crate::launcher::{INSTALL_SOURCES, JobKind, Launcher, OverlaySettings, Page, VR_WARNING, is_problem, typed_path};

const TABS: [(&str, &[&str]); 6] = [
    ("home", &[]),
    ("settings", &["display", "performance"]),
    ("game", &["roblox", "mods"]),
    ("overlay", &[]),
    ("vr", &[]),
    ("launcher", &["general", "advanced"]),
];
const SLIDERS: [&str; 6] = ["render_scale", "stick_deadzone", "haptics", "fixed_quality", "cpu_cores", "memory_limit"];
const TERMINAL_ONLY: [&str; 3] = ["rounded", "compact", "menu_transparent"];
const LOGO_ROWS: usize = 18;
const TWO_COLUMNS: f32 = 500.0;
const SPIN_INTERVAL: Duration = Duration::from_millis(50);
const OVERLAY_METRICS: usize = 13;

#[derive(Default)]
pub struct View {
    pub tab: usize,
    pub sub: [usize; TABS.len()],
    pub search: String,
    drafts: [Option<String>; TEXT_SETTINGS.len()],
    mistakes: [Option<String>; TEXT_SETTINGS.len()],
    apks: String,
}

fn accent(settings: Settings) -> Color32 {
    let [red, green, blue] = match settings.accent() {
        Color::Magenta => [0x9b, 0x6c, 0xde],
        Color::Cyan => [0x4f, 0xb0, 0xc8],
        Color::Green => [0x6a, 0xb8, 0x6a],
        Color::LightRed => [0xe0, 0x7a, 0x5f],
        _ => [0xc0, 0xc0, 0xc4],
    };
    Color32::from_rgb(red, green, blue)
}

type Change<S> = Box<dyn FnOnce(&mut S)>;

fn row<S: Copy + Default>(ui: &mut Ui, setting: &'static Setting<S>, current: S, accent: Color32) -> Option<Change<S>> {
    match setting.field {
        Field::Toggle(field) => {
            let mut copy = current;
            let response = checkbox(ui, setting.label, *field(&mut copy), accent).on_hover_text(setting.help);
            response.clicked().then(|| Box::new(move |values: &mut S| setting.change(values, false)) as Change<S>)
        }
        Field::Choice(field, choices) => {
            let mut copy = current;
            let selected = *field(&mut copy);
            let (response, picked) = if SLIDERS.contains(&setting.key) {
                slider(ui, setting.label, choices, selected, accent)
            } else {
                dropdown(ui, setting.key, setting.label, choices, selected)
            };
            response.on_hover_text(setting.help);
            picked.filter(|&picked| picked != selected).map(|picked| Box::new(move |values: &mut S| *field(values) = picked) as Change<S>)
        }
    }
}

fn matches(search: &str, label: &str, help: &str) -> bool {
    search.is_empty() || label.contains(search) || help.contains(search)
}

fn settings_rows(ui: &mut Ui, app: &mut Launcher, rows: &'static [Setting<Settings>], shown: impl Fn(&Setting<Settings>) -> bool) {
    for setting in rows.iter().filter(|setting| shown(setting)) {
        if let Some(change) = row(ui, setting, app.settings, accent(app.settings)) {
            app.change_settings(change);
        }
    }
}

fn section(title: &str) -> &'static [Setting<Settings>] {
    SECTIONS.iter().find(|section| section.title == title).map_or(&[], |section| section.rows)
}

fn section_group(ui: &mut Ui, app: &mut Launcher, title: &str) {
    group(ui, title, |ui| settings_rows(ui, app, section(title), |_| true));
}

fn in_game_rows(ui: &mut Ui, app: &mut Launcher, search: &str) {
    for setting in InGame::options().iter().filter(|setting| matches(search, setting.label, setting.help)) {
        if let Some(change) = row(ui, setting, app.settings.in_game, accent(app.settings)) {
            app.change_settings(|settings| change(&mut settings.in_game));
        }
    }
}

fn overlay_rows(ui: &mut Ui, app: &mut Launcher, rows: &'static [Setting<OverlaySettings>], search: &str) {
    for setting in rows.iter().filter(|setting| matches(search, setting.label, setting.help)) {
        if let Some(change) = row(ui, setting, app.settings.overlay, accent(app.settings)) {
            app.change_settings(|settings| change(&mut settings.overlay));
        }
    }
}

fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(egui::RichText::new(text.to_lowercase()).color(color)).wrap());
}

impl View {
    pub fn draw(&mut self, ui: &mut Ui, app: &mut Launcher) {
        let color = accent(app.settings);
        let find = ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::F));
        let zoom = ui.input_mut(|input| {
            [(Key::Plus, Zoom::In), (Key::Equals, Zoom::In), (Key::Minus, Zoom::Out), (Key::Num0, Zoom::Reset)].into_iter().find(|&(key, _)| input.consume_key(Modifiers::CTRL, key))
        });
        if let Some((_, zoom)) = zoom {
            app.change_settings(|settings| *settings = settings.zoomed(zoom));
        }
        let edges = egui::Margin::symmetric(8, 6);
        egui::Panel::top("header").frame(egui::Frame::new().fill(widgets::BACKGROUND).inner_margin(edges)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("tetra").color(BRIGHT));
                ui.label(egui::RichText::new(env!("CARGO_PKG_VERSION")).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let search = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("search  ctrl+f").desired_width(150.0));
                    if find {
                        search.request_focus();
                    }
                });
            });
            ui.add_space(4.0);
            let names = TABS.map(|(name, _)| name);
            let before = self.tab;
            widgets::tabs(ui, &names, &mut self.tab, color);
            if before != self.tab {
                self.search.clear();
            }
            let subs = TABS[self.tab].1;
            if !subs.is_empty() && self.search.is_empty() {
                ui.add_space(4.0);
                widgets::tabs(ui, subs, &mut self.sub[self.tab], color);
            }
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(widgets::BACKGROUND).inner_margin(edges)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.page(ui, app));
        });
        self.confirmation(ui.ctx(), app);
    }

    fn page(&mut self, ui: &mut Ui, app: &mut Launcher) {
        if !self.search.is_empty() {
            return self.results(ui, app);
        }
        if TABS[self.tab].0 == "home" {
            self.runtime(ui, app);
        }
        if ui.available_width() >= TWO_COLUMNS {
            ui.columns(2, |columns| {
                for (right, column) in columns.iter_mut().enumerate() {
                    self.column(column, app, right == 1);
                }
            });
        } else {
            self.column(ui, app, false);
            self.column(ui, app, true);
        }
    }

    fn column(&mut self, ui: &mut Ui, app: &mut Launcher, right: bool) {
        match (TABS[self.tab].0, self.sub[self.tab], right) {
            ("home", _, false) => self.install(ui, app),
            ("home", _, true) => logs(ui, app),
            ("settings", 0, false) => section_group(ui, app, "display"),
            ("settings", 0, true) => presets(ui, app),
            ("settings", _, false) => section_group(ui, app, "performance"),
            ("settings", _, true) => section_group(ui, app, "graphics"),
            ("game", 0, false) => section_group(ui, app, "roblox"),
            ("game", 0, true) => group(ui, "in game", |ui| in_game_rows(ui, app, "")),
            ("game", _, false) => section_group(ui, app, "mods"),
            ("game", _, true) => group(ui, "custom files", |ui| self.text_settings(ui, app, &["cursor_file", "font_file"])),
            ("overlay", _, false) => group(ui, "show", |ui| overlay_rows(ui, app, &OverlaySettings::options()[..OVERLAY_METRICS], "")),
            ("overlay", _, true) => group(ui, "layout", |ui| overlay_rows(ui, app, &OverlaySettings::options()[OVERLAY_METRICS..], "")),
            ("vr", _, false) => section_group(ui, app, "vr"),
            ("vr", _, true) => group(ui, "experimental", |ui| note(ui, VR_WARNING, MUTED)),
            (_, 0, false) => {
                let terminal = |setting: &Setting<Settings>| TERMINAL_ONLY.contains(&setting.key);
                group(ui, "launcher", |ui| settings_rows(ui, app, section("launcher"), |setting| !terminal(setting)));
            }
            (_, 0, true) => {
                data(ui, app);
                group(ui, "terminal only", |ui| settings_rows(ui, app, section("launcher"), |setting| TERMINAL_ONLY.contains(&setting.key)));
            }
            (_, _, false) => group(ui, "advanced", |ui| self.text_settings(ui, app, &["launch_wrapper", "environment", "fast_flags"])),
            (_, _, true) => {}
        }
    }

    fn results(&mut self, ui: &mut Ui, app: &mut Launcher) {
        let search = self.search.to_lowercase();
        for section in &SECTIONS {
            if section.rows.iter().any(|setting| matches(&search, setting.label, setting.help)) {
                group(ui, section.title, |ui| settings_rows(ui, app, section.rows, |setting| matches(&search, setting.label, setting.help)));
            }
        }
        if InGame::options().iter().any(|setting| matches(&search, setting.label, setting.help)) {
            group(ui, "in game", |ui| in_game_rows(ui, app, &search));
        }
        if OverlaySettings::options().iter().any(|setting| matches(&search, setting.label, setting.help)) {
            group(ui, "overlay", |ui| overlay_rows(ui, app, OverlaySettings::options(), &search));
        }
    }

    fn runtime(&mut self, ui: &mut Ui, app: &mut Launcher) {
        group(ui, "runtime", |ui| {
            if app.settings.logo {
                logo(ui, app);
            }
            let status = if app.failed { PROBLEM } else { TEXT };
            ui.vertical_centered(|ui| note(ui, &app.status, status));
            ui.add_space(4.0);
            if let Some(progress) = app.progress {
                ui.add(egui::ProgressBar::new(f32::from(progress) / 100.0).corner_radius(0.0).fill(accent(app.settings)).desired_height(8.0));
            } else if let Some(job) = app.job.as_ref().filter(|job| job.kind == JobKind::Roblox) {
                let cpu = job.cpu.map_or_else(|| "-".into(), |cpu| format!("{cpu:.0}%"));
                let ram = job.ram.map_or_else(|| "-".into(), |bytes| format!("{} mib", bytes / 1024 / 1024));
                let elapsed = job.elapsed().as_secs();
                ui.vertical_centered(|ui| note(ui, &format!("cpu {cpu}  ram {ram}  {}:{:02}", elapsed / 60, elapsed % 60), MUTED));
            }
            ui.add_space(4.0);
            let running = app.running(JobKind::Roblox);
            let enabled = running || (app.job.is_none() && app.library().is_some());
            if button(ui, if running { "stop" } else { "launch" }, enabled) {
                if running {
                    app.page = Page::ConfirmStop;
                } else {
                    app.start(JobKind::Roblox);
                }
            }
        });
    }

    fn install(&mut self, ui: &mut Ui, app: &mut Launcher) {
        if app.given_library.is_some() {
            return;
        }
        group(ui, "roblox", |ui| {
            let version = app.installed.as_ref().map_or_else(|| "not installed".into(), |installed| format!("version {}", installed.version));
            note(ui, &version, MUTED);
            ui.add_space(4.0);
            if app.running(JobKind::Install) {
                if button(ui, "cancel install", true)
                    && let Some(job) = app.job.as_mut()
                {
                    job.stop();
                }
                return;
            }
            let free = app.job.is_none();
            let label = if app.installed.is_none() { "install roblox" } else if app.roblox_update { "update roblox" } else { "check roblox" };
            if button(ui, label, free) {
                app.start(JobKind::Install);
            }
            ui.add_space(6.0);
            note(ui, INSTALL_SOURCES[1].1, MUTED);
            ui.add(egui::TextEdit::singleline(&mut self.apks).hint_text("path to an apk or folder").desired_width(f32::INFINITY));
            if button(ui, INSTALL_SOURCES[1].0, free && !self.apks.trim().is_empty()) {
                app.start_with(JobKind::Install, Some(typed_path(&self.apks)));
            }
        });
    }

    fn text_settings(&mut self, ui: &mut Ui, app: &mut Launcher, keys: &[&str]) {
        for (index, setting) in TEXT_SETTINGS.iter().enumerate().filter(|(_, setting)| keys.contains(&setting.key)) {
            ui.label(setting.label).on_hover_text(setting.help);
            let draft = self.drafts[index].get_or_insert_with(|| app.advanced.text(setting.key).to_owned());
            let field = ui.add(egui::TextEdit::singleline(draft).hint_text("none").desired_width(f32::INFINITY)).on_hover_text(setting.help);
            if field.changed() {
                self.mistakes[index] = None;
            }
            if field.lost_focus() && draft.trim() != app.advanced.text(setting.key) {
                self.mistakes[index] = app.advanced.set(setting, draft).err().map(|error| format!("{error:#}"));
            }
            if let Some(mistake) = &self.mistakes[index] {
                note(ui, mistake, PROBLEM);
            }
            ui.add_space(6.0);
        }
    }

    fn confirmation(&mut self, context: &egui::Context, app: &mut Launcher) {
        let question = match app.page {
            Page::ConfirmClear => "delete all local roblox data, including your sign-in?",
            Page::ConfirmStop => "stop roblox?",
            Page::ConfirmVr => "vr is experimental and may be buggy. turn it on?",
            _ => return,
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(context, |ui| {
            ui.set_width(280.0);
            note(ui, question, BRIGHT);
            ui.add_space(8.0);
            if button(ui, "yes", true) {
                answer = Some('y');
            }
            ui.add_space(4.0);
            if button(ui, "no", true) {
                answer = Some('n');
            }
        });
        if modal.should_close() {
            answer = answer.or(Some('n'));
        }
        if let Some(answer) = answer {
            app.confirm(KeyCode::Char(answer));
            app.page = Page::Home;
        }
    }
}

fn logo(ui: &mut Ui, app: &Launcher) {
    let speed = if app.failed || app.playing() { 0.0 } else { app.settings.animation_speed() };
    let turns = speed * ui.input(|input| input.time) as f32 / splash::SECONDS_PER_TURN;
    let mut job = egui::text::LayoutJob::default();
    for row in splash::logo(turns * std::f32::consts::TAU, LOGO_ROWS * 2, LOGO_ROWS, true) {
        for (letter, color) in row {
            let color = color.map_or(TEXT, |[red, green, blue]| Color32::from_rgb(red, green, blue));
            job.append(letter.encode_utf8(&mut [0; 4]), 0.0, egui::TextFormat::simple(widgets::font(), color));
        }
        job.append("\n", 0.0, egui::TextFormat::simple(widgets::font(), TEXT));
    }
    ui.vertical_centered(|ui| ui.add(egui::Label::new(job).extend()));
    if speed > 0.0 {
        ui.ctx().request_repaint_after(SPIN_INTERVAL);
    }
}

fn presets(ui: &mut Ui, app: &mut Launcher) {
    group(ui, "presets", |ui| {
        for preset in &PRESETS {
            if button(ui, preset.label, true) {
                app.change_settings(|settings| *settings = preset.applied_to(*settings));
            }
            note(ui, preset.help, MUTED);
            ui.add_space(6.0);
        }
    });
}

fn data(ui: &mut Ui, app: &mut Launcher) {
    group(ui, "data", |ui| {
        let free = app.job.is_none();
        if button(ui, "clear cache", free) {
            app.start(JobKind::ClearCache);
        }
        ui.add_space(4.0);
        if button(ui, "clear data", free) {
            app.page = Page::ConfirmClear;
        }
    });
}

fn logs(ui: &mut Ui, app: &mut Launcher) {
    group(ui, "log", |ui| {
        if checkbox(ui, "problems only", app.problems_only, accent(app.settings)).clicked() {
            app.problems_only = !app.problems_only;
        }
        egui::ScrollArea::vertical().id_salt("log").max_height(480.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
            for line in app.visible_logs() {
                note(ui, line, if is_problem(line) { PROBLEM } else { MUTED });
            }
        });
    });
}
