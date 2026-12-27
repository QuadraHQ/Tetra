use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use ab_glyph::{Font, GlyphId, PxScale, ScaleFont};
use ash::vk;

use crate::jni::classes::roblox::{FocusedTextBox, TextBoxStyle, focused_text_box};
use crate::overlay::panel::Panel;
use crate::ui_font::font;

const BAR_HEIGHT: f32 = 56.0;
const BAR_TEXT_SIZE: f32 = 26.0;
const BAR_PADDING: f32 = 18.0;
const BAR_BACKGROUND: [u8; 4] = [0x23, 0x25, 0x2a, 0xff];
const CARET_WIDTH: f32 = 2.0;
const MASK: char = '\u{2022}';
const ALIGN_END: i32 = 1;
const ALIGN_MIDDLE: i32 = 2;
const VERTICAL_CENTER: i32 = 1;
const VERTICAL_BOTTOM: i32 = 2;

#[derive(Clone)]
pub struct Shown {
    pub panel: Arc<Panel>,
    pub origin: [f32; 2],
    pub scale: f32,
    pub revision: u64,
}

struct Layout {
    lines: Vec<Vec<(GlyphId, f32)>>,
    widths: Vec<f32>,
    caret: (usize, f32),
}

fn lay_out<F: Font>(scaled: &impl ScaleFont<F>, text: &str, cursor: usize, wrap_at: Option<f32>) -> Layout {
    let mut layout = Layout { lines: vec![Vec::new()], widths: vec![0.0], caret: (0, 0.0) };
    let mut previous = None;
    for (at, letter) in text.chars().enumerate() {
        let line = layout.lines.len() - 1;
        if at == cursor {
            layout.caret = (line, layout.widths[line]);
        }
        let id = scaled.glyph_id(letter);
        let kern = previous.map_or(0.0, |previous| scaled.kern(previous, id));
        let advance = scaled.h_advance(id);
        let full = wrap_at.is_some_and(|width| !layout.lines[line].is_empty() && layout.widths[line] + kern + advance > width);
        if letter == '\n' || full {
            layout.lines.push(Vec::new());
            layout.widths.push(0.0);
            previous = None;
            if letter == '\n' {
                continue;
            }
            if at == cursor {
                layout.caret = (line + 1, 0.0);
            }
        }
        let line = layout.lines.len() - 1;
        let x = layout.widths[line] + previous.map_or(0.0, |previous| scaled.kern(previous, id));
        layout.lines[line].push((id, x));
        layout.widths[line] = x + advance;
        previous = Some(id);
    }
    if cursor >= text.chars().count() {
        let line = layout.lines.len() - 1;
        layout.caret = (line, layout.widths[line]);
    }
    layout
}

fn blend(panel: &mut Panel, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    if x < 0 || y < 0 || x as u32 >= panel.extent.width || y as u32 >= panel.extent.height {
        return;
    }
    let at = (y as u32 * panel.extent.width + x as u32) as usize * 4;
    let pixel = &mut panel.pixels[at..at + 4];
    let added = coverage.clamp(0.0, 1.0) * f32::from(color[3]) / 255.0;
    let below = f32::from(pixel[3]) / 255.0 * (1.0 - added);
    let alpha = added + below;
    if alpha <= 0.0 {
        return;
    }
    for channel in 0..3 {
        pixel[channel] = ((f32::from(color[channel]) * added + f32::from(pixel[channel]) * below) / alpha).round() as u8;
    }
    pixel[3] = (alpha * 255.0).round() as u8;
}

fn draw(text: &str, cursor: usize, style: &TextBoxStyle, background: Option<[u8; 4]>) -> Panel {
    let extent = vk::Extent2D { width: style.width.max(1.0) as u32, height: style.height.max(1.0) as u32 };
    let pixels = background.unwrap_or_default().repeat((extent.width * extent.height) as usize);
    let mut panel = Panel { extent, pixels };
    let Some(font) = font() else { return panel };
    let size = PxScale::from(style.font_size);
    let scaled = font.as_scaled(size);
    let [left, top, right, bottom] = style.padding;
    let inner_width = (style.width - left - right).max(1.0);
    let inner_height = (style.height - top - bottom).max(1.0);
    let layout = lay_out(&scaled, text, cursor, style.wrapped.then_some(inner_width));
    let line_height = scaled.ascent() - scaled.descent() + scaled.line_gap();
    let total = line_height * layout.lines.len() as f32;
    let slack = inner_height - total;
    let mut first = top
        + match style.y_alignment {
            VERTICAL_CENTER => slack / 2.0,
            VERTICAL_BOTTOM => slack,
            _ => 0.0,
        };
    let caret_top = first + layout.caret.0 as f32 * line_height;
    first -= (caret_top + line_height - (top + inner_height)).max(0.0).min((-slack).max(0.0));
    let scroll = if style.wrapped { 0.0 } else { (layout.caret.1 + CARET_WIDTH - inner_width).max(0.0) };
    let start = |line: usize| {
        let spare = (inner_width - layout.widths[line]).max(0.0);
        left - scroll
            + match style.x_alignment {
                ALIGN_END => spare,
                ALIGN_MIDDLE => spare / 2.0,
                _ => 0.0,
            }
    };
    let inside = |x: i32| (x as f32) >= left.floor() && (x as f32) < left + inner_width + CARET_WIDTH;
    for (line, glyphs) in layout.lines.iter().enumerate() {
        let baseline = first + line as f32 * line_height + scaled.ascent();
        for &(id, x) in glyphs {
            let glyph = id.with_scale_and_position(size, ab_glyph::point(start(line) + x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    let x = bounds.min.x as i32 + gx as i32;
                    if inside(x) {
                        blend(&mut panel, x, bounds.min.y as i32 + gy as i32, style.color, coverage);
                    }
                });
            }
        }
    }
    let caret_x = (start(layout.caret.0) + layout.caret.1) as i32;
    let caret_y = first + layout.caret.0 as f32 * line_height;
    for y in caret_y as i32..(caret_y + scaled.ascent() - scaled.descent()) as i32 {
        for x in 0..CARET_WIDTH as i32 {
            blend(&mut panel, caret_x + x, y, style.color, 1.0);
        }
    }
    panel
}

fn placed(text_box: &FocusedTextBox, screen: vk::Extent2D, source: Option<(vk::Extent2D, [f32; 2])>) -> (TextBoxStyle, Option<[u8; 4]>, [f32; 2], f32) {
    if let Some((style, (source, offset))) = text_box.style.zip(source) {
        let scale = screen.width as f32 / (source.width as f32 - 2.0 * offset[0]).max(1.0);
        return (style, None, [(style.x - offset[0]) * scale, (style.y - offset[1]) * scale], scale);
    }
    let style = TextBoxStyle {
        x: 0.0,
        y: 0.0,
        width: screen.width as f32,
        height: BAR_HEIGHT,
        font_size: BAR_TEXT_SIZE,
        x_alignment: 0,
        y_alignment: VERTICAL_CENTER,
        color: [0xff; 4],
        wrapped: false,
        padding: [BAR_PADDING, 0.0, BAR_PADDING, 0.0],
    };
    (style, Some(BAR_BACKGROUND), [0.0, screen.height as f32 - BAR_HEIGHT], 1.0)
}

pub fn current(screen: vk::Extent2D, source: Option<(vk::Extent2D, [f32; 2])>) -> Option<Shown> {
    static CACHE: Mutex<Option<Shown>> = Mutex::new(None);
    let text_box = focused_text_box()?;
    let text = if text_box.hidden { MASK.to_string().repeat(text_box.text.chars().count()) } else { text_box.text.clone() };
    let (style, background, origin, scale) = placed(&text_box, screen, source);
    let mut hasher = DefaultHasher::new();
    (&text, text_box.cursor, background, style.wrapped, style.x_alignment, style.y_alignment, style.color).hash(&mut hasher);
    for number in [style.width, style.height, style.font_size, origin[0], origin[1], scale].into_iter().chain(style.padding) {
        number.to_bits().hash(&mut hasher);
    }
    let revision = hasher.finish();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.as_ref().is_none_or(|shown| shown.revision != revision) {
        let panel = Arc::new(draw(&text, text_box.cursor, &style, background));
        *cache = Some(Shown { panel, origin, scale, revision });
    }
    cache.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> TextBoxStyle {
        TextBoxStyle { x: 100.0, y: 50.0, width: 200.0, height: 40.0, font_size: 20.0, x_alignment: 0, y_alignment: 1, color: [255, 0, 0, 255], wrapped: false, padding: [0.0; 4] }
    }

    fn inked(panel: &Panel) -> Vec<u32> {
        (0..panel.pixels.len() / 4).filter(|at| panel.pixels[at * 4 + 3] > 128).map(|at| at as u32 % panel.extent.width).collect()
    }

    #[test]
    fn text_is_drawn_in_its_box_with_its_color_and_alignment() {
        if font().is_none() {
            return;
        }
        let left = draw("hello", 5, &style(), None);
        assert_eq!((left.extent.width, left.extent.height), (200, 40));
        assert!(left.pixels.chunks(4).filter(|pixel| pixel[3] > 0).all(|pixel| pixel[..3] == [255, 0, 0]));
        assert!(*inked(&left).iter().max().unwrap() < 100);
        let right = draw("hello", 5, &TextBoxStyle { x_alignment: ALIGN_END, ..style() }, None);
        assert!(*inked(&right).iter().min().unwrap() > 100);
    }

    #[test]
    fn a_box_follows_the_picture_and_one_without_a_place_gets_the_bar() {
        let text_box = FocusedTextBox { id: 1, text: String::new(), cursor: 0, multiline: false, hidden: false, style: Some(style()) };
        let screen = vk::Extent2D { width: 2000, height: 1000 };
        let (_, background, origin, scale) = placed(&text_box, screen, Some((vk::Extent2D { width: 1000, height: 500 }, [0.0, 0.0])));
        assert_eq!((background, origin, scale), (None, [200.0, 100.0], 2.0));
        let (_, background, origin, _) = placed(&text_box, screen, None);
        assert_eq!((background, origin), (Some(BAR_BACKGROUND), [0.0, 944.0]));
    }
}
