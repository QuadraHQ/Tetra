use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub const BACKGROUND: Color32 = Color32::from_rgb(0x12, 0x12, 0x13);
pub const PANEL: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1c);
pub const HEADER: Color32 = Color32::from_rgb(0x22, 0x22, 0x25);
pub const RAISED: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x30);
pub const BORDER: Color32 = Color32::from_rgb(0x35, 0x35, 0x3a);
pub const EDGE: Color32 = Color32::from_rgb(0x05, 0x05, 0x05);
pub const TEXT: Color32 = Color32::from_rgb(0xd8, 0xd8, 0xda);
pub const BRIGHT: Color32 = Color32::WHITE;
pub const MUTED: Color32 = Color32::from_rgb(0x7c, 0x7c, 0x82);
pub const PROBLEM: Color32 = Color32::from_rgb(0xe0, 0x6c, 0x6c);
pub const FONT_SIZE: f32 = 13.0;
const ROW: f32 = 20.0;
const BOX: f32 = 9.0;

pub fn font() -> FontId {
    FontId::monospace(FONT_SIZE)
}

fn frame(ui: &Ui, rect: Rect, fill: Color32) {
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, EDGE), StrokeKind::Outside);
    ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, BORDER), StrokeKind::Inside);
}

fn write(ui: &Ui, at: egui::Pos2, anchor: Align2, text: &str, color: Color32) {
    ui.painter().text(at, anchor, text, font(), color);
}

pub fn group<R>(ui: &mut Ui, title: &str, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let outer = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, BORDER)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        ui.painter().rect_filled(header, CornerRadius::ZERO, HEADER);
        ui.painter().hline(header.x_range(), header.bottom(), Stroke::new(1.0, EDGE));
        write(ui, header.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, title, BRIGHT);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui)
        })
        .inner
    });
    ui.add_space(6.0);
    outer.inner
}

pub fn checkbox(ui: &mut Ui, label: &str, on: bool, accent: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let square = Rect::from_center_size(pos2(rect.left() + BOX / 2.0 + 1.0, rect.center().y), vec2(BOX, BOX));
    frame(ui, square, if on { accent } else { RAISED });
    let color = if on || response.hovered() { BRIGHT } else { MUTED };
    write(ui, pos2(square.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, label, color);
    response
}

pub fn tabs(ui: &mut Ui, names: &[&str], selected: &mut usize, accent: Color32) {
    let width = ui.available_width() / names.len() as f32;
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::hover());
    for (index, name) in names.iter().enumerate() {
        let rect = Rect::from_min_size(bar.min + vec2(width * index as f32, 0.0), vec2(width, bar.height()));
        let response = ui.interact(rect, ui.scope_id().with(("tab", name)), Sense::click());
        if response.clicked() {
            *selected = index;
        }
        let on = *selected == index;
        frame(ui, rect.shrink(1.0), if on || response.hovered() { RAISED } else { HEADER });
        if on {
            ui.painter().hline(rect.shrink(1.0).x_range(), rect.top() + 1.5, Stroke::new(2.0, accent));
        }
        write(ui, rect.center(), Align2::CENTER_CENTER, name, if on { BRIGHT } else { MUTED });
    }
}

pub fn button(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), sense);
    frame(ui, rect, if enabled && response.hovered() { RAISED } else { HEADER });
    write(ui, rect.center(), Align2::CENTER_CENTER, label, if enabled { TEXT } else { MUTED });
    enabled && response.clicked()
}

pub fn slider(ui: &mut Ui, label: &str, choices: &[&str], selected: usize, accent: Color32) -> (Response, Option<usize>) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW + 8.0), Sense::click_and_drag());
    let line = rect.top() + ROW / 2.0;
    write(ui, pos2(rect.left(), line), Align2::LEFT_CENTER, label, TEXT);
    write(ui, pos2(rect.right(), line), Align2::RIGHT_CENTER, choices[selected], TEXT);
    let track = Rect::from_min_max(pos2(rect.left(), rect.top() + ROW), pos2(rect.right(), rect.top() + ROW + 6.0));
    frame(ui, track, RAISED);
    let filled = (selected + 1) as f32 / choices.len() as f32;
    ui.painter().rect_filled(Rect::from_min_size(track.min, vec2(track.width() * filled, track.height())).shrink(1.0), CornerRadius::ZERO, accent);
    let picked = response.interact_pointer_pos().filter(|_| response.clicked() || response.drag_stopped()).map(|at| {
        let part = ((at.x - track.left()) / track.width()).clamp(0.0, 0.999);
        (part * choices.len() as f32) as usize
    });
    (response, picked)
}

pub fn dropdown(ui: &mut Ui, id: &str, label: &str, choices: &[&str], selected: usize) -> (Response, Option<usize>) {
    let mut picked = None;
    let response = ui
        .horizontal(|ui| {
            ui.set_height(ROW + 2.0);
            let (name, _) = ui.allocate_exact_size(vec2((ui.available_width() * 0.48).floor(), ROW), Sense::hover());
            write(ui, name.left_center(), Align2::LEFT_CENTER, label, TEXT);
            egui::ComboBox::from_id_salt(id).selected_text(choices[selected]).width(ui.available_width()).show_ui(ui, |ui| {
                for (index, choice) in choices.iter().enumerate() {
                    if ui.selectable_label(index == selected, *choice).clicked() {
                        picked = Some(index);
                    }
                }
            });
        })
        .response;
    (response, picked)
}
