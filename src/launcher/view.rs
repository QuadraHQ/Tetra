use std::f32::consts::TAU;
use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph, Wrap};

use super::field::Setting;
use super::advanced::TEXT_SETTINGS;
use super::in_game::InGame;
use super::settings::{PRESETS, SECTIONS};
use super::{ACTIONS, INSTALL_SOURCES, JobKind, Launcher, OverlaySettings, Page, VR_WARNING, is_problem};

const SUCCESS: Color = Color::Green;
const ERROR: Color = Color::Red;
const WARNING: Color = Color::Yellow;
const MENU_BACKGROUND: Color = Color::Rgb(24, 21, 34);
const MUTED: Style = Style::new().add_modifier(Modifier::DIM);

#[derive(Clone, Copy)]
struct Theme {
    color: bool,
    accent: Color,
    border: BorderType,
}

impl Theme {
    fn foreground(self, color: Color) -> Style {
        if self.color { Style::default().fg(color) } else { Style::default() }
    }

    fn selected(self) -> Style {
        self.foreground(self.accent).add_modifier(Modifier::BOLD)
    }
}

fn panel(title: &str, theme: Theme) -> Block<'static> {
    Block::bordered()
        .border_type(theme.border)
        .border_style(MUTED)
        .title_top(Span::raw(format!(" {title} ")))
}

pub fn draw(frame: &mut Frame<'_>, app: &Launcher, elapsed: Duration, color: bool) {
    let area = frame.area();
    let border = if app.settings.rounded { BorderType::Rounded } else { BorderType::Plain };
    let theme = Theme { color, accent: app.settings.accent(), border };
    if !app.settings.menu_transparent {
        frame.render_widget(Block::new().style(Style::new().fg(Color::White).bg(MENU_BACKGROUND)), area);
    }
    if area.width < 44 || area.height < 14 {
        frame.render_widget(Paragraph::new("enlarge the terminal").wrap(Wrap { trim: true }), area);
        return;
    }
    if app.page == Page::ConfirmVr {
        confirm_vr_view(frame, area, theme);
        return;
    }

    let angle = if app.failed || app.playing() { 0.0 } else { app.settings.animation_speed() * elapsed.as_secs_f32() / crate::splash::SECONDS_PER_TURN * TAU };
    if app.shows_loading_screen() {
        loading_view(frame, area, app, angle, theme);
        return;
    }

    let [header, workspace, logs, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(if app.settings.compact { 4 } else { (area.height / 3).min(area.height.saturating_sub(ACTIONS.len() as u16 + 2)).clamp(4, 15) }),
        Constraint::Length(1),
    ])
    .areas(area);
    let [sidebar, center] =
        Layout::horizontal([Constraint::Length(if area.width >= 72 { 21 } else { 18 }), Constraint::Min(0)]).areas(workspace);

    frame.render_widget(
        Paragraph::new(" tetra").style(Style::new().add_modifier(Modifier::BOLD)),
        header,
    );
    sidebar_view(frame, sidebar, app, theme);
    match app.page {
        Page::Home => runtime_view(frame, center, app, angle, theme),
        Page::InstallSource(row) => list_view(frame, center, "install roblox", row, theme, INSTALL_SOURCES.map(|(label, _)| (label, "", false)), INSTALL_SOURCES[row].1),
        Page::OwnApks => {
            let page = TextPage {
                title: "use my own apks",
                prompt: "type or paste the path",
                typed: &app.own_apks,
                help: "an .apk, .xapk, .apkm or .apks file, or a folder with the main apk and the split for your processor",
                mistake: None,
            };
            text_view(frame, center, page, theme);
        },
        Page::Presets(row) => list_view(frame, center, "presets", row, theme, PRESETS.map(|preset| (preset.label, "", false)), PRESETS[row].help),
        Page::Section(section, row) => settings_view(frame, center, SECTIONS[section].title, row, theme, SECTIONS[section].rows, app.settings),
        Page::Overlay(row) => settings_view(frame, center, "overlay", row, theme, OverlaySettings::options(), app.settings.overlay),
        Page::InGame(row) => settings_view(frame, center, "in game", row, theme, InGame::options(), app.settings.in_game),
        Page::Advanced(row) => {
            let fields = TEXT_SETTINGS.iter().map(|setting| match app.advanced.text(setting.key) {
                "" => (setting.label, "none", false),
                text => (setting.label, text, true),
            });
            list_view(frame, center, "advanced", row, theme, fields, TEXT_SETTINGS[row].help);
        }
        Page::EditText(row) => {
            let setting = &TEXT_SETTINGS[row];
            let page = TextPage { title: setting.label, prompt: "type or paste, or leave it empty", typed: &app.draft, help: setting.help, mistake: app.draft_mistake.as_deref() };
            text_view(frame, center, page, theme);
        }
        Page::ConfirmClear => confirm_view(
            frame,
            center,
            "clear data?",
            "delete local roblox settings, cache and app data? this cannot be undone.",
            theme,
        ),
        Page::ConfirmStop => confirm_view(frame, center, "stop roblox?", "close roblox now? you will leave the game you are in.", theme),
        Page::ConfirmVr => {}
    }
    logs_view(frame, logs, app, theme);

    let hint = match app.page {
        Page::Home if app.running(JobKind::Roblox) => " ↑↓ select  enter open  e problems  q quit, roblox keeps running",
        Page::Home if app.job.is_some() => " ↑↓ select  enter open  pgup/pgdn logs  e problems",
        Page::Home => " ↑↓ select  enter open  pgup/pgdn logs  e problems  q quit",
        Page::InstallSource(_) => " ↑↓ select  enter choose  esc back",
        Page::Advanced(_) => " ↑↓ select  enter edit  r clear  esc back",
        Page::EditText(_) => " enter save  ctrl+u clear  esc cancel",
        Page::OwnApks => " enter install  ctrl+u clear  esc back",
        Page::Presets(_) => " ↑↓ select  enter apply  esc back",
        Page::Section(..) | Page::Overlay(_) | Page::InGame(_) => " ↑↓ select  ←→ change  r default  esc back",
        Page::ConfirmClear | Page::ConfirmStop | Page::ConfirmVr => " y confirm  n or esc cancel",
    };
    frame.render_widget(Paragraph::new(hint).style(MUTED), footer);
}

fn confirm_vr_view(frame: &mut Frame<'_>, area: Rect, theme: Theme) {
    let warning = theme.foreground(WARNING).add_modifier(Modifier::BOLD);
    let block = Block::bordered().border_type(theme.border).border_style(warning);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [_, message, _] = Layout::vertical([Constraint::Fill(1), Constraint::Length(5), Constraint::Fill(1)]).areas(inner);
    let lines = vec![
        Line::styled(VR_WARNING, warning),
        Line::default(),
        Line::raw("Are you sure you want to enable it?"),
        Line::default(),
        Line::styled("y enable VR    n keep it off", theme.selected()),
    ];
    frame.render_widget(Paragraph::new(lines).centered(), message);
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
            Line::styled(format!("{marker}{}", action.label(app)), style)
        })
        .collect();
    frame.render_widget(Paragraph::new(rows), area);
}

fn colored(row: crate::splash::Row, theme: Theme) -> Line<'static> {
    let paint = |color: Option<[u8; 3]>| color.map_or_else(Style::default, |[r, g, b]| theme.foreground(Color::Rgb(r, g, b)));
    Line::from(row.into_iter().map(|(ch, color)| Span::styled(ch.to_string(), paint(color))).collect::<Vec<_>>())
}

fn loading_view(frame: &mut Frame<'_>, area: Rect, app: &Launcher, angle: f32, theme: Theme) {
    let [screen, footer] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let progress = app.progress.map(|percent| f32::from(percent) / 100.0);
    let rows = crate::splash::screen(angle, &app.status.to_lowercase(), progress, (screen.width as usize, screen.height as usize), theme.color);
    let height = (rows.len() as u16).min(screen.height);
    let position = Rect::new(screen.x, screen.y + (screen.height - height) / 2, screen.width, height);
    frame.render_widget(Paragraph::new(rows.into_iter().map(|row| colored(row, theme)).collect::<Vec<_>>()).centered(), position);
    let hint = if app.running(JobKind::Roblox) { " esc show the launcher  s stop  q quit, roblox keeps loading" } else { " esc show the launcher  s stop" };
    frame.render_widget(Paragraph::new(hint).style(MUTED), footer);
}

fn runtime_view(frame: &mut Frame<'_>, area: Rect, app: &Launcher, angle: f32, theme: Theme) {
    let panel = panel("runtime", theme);
    let inner = panel.inner(area);
    frame.render_widget(panel, area);
    let [logo_area, status_area, detail_area] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(inner.height.min(2)),
        Constraint::Length(inner.height.min(1)),
    ])
    .areas(inner);
    if logo_area.height > 0 && app.settings.logo && !app.settings.compact {
        let height = logo_area.height.min(26).min(logo_area.width / 2);
        let width = (height * 2).min(logo_area.width);
        let position = Rect::new(
            logo_area.x,
            logo_area.y + logo_area.height.saturating_sub(height) / 2,
            logo_area.width,
            height,
        );
        let lines = crate::splash::logo(angle, width as usize, height as usize, theme.color)
            .into_iter()
            .map(|row| colored(row, theme))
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
        let bar = crate::splash::progress_bar(f32::from(progress) / 100.0, detail_area.width as usize, theme.color);
        frame.render_widget(Paragraph::new(colored(bar, theme)).centered(), detail_area);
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

fn list_view<'a>(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    row: usize,
    theme: Theme,
    fields: impl IntoIterator<Item = (&'static str, &'a str, bool)>,
    help: &str,
) {
    let panel = panel(title, theme);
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

struct TextPage<'a> {
    title: &'a str,
    prompt: &'a str,
    typed: &'a str,
    help: &'a str,
    mistake: Option<&'a str>,
}

fn text_view(frame: &mut Frame<'_>, area: Rect, page: TextPage<'_>, theme: Theme) {
    let panel = panel(page.title, theme);
    let inner = panel.inner(area);
    frame.render_widget(panel, area);
    let shown = page.typed.chars().count().saturating_sub(inner.width.saturating_sub(3) as usize);
    let visible: String = page.typed.chars().skip(shown).collect();
    let [prompt, input, help] = Layout::vertical([Constraint::Length(2), Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    frame.render_widget(Paragraph::new(page.prompt).wrap(Wrap { trim: true }), prompt);
    frame.render_widget(Paragraph::new(format!("› {visible}▏")).style(theme.selected()), input);
    let (text, style) = page.mistake.map_or((page.help, MUTED), |mistake| (mistake, theme.foreground(ERROR)));
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }).style(style), help);
}

fn confirm_view(frame: &mut Frame<'_>, area: Rect, title: &str, question: &str, theme: Theme) {
    let panel = panel(title, theme);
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
    let panel = panel(title, theme);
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
    fn the_vr_question_takes_over_even_the_smallest_window() {
        let mut terminal = Terminal::new(TestBackend::new(44, 14)).unwrap();
        let mut app = Launcher::new(None);
        app.page = Page::ConfirmVr;
        terminal.draw(|frame| draw(frame, &app, Duration::ZERO, true)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect();
        for text in [VR_WARNING, "Are you sure you want to enable it?", "y enable VR    n keep it off"] {
            assert!(screen.contains(text));
        }
        assert!(!screen.contains("launch"));
    }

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
            Page::InstallSource(0),
            Page::InstallSource(1),
            Page::OwnApks,
            Page::Presets(0),
            Page::Presets(PRESETS.len() - 1),
            Page::InGame(0),
            Page::InGame(InGame::options().len() - 1),
            Page::Advanced(0),
            Page::EditText(TEXT_SETTINGS.len() - 1),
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
