use std::f32::consts::PI;
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LOGO_W: usize = 60;
const LOGO_H: usize = 26;
pub const SECONDS_PER_TURN: f32 = 3.2;
const FPS: u64 = 30;

const WORDMARK_LETTERS: &[(char, [&str; 6])] = &[
    ('t', [" _   ", "| |_ ", "| __|", "| |_ ", " \\__|", "     "]),
    ('e', ["      ", "  ___ ", " / _ \\", "|  __/", " \\___|", "      "]),
    ('a', ["       ", "  __ _ ", " / _` |", "| (_| |", " \\__,_|", "       "]),
    ('r', ["      ", " _ __ ", "| '__|", "| |   ", "|_|   ", "      "]),
];

fn wordmark(text: &str) -> Vec<String> {
    let mut rows = vec![String::new(); 6];
    for ch in text.chars() {
        let (_, glyph) = WORDMARK_LETTERS
            .iter()
            .find(|(c, _)| *c == ch)
            .expect("wordmark letter");
        let fits = !rows[0].is_empty()
            && rows.iter().zip(glyph).all(|(row, part)| {
                let (a, b) = (row.chars().last().unwrap(), part.chars().next().unwrap());
                a == ' ' || b == ' ' || a == b
            });
        for (row, part) in rows.iter_mut().zip(glyph) {
            if fits {
                let last = row.pop().unwrap();
                let first = part.chars().next().unwrap();
                row.push(if last == ' ' { first } else { last });
                row.push_str(&part[1..]);
            } else {
                row.push_str(part);
            }
        }
    }
    rows
}

#[derive(Clone, Copy)]
struct Rgb(u8, u8, u8);

impl Rgb {
    fn lerp(self, other: Rgb, t: f32) -> Rgb {
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb(mix(self.0, other.0), mix(self.1, other.1), mix(self.2, other.2))
    }
    fn scale(self, k: f32) -> Rgb {
        let s = |a: u8| (a as f32 * k).clamp(0.0, 255.0) as u8;
        Rgb(s(self.0), s(self.1), s(self.2))
    }
}

const TOP: Rgb = Rgb(0x6c, 0x1d, 0xb4);
const BOTTOM: Rgb = Rgb(0xff, 0x4f, 0x68);
const LINE: Rgb = Rgb(0xff, 0xff, 0xff);
const CORE: Rgb = Rgb(0x26, 0x1d, 0x36);

#[derive(Clone, Copy)]
enum Cell {
    Empty,
    Tile { shade: f32, color: Rgb },
    Line { shade: f32 },
    Core,
    Edge,
}

fn rotate(x: f32, y: f32, a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (x * c - y * s, x * s + y * c)
}

fn square_sdf(x: f32, y: f32, h: f32, a: f32) -> f32 {
    let (x, y) = rotate(x, y, -a);
    let (dx, dy) = (x.abs() - h, y.abs() - h);
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    outside + dx.max(dy).min(0.0)
}

fn rounded_square_sdf(x: f32, y: f32, h: f32, r: f32) -> f32 {
    let (dx, dy) = (x.abs() - (h - r), y.abs() - (h - r));
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    outside + dx.max(dy).min(0.0) - r
}

fn logo_at(u: f32, v: f32, lit: f32) -> Cell {
    let (x, y) = rotate(u, v, 15f32.to_radians());
    if rounded_square_sdf(x, y, 0.95, 0.2) > 0.0 {
        return Cell::Empty;
    }
    let turn = 0.5f32.atan();
    let fit = turn.cos() + turn.sin();
    let h1 = 0.80 / fit;
    let h2 = h1 / fit;
    let line = 0.065;
    if square_sdf(x, y, h1, turn).abs() < line || square_sdf(x, y, h2, 2.0 * turn).abs() < line {
        return Cell::Line { shade: lit };
    }
    if square_sdf(x, y, h2 * 0.36, 0.0) < 0.0 {
        return Cell::Core;
    }
    let gradient = ((v + 1.0) / 2.0).clamp(0.0, 1.0);
    Cell::Tile { shade: lit, color: TOP.lerp(BOTTOM, gradient) }
}

fn render_logo_size(angle: f32, width: usize, height: usize) -> Vec<Vec<Cell>> {
    let c = angle.cos();
    let lit = (0.35 + 0.65 * c.abs()) * (1.0 + 0.15 * angle.sin()).min(1.0);
    let mut grid = vec![vec![Cell::Empty; width]; height];
    for (row, line) in grid.iter_mut().enumerate() {
        let y = (row as f32 + 0.5) / height as f32 * 2.76 - 1.38;
        for (col, cell) in line.iter_mut().enumerate() {
            let x = (col as f32 + 0.5) / width as f32 * 2.76 - 1.38;
            if c.abs() < 0.05 {
                if x.abs() < 0.03 && y.abs() < 0.92 {
                    *cell = Cell::Edge;
                }
                continue;
            }
            *cell = logo_at(x / c, y, lit);
        }
    }
    grid
}

pub fn logo(angle: f32, width: usize, height: usize, color: bool) -> Vec<Vec<(char, Option<[u8; 3]>)>> {
    render_logo_size(angle, width, height).into_iter().map(|row| {
        row.into_iter().map(|cell| {
            let (ch, rgb) = cell_style(cell, color);
            (ch, rgb.map(|Rgb(r, g, b)| [r, g, b]))
        }).collect()
    }).collect()
}

const WORDMARK_COLOR: Rgb = Rgb(0xff, 0xff, 0xff);
const CREDIT: &str = "by quadra | quadrahq.org";
const STATUS_COLOR: Rgb = Rgb(0x9a, 0x96, 0xa6);
const BAR_REST_COLOR: Rgb = Rgb(0x4a, 0x46, 0x56);
pub const BAR_FILLED: char = '█';
pub const BAR_REST: char = '░';
const SMALLEST_LOGO: usize = 7;

pub type Row = Vec<(char, Option<[u8; 3]>)>;

fn paint(text: &str, Rgb(r, g, b): Rgb) -> Row {
    text.chars().map(|ch| (ch, Some([r, g, b]))).collect()
}

pub fn screen(angle: f32, status: &str, progress: Option<f32>, (width, height): (usize, usize), color: bool) -> Vec<Row> {
    let mut text = vec![Row::new()];
    text.extend(wordmark("tetra").iter().map(|row| paint(row, WORDMARK_COLOR)));
    text.push(paint(CREDIT, STATUS_COLOR));
    text.push(Row::new());
    text.push(paint(status, STATUS_COLOR));
    text.push(progress.map_or_else(Row::new, |fraction| progress_bar(fraction, width, color)));
    let logo_height = height.saturating_sub(text.len()).min(LOGO_H).min(width * LOGO_H / LOGO_W);
    if logo_height < SMALLEST_LOGO {
        return text;
    }
    let mut rows = logo(angle, logo_height * LOGO_W / LOGO_H, logo_height, color);
    rows.extend(text);
    rows
}

fn cell_style(cell: Cell, color: bool) -> (char, Option<Rgb>) {
    const RAMP: &[u8] = b".:-=+";
    match cell {
        Cell::Empty => (' ', None),
        Cell::Edge => ('|', Some(LINE.scale(0.8))),
        Cell::Core => (if color { '#' } else { ' ' }, Some(CORE)),
        Cell::Line { shade } => ('@', Some(LINE.scale(0.6 + 0.4 * shade))),
        Cell::Tile { shade, color: c } => {
            let i = ((shade * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1);
            (RAMP[i] as char, Some(c.scale(0.5 + 0.5 * shade)))
        }
    }
}

const ERROR_COLOR: Rgb = Rgb(0xff, 0x55, 0x55);
const EXIT_HINT: &str = "press Enter to close";

fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.saturating_sub(4).max(20);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

const BAR_WIDTH: usize = 40;

pub fn progress_bar(fraction: f32, width: usize, color: bool) -> Row {
    let fraction = fraction.clamp(0.0, 1.0);
    let bar = width.saturating_sub(8).clamp(10, BAR_WIDTH);
    let filled = (fraction * bar as f32).round() as usize;
    let percent = format!(" {:>3.0}%", fraction * 100.0);
    if !color {
        return paint(&format!("[{}{}]{percent}", "#".repeat(filled), "-".repeat(bar - filled)), STATUS_COLOR);
    }
    let mut row: Row = (0..filled).flat_map(|i| paint(&BAR_FILLED.to_string(), TOP.lerp(BOTTOM, i as f32 / bar as f32))).collect();
    row.extend(paint(&BAR_REST.to_string().repeat(bar - filled), BAR_REST_COLOR));
    row.extend(paint(&percent, STATUS_COLOR));
    row
}

fn centered(row: &[(char, Option<[u8; 3]>)], width: usize, color: bool) -> String {
    let mut line = " ".repeat(width.saturating_sub(row.len()) / 2);
    let mut current = None;
    for &(ch, wanted) in row {
        if color && wanted.is_some() && wanted != current {
            let [r, g, b] = wanted.unwrap_or_default();
            line.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
            current = wanted;
        }
        line.push(ch);
    }
    if current.is_some() {
        line.push_str("\x1b[0m");
    }
    line
}

pub fn frame(angle: f32, status: &str, width: usize, color: bool) -> Vec<String> {
    frame_with_error(angle, status, None, None, (width, LOGO_H * 2), color)
}

fn frame_with_error(angle: f32, status: &str, progress: Option<f32>, error: Option<&str>, (width, height): (usize, usize), color: bool) -> Vec<String> {
    let mut failure = Vec::new();
    if let Some(error) = error {
        failure.push(Row::new());
        failure.extend(wrap(error, width).iter().map(|line| paint(line, ERROR_COLOR)));
        failure.push(Row::new());
        failure.push(paint(EXIT_HINT, STATUS_COLOR));
    }
    let progress = progress.filter(|_| error.is_none());
    let mut rows = screen(angle, status, progress, (width, height.saturating_sub(failure.len() + 1)), color);
    rows.extend(failure);
    rows.iter().map(|row| centered(row, width, color)).collect()
}

fn terminal_size() -> (usize, usize) {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    if ok && ws.ws_col > 0 {
        (ws.ws_col as usize, ws.ws_row as usize)
    } else {
        (80, 40)
    }
}

const ENTER: &str = "\x1b[?1049h\x1b[?25l";
const LEAVE: &str = "\x1b[0m\x1b[?25h\x1b[?1049l";

extern "C" fn restore_and_exit(_: libc::c_int) {
    unsafe {
        libc::write(libc::STDERR_FILENO, LEAVE.as_ptr().cast(), LEAVE.len());
        libc::_exit(130);
    }
}

pub struct Splash {
    status: Arc<Mutex<String>>,
    error: Arc<Mutex<Option<String>>>,
    progress: Arc<Mutex<Option<f32>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    launcher: bool,
}

impl Splash {
    pub fn start(status: &str) -> Splash {
        crate::loading_screen::set_status(status);
        let status = Arc::new(Mutex::new(status.to_string()));
        let error = Arc::new(Mutex::new(None));
        let progress = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let animated = std::io::stderr().is_terminal() && std::env::var_os("TETRA_NO_SPLASH").is_none();
        let thread = if animated {
            crate::log::ECHO.store(false, Ordering::Relaxed);
            let (status, error, progress, stop) = (status.clone(), error.clone(), progress.clone(), stop.clone());
            Some(std::thread::spawn(move || animate(&status, &error, &progress, &stop)))
        } else {
            eprintln!("tetra: {}", status.lock().unwrap());
            None
        };
        let launcher = crate::launcher::is_child();
        if launcher {
            eprintln!("tetra-progress 0");
        }
        Splash { status, error, progress, stop, thread, launcher }
    }

    pub fn set_status(&self, text: &str) {
        crate::loading_screen::set_status(text);
        *self.status.lock().unwrap() = text.to_string();
        if self.thread.is_none() {
            eprintln!("tetra: {text}");
        }
    }

    pub fn set_progress(&self, fraction: f32) {
        let value = fraction.clamp(0.0, 1.0);
        crate::loading_screen::set_progress(value);
        let mut current = self.progress.lock().unwrap();
        let previous = *current;
        let next = previous.map_or(value, |shown| shown.max(value));
        *current = Some(next);
        if self.launcher && previous.map(percent) != Some(percent(next)) {
            eprintln!("tetra-progress {}", percent(next));
        }
    }

    pub fn hold(&self, duration: Duration) {
        if self.thread.is_some() {
            std::thread::sleep(duration);
        }
    }

    pub fn fail(&self, message: &str) {
        crate::loading_screen::set_status(message);
        if self.thread.is_none() {
            return;
        }
        *self.error.lock().unwrap() = Some(message.to_string());
        if std::io::stdin().is_terminal() {
            let _ = std::io::stdin().read_line(&mut String::new());
        } else {
            std::thread::sleep(Duration::from_secs(8));
        }
    }

    pub fn finish(self) {
        if self.launcher {
            crate::launcher::report_status("Roblox is running");
        }
    }
}

fn percent(fraction: f32) -> u8 {
    (fraction.clamp(0.0, 1.0) * 100.0).round() as u8
}

impl Drop for Splash {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
            crate::log::ECHO.store(true, Ordering::Relaxed);
        }
    }
}

fn animate(status: &Mutex<String>, error: &Mutex<Option<String>>, progress: &Mutex<Option<f32>>, stop: &AtomicBool) {
    let color = std::env::var_os("NO_COLOR").is_none();
    unsafe {
        libc::signal(libc::SIGINT, restore_and_exit as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, restore_and_exit as *const () as libc::sighandler_t);
    }
    let mut err = std::io::stderr().lock();
    let _ = write!(err, "{ENTER}");
    let start = Instant::now();
    let mut rest: Option<f32> = None;
    while !stop.load(Ordering::Relaxed) {
        let spun = start.elapsed().as_secs_f32() / SECONDS_PER_TURN * 2.0 * PI;
        let failure = error.lock().unwrap().clone();
        let angle = match failure {
            Some(_) => spun.min(*rest.get_or_insert((spun / (2.0 * PI)).ceil() * 2.0 * PI)),
            None => spun,
        };
        let size = terminal_size();
        let text = status.lock().unwrap().clone();
        let lines = frame_with_error(angle, &text, *progress.lock().unwrap(), failure.as_deref(), size, color);
        let top = size.1.saturating_sub(lines.len()) / 2;
        let mut buf = String::from("\x1b[H");
        buf.push_str(&"\x1b[2K\n".repeat(top));
        for line in &lines {
            buf.push_str("\x1b[2K");
            buf.push_str(line);
            buf.push('\n');
        }
        buf.push_str("\x1b[J");
        let _ = err.write_all(buf.as_bytes());
        let _ = err.flush();
        std::thread::sleep(Duration::from_millis(1000 / FPS));
    }
    let _ = write!(err, "{LEAVE}");
    let _ = err.flush();
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGTERM, libc::SIG_DFL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(row: &Row) -> String {
        row.iter().map(|(ch, _)| ch).collect()
    }

    #[test]
    fn the_bar_fills_in_proportion_and_fits_narrow_terminals() {
        let bar = |fraction, width| text(&progress_bar(fraction, width, false));
        assert_eq!(bar(0.5, 80).matches('#').count(), BAR_WIDTH / 2);
        assert!(bar(0.5, 80).ends_with(" 50%") && bar(2.0, 80).ends_with("100%"));
        assert_eq!(bar(-1.0, 80).matches('#').count(), 0);
        assert_eq!(bar(0.5, 20).len(), 12 + 2 + 5);
        assert_eq!(text(&progress_bar(0.5, 80, true)).matches(BAR_FILLED).count(), BAR_WIDTH / 2);
    }

    #[test]
    fn the_screen_fits_every_size_and_keeps_its_text() {
        for height in [11, 18, 24, 60] {
            let rows = screen(0.0, "loading", Some(0.25), (80, height), true);
            assert!(rows.len() <= height, "{height}");
            let lines: Vec<String> = rows.iter().map(text).collect();
            let credit = lines.iter().position(|line| line == CREDIT).unwrap();
            assert_eq!(lines[credit - 1], *wordmark("tetra").last().unwrap());
            assert_eq!(lines[credit + 2], "loading");
            assert!(lines[credit + 3].contains("25%"));
        }
    }

    #[test]
    fn a_failure_replaces_the_bar() {
        let failed = frame_with_error(0.0, "working", Some(0.25), Some("boom"), (80, 40), false);
        assert!(failed.iter().any(|line| line.trim() == "boom"));
        assert!(!failed.iter().any(|line| line.contains('%')));
    }
}
