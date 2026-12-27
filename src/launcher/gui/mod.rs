mod pages;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use eframe::egui;

use super::{FRAME_INTERVAL, Launcher, PLAYING_FRAME_INTERVAL, Start, playtime, reopen};

const SIZE: [f32; 2] = [660.0, 740.0];
const SMALLEST: [f32; 2] = [420.0, 360.0];
const IDLE_INTERVAL: Duration = Duration::from_millis(500);
const FONT: &[u8] = include_bytes!("../../../data/fonts/ProggyClean.ttf");

struct Gui {
    launcher: Launcher,
    view: pages::View,
    polled: Instant,
    zoom: f32,
}

impl Gui {
    fn new(context: &egui::Context, launcher: Launcher) -> Self {
        style(context);
        Self { launcher, view: pages::View::default(), polled: Instant::now(), zoom: 1.0 }
    }

    fn poll(&mut self) -> bool {
        self.polled = Instant::now();
        self.launcher.look_for_running_roblox();
        self.launcher.poll_job();
        self.launcher.poll_roblox_update();
        self.launcher.leaves_while_playing()
    }

    fn resize(&mut self, context: &egui::Context) {
        let zoom = self.launcher.settings.zoom();
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        context.set_zoom_factor(zoom);
        context.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(SMALLEST.into()));
        context.send_viewport_cmd(egui::ViewportCommand::InnerSize(SIZE.into()));
    }

    fn interval(&self) -> Duration {
        match &self.launcher.job {
            Some(_) if self.launcher.playing() => PLAYING_FRAME_INTERVAL,
            Some(_) => FRAME_INTERVAL,
            None => IDLE_INTERVAL,
        }
    }
}

impl eframe::App for Gui {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        let interval = self.interval();
        if self.polled.elapsed() >= interval.min(FRAME_INTERVAL) && self.poll() {
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if context.input(|input| input.viewport().close_requested()) && !self.launcher.can_quit() {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.resize(context);
        context.request_repaint_after(self.interval());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.view.draw(ui, &mut self.launcher);
    }
}

fn style(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("proggy".into(), Arc::new(egui::FontData::from_static(FONT)));
    for family in [egui::FontFamily::Monospace, egui::FontFamily::Proportional] {
        fonts.families.entry(family).or_default().insert(0, "proggy".into());
    }
    context.set_fonts(fonts);
    context.set_theme(egui::Theme::Dark);
    context.options_mut(|options| options.zoom_with_keyboard = false);
    let mut style = egui::Style::default();
    for font in style.text_styles.values_mut() {
        *font = widgets::font();
    }
    style.spacing.item_spacing = egui::vec2(6.0, 2.0);
    style.spacing.interact_size.y = 18.0;
    style.interaction.selectable_labels = false;
    let visuals = &mut style.visuals;
    visuals.panel_fill = widgets::BACKGROUND;
    visuals.window_fill = widgets::PANEL;
    visuals.window_stroke = egui::Stroke::new(1.0, widgets::BORDER);
    visuals.extreme_bg_color = widgets::HEADER;
    visuals.override_text_color = Some(widgets::TEXT);
    visuals.window_corner_radius = egui::CornerRadius::ZERO;
    visuals.menu_corner_radius = egui::CornerRadius::ZERO;
    visuals.selection.bg_fill = widgets::BORDER;
    for widget in [&mut visuals.widgets.noninteractive, &mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active, &mut visuals.widgets.open] {
        widget.corner_radius = egui::CornerRadius::ZERO;
        widget.bg_fill = widgets::HEADER;
        widget.weak_bg_fill = widgets::HEADER;
        widget.bg_stroke = egui::Stroke::new(1.0, widgets::BORDER);
        widget.expansion = 0.0;
    }
    visuals.widgets.hovered.weak_bg_fill = widgets::RAISED;
    context.set_global_style(style);
}

pub fn available() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

pub fn run(library: Option<PathBuf>, start_with: Start) -> Result<()> {
    let _open = reopen::mark_open()?;
    let mut launcher = Launcher::new(library);
    launcher.windowed = true;
    if let Err(error) = super::refresh_app_entries(launcher.settings) {
        launcher.add_log(&format!("{error:#}"));
    }
    launcher.check_for_roblox_update();
    let played = playtime::total();
    if !played.is_zero() {
        launcher.add_log(&playtime::describe(played));
    }
    launcher.begin(start_with);
    let icon = eframe::icon_data::from_png_bytes(crate::desktop_entry::ICON_PNG).context("reading the window icon")?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(icon).with_app_id("org.quadrahq.Tetra").with_title("tetra").with_inner_size(SIZE).with_min_inner_size(SMALLEST),
        ..Default::default()
    };
    eframe::run_native("tetra", options, Box::new(|creation| Ok(Box::new(Gui::new(&creation.egui_ctx, launcher))))).map_err(|error| anyhow!("could not open the launcher window: {error}"))
}
