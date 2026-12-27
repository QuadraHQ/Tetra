use std::f32::consts::TAU;
use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph, Wrap};

use super::field::Setting;
use super::settings::{PRESETS, SECTIONS};
use super::{ACTIONS, JobKind, Launcher, OverlaySettings, Page, is_problem};

const ACCENT: Color = Color::Magenta;
const SUCCESS: Color = Color::Green;
const ERROR: Color = Color::Red;
const MENU_BACKGROUND: Color = Color::Rgb(24, 21, 34);
const MUTED: Style = Style::new().add_modifier(Modifier::DIM);

#[derive(Clone, Copy)]
struct Theme(bool);

impl Theme {
    fn foreground(self, color: Color) -> Style {
        if self.0 { Style::default().fg(color) } else { Style::default() }
    }

    fn selected(self) -> Style {
        self.foreground(ACCENT).add_modifier(Modifier::BOLD)
    }
}

fn panel(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(MUTED)
        .title_top(Span::raw(format!(" {title} ")))
}

pub fn draw(frame: &mut Frame<'_>, app: &Launcher, elapsed: Duration, color: bool) {
    let area = frame.area();
    let theme = Theme(color);
    if !app.settings.menu_transparent {
        frame.render_widget(Block::new().style(Style::new().fg(Color::White).bg(MENU_BACKGROUND)), area);
    }
    if area.width < 44 || area.height < 14 {
        frame.render_widget(Paragraph::new("enlarge the terminal").wrap(Wrap { trim: true }), area);
        return;
    }

    let [header, workspace, logs, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length((area.height / 3).clamp(4, 15)),
        Constraint::Length(1),
    ])
    .areas(area);
    let [sidebar, center] =
        Layout::horizontal([Constraint::Length(if area.width >= 72 { 21 } else { 16 }), Constraint::Min(0)]).areas(workspace);

    frame.render_widget(
        Paragraph::new(" tetra").style(Style::new().add_modifier(Modifier::BOLD)),
        header,
    );
    sidebar_view(frame, sidebar, app, theme);
    match app.page {
        Page::Home => runtime_view(frame, center, app, elapsed, theme),
        Page::Presets(row) => list_view(frame, center, "presets", row, theme, PRESETS.map(|preset| (preset.label, "", false)), PRESETS[row].help),
        Page::Section(section, row) => settings_view(frame, center, SECTIONS[section].title, row, theme, SECTIONS[section].rows, app.settings),
        Page::Overlay(row) => settings_view(frame, center, "overlay", row, theme, OverlaySettings::options(), app.settings.overlay),
        Page::ConfirmClear => confirm_view(
            frame,
            center,
            "clear data?",
            "delete local roblox settings, cache and app data? this cannot be undone.",
            theme,
        ),
        Page::ConfirmStop => confirm_view(frame, center, "stop roblox?", "close roblox now? you will leave the game you are in.", theme),
    }
    logs_view(frame, logs, app, theme);

    let hint = match app.page {
        Page::Home if app.job.is_some() => " ↑↓ select  enter open  pgup/pgdn logs  e problems",
        Page::Home => " ↑↓ select  enter open  pgup/pgdn logs  e problems  q quit",
        Page::Presets(_) => " ↑↓ select  enter apply  esc back",
        Page::Section(..) | Page::Overlay(_) => " ↑↓ select  ←→ change  r default  esc back",
        Page::ConfirmClear | Page::ConfirmStop => " y confirm  n or esc cancel",
    };
    frame.render_widget(Paragraph::new(hint).style(MUTED), footer);
}

fn sidebar_view(frame: &mut Frame<'_>, area: Rect, app: &Launcher, theme: Theme) {
    let start = (app.selected + 1).saturating_sub(area.height as usize);
    let rows: Vec<Line<'_>> = ACTIONS
        .iter()
        .enumerate()
        .skip(start)
        .map(|(index, &action)| {
            let marker = if app.selected == index { " › " } else { "   " };
            let style = if app.unavailable(action) {
                MUTED
            } else if app.selected == index {
                theme.selected()
            } else {
                Style::default()
            };
            Line::styled(format!("{marker}{}", action.label(app.running_roblox())), style)
        })
        .collect();
    frame.render_widget(Paragraph::new(rows), area);
}

fn runtime_view(frame: &mut Frame<'_>, area: Rect, app: &Launcher, elapsed: Duration, theme: Theme) {
    let panel = panel("runtime");
    let inner = panel.inner(area);
    frame.render_widget(panel, area);
    let [logo_area, status_area, detail_area] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(inner.height.min(2)),
        Constraint::Length(inner.height.min(1)),
    ])
    .areas(inner);
    if logo_area.height > 0 {
        let height = logo_area.height.min(26).min(logo_area.width / 2);
        let width = (height * 2).min(logo_area.width);
        let position = Rect::new(
            logo_area.x,
            logo_area.y + logo_area.height.saturating_sub(height) / 2,
            logo_area.width,
            height,
        );
        let angle = if app.failed {
            0.0
        } else {
            elapsed.as_secs_f32() / crate::splash::SECONDS_PER_TURN * TAU
        };
        let lines = crate::splash::logo(angle, width as usize, height as usize, theme.0)
            .into_iter()
            .map(|row| {
                Line::from(
                    row.into_iter()
                        .map(|(ch, color)| {
                            let style = color.map_or_else(Style::default, |[r, g, b]| theme.foreground(Color::Rgb(r, g, b)));
                            Span::styled(ch.to_string(), style)
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines).centered(), position);
    }

    let status_style = if app.failed {
        theme.foreground(ERROR)
    } else if app.ready && app.job.is_some() {
        theme.foreground(SUCCESS)
    } else {
        Style::default()
    };
    frame.render_widget(
        Paragraph::new(app.status.to_lowercase())
            .centered()
            .wrap(Wrap { trim: true })
            .style(status_style.add_modifier(Modifier::BOLD)),
        status_area,
    );
    if let Some(progress) = app.progress {
        let width = detail_area.width.saturating_sub(5).min(32) as usize;
        let filled = (width * progress as usize).div_ceil(100);
        let bar = format!("{}{} {progress}%", "━".repeat(filled), "─".repeat(width - filled));
        frame.render_widget(Paragraph::new(bar).centered().style(theme.foreground(ACCENT)), detail_area);
    } else if let Some(job) = &app.job
        && job.kind == JobKind::Roblox
    {
        let cpu = job.cpu.map_or_else(|| "—".into(), |cpu| format!("{cpu:.0}%"));
        let ram = job.ram.map_or_else(|| "—".into(), |bytes| format!("{} mib", bytes / 1024 / 1024));
        let elapsed = job.elapsed().as_secs();
        let metrics = format!("cpu {cpu}  ram {ram}  {}:{:02}", elapsed / 60, elapsed % 60);
        frame.render_widget(Paragraph::new(metrics).centered().style(MUTED), detail_area);
    }
}

fn settings_view<S: Copy + Default>(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    row: usize,
    theme: Theme,
    rows: &[Setting<S>],
    settings: S,
) {
    let fields = rows.iter().map(|setting| {
        let value = setting.value(settings);
        (setting.label, value, value != setting.value(S::default()))
    });
    list_view(frame, area, title, row, theme, fields, rows[row].help);
}

fn list_view(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    row: usize,
    theme: Theme,
    fields: impl IntoIterator<Item = (&'static str, &'static str, bool)>,
    help: &str,
) {
    let panel = panel(title);
    let inner = panel.inner(area);
    frame.render_widget(panel, area);
    let help_height = if inner.height >= 6 { 2 } else { inner.height.saturating_sub(1).min(1) };
    let [list, help_area] = Layout::vertical([Constraint::Min(1), Constraint::Length(help_height)]).areas(inner);
    let fields: Vec<_> = fields.into_iter().collect();
    let label_width = fields.iter().map(|(label, ..)| label.len()).max().unwrap_or_default();
    let start = (row + 1).saturating_sub(list.height as usize);
    let rows = fields
        .into_iter()
        .enumerate()
        .skip(start)
        .map(|(index, (label, value, changed))| {
            let marker = if row == index { '›' } else { ' ' };
            let edited = if changed { " •" } else { "" };
            Line::styled(
                format!("{marker} {label:<label_width$}  {value}{edited}"),
                if row == index { theme.selected() } else { Style::default() },
            )
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(rows), list);
    frame.render_widget(Paragraph::new(help).wrap(Wrap { trim: true }).style(MUTED), help_area);
}

fn confirm_view(frame: &mut Frame<'_>, area: Rect, title: &str, question: &str, theme: Theme) {
    let panel = panel(title);
    let inner = panel.inner(area);
    frame.render_widget(panel, area);
    frame.render_widget(Paragraph::new(question).wrap(Wrap { trim: true }).style(theme.foreground(ERROR)), inner);
}

fn logs_view(frame: &mut Frame<'_>, area: Rect, app: &Launcher, theme: Theme) {
    let title = match (app.problems_only, app.scroll) {
        (false, 0) => "logs",
        (false, _) => "logs · paused",
        (true, 0) => "problems",
        (true, _) => "problems · paused",
    };
    let panel = panel(title);
    let inner = panel.inner(area);
    frame.render_widget(panel, area);
    let mut rows = app
        .visible_logs()
        .rev()
        .skip(app.scroll)
        .take(inner.height as usize)
        .map(|line| {
            let style = if is_problem(line) {
                theme.foreground(ERROR)
            } else {
                Style::default()
            };
            Line::styled(line.to_lowercase(), style)
        })
        .collect::<Vec<_>>();
    rows.reverse();
    frame.render_widget(Paragraph::new(rows), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn every_view_uses_lowercase_text_and_the_terminal_background() {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut app = Launcher::new(None);
        app.settings.menu_transparent = true;
        app.status = "Starting Roblox".into();
        app.progress = Some(35);
        app.add_log("Error: Roblox Runtime");

        let last_rows = SECTIONS.iter().enumerate().flat_map(|(section, content)| [Page::Section(section, 0), Page::Section(section, content.rows.len() - 1)]);
        let pages = [
            Page::Home,
            Page::Presets(0),
            Page::Presets(PRESETS.len() - 1),
            Page::Overlay(0),
            Page::Overlay(OverlaySettings::options().len() - 1),
            Page::ConfirmClear,
            Page::ConfirmStop,
        ];
        for page in pages.into_iter().chain(last_rows) {
            app.page = page;
            terminal.draw(|frame| draw(frame, &app, Duration::ZERO, true)).unwrap();
            let cells = terminal.backend().buffer().content();
            assert!(
                cells
                    .iter()
                    .all(|cell| cell.bg == Color::Reset && !cell.modifier.contains(Modifier::REVERSED))
            );
            assert!(cells.iter().all(|cell| !cell.symbol().chars().any(char::is_uppercase)));
        }
        app.settings.menu_transparent = false;
        terminal.draw(|frame| draw(frame, &app, Duration::ZERO, true)).unwrap();
        assert!(terminal.backend().buffer().content().iter().all(|cell| cell.bg == MENU_BACKGROUND));
    }
}
