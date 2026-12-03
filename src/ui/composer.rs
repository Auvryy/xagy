use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::files::fuzzy_filter;
use crate::app::{ActiveModal, AppState, Focus};
use crate::ui::layout::draw_hline;

pub fn composer_height(app: &AppState) -> u16 {
    let lines = app.composer.lines.len().clamp(1, 5) as u16;
    lines + 2 // 1 top hairline + N input lines + 1 bottom key-legend
}

pub fn render_composer(
    frame: &mut Frame,
    area: Rect,
    app: &AppState,
    line_col: Color,
    sidebar_x: Option<u16>,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Hairline separator
            Constraint::Min(1),    // Transparent prompt lines
            Constraint::Length(1), // Micro key-legend
        ])
        .split(area);

    let p = &app.palette;
    let bg = p.bg_base;
    let is_focused = app.focus == Focus::Composer && app.modal == ActiveModal::None;

    draw_hline(
        chunks[0],
        frame.buffer_mut(),
        line_col,
        bg,
        sidebar_x.map(|x| (x, '┴')),
    );

    // Subtle right-aligned prompt hint on the hairline
    let mode_hint = if is_focused {
        " [Enter] send · [Shift+Enter] newline · [@] file · [/] cmd "
    } else {
        " [i] focus prompt "
    };
    let hw = mode_hint.chars().count();
    if chunks[0].width as usize > hw + 12 {
        let hx = chunks[0].x + chunks[0].width - hw as u16 - 2;
        for (i, ch) in mode_hint.chars().enumerate() {
            if let Some(c) = frame.buffer_mut().cell_mut((hx + i as u16, chunks[0].y)) {
                c.set_char(ch)
                    .set_style(Style::default().fg(p.fg_dim).bg(bg));
            }
        }
    }

    let input_area = Rect {
        x: chunks[1].x.saturating_add(2),
        y: chunks[1].y,
        width: chunks[1].width.saturating_sub(4).max(10),
        height: chunks[1].height,
    };

    let display_lines: Vec<Line<'static>> = if app.composer.is_empty() && !is_focused {
        vec![Line::from(vec![
            Span::styled("› ", Style::default().fg(p.fg_dim).bg(bg)),
            Span::styled(
                "Press [i] to compose a prompt...",
                Style::default().fg(p.fg_dim).bg(bg),
            ),
        ])]
    } else {
        app.composer
            .lines
            .iter()
            .enumerate()
            .map(|(idx, l)| {
                let prefix = if idx == 0 {
                    if is_focused { "▸ " } else { "› " }
                } else {
                    "  "
                };
                Line::from(vec![
                    Span::styled(
                        prefix.to_string(),
                        Style::default()
                            .fg(if is_focused {
                                p.accent_primary
                            } else {
                                p.fg_dim
                            })
                            .bg(bg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(l.clone(), Style::default().fg(p.fg_primary).bg(bg)),
                ])
            })
            .collect()
    };

    frame.render_widget(
        Paragraph::new(display_lines).style(Style::default().bg(bg)),
        input_area,
    );

    if is_focused {
        let cur_line = &app.composer.lines[app.composer.row];
        let before_cursor: String = cur_line.chars().take(app.composer.col).collect();
        let x = input_area.x + 2 + before_cursor.width() as u16;
        let y = input_area.y + app.composer.row as u16;
        if x < input_area.x + input_area.width && y < input_area.y + input_area.height {
            frame.set_cursor_position((x, y));
        }
    }

    // Bottom micro key-legend (fully transparent Color::Reset, no background blotch)
    let legend = format!(
        "  IN {} · OUT {}  │  [Tab] SIDEBAR  [g] GLASS  [v] VIZ  [t] THINK  [Ctrl+Y] COPY  [Ctrl+P] SESSIONS  [?] HELP",
        app.total_input_tokens, app.total_output_tokens
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            legend,
            Style::default().fg(p.fg_dim).bg(bg),
        )))
        .style(Style::default().bg(bg)),
        chunks[2],
    );

    // Floating @file or /command autocomplete popup (agy-pulse crisp dark overlay)
    if app.composer.file_popup.active {
        let matches = fuzzy_filter(&app.composer.file_popup.query, &app.workspace_files, 8);
        if !matches.is_empty() {
            let h = (matches.len() as u16 + 2).min(10);
            let popup_area = Rect {
                x: input_area.x,
                y: chunks[0].y.saturating_sub(h),
                width: input_area.width.min(68),
                height: h,
            };
            render_floating_popup(
                frame,
                popup_area,
                &format!(" @FILE // {} ", app.composer.file_popup.query),
                matches
                    .iter()
                    .enumerate()
                    .map(|(i, path)| {
                        let sel = i == app.composer.file_popup.selected;
                        (sel, format!(" {path}"))
                    })
                    .collect(),
                p,
            );
        }
    } else if app.composer.cmd_popup.active {
        let matches = app.filtered_slash_commands();
        if !matches.is_empty() {
            let h = (matches.len() as u16 + 2).min(10);
            let popup_area = Rect {
                x: input_area.x,
                y: chunks[0].y.saturating_sub(h),
                width: input_area.width.min(72),
                height: h,
            };
            render_floating_popup(
                frame,
                popup_area,
                &format!(" /CMD // {} ", app.composer.cmd_popup.query),
                matches
                    .iter()
                    .enumerate()
                    .map(|(i, cmd)| {
                        let sel = i == app.composer.cmd_popup.selected;
                        (sel, format!(" /{:<12} {}", cmd.name, cmd.description))
                    })
                    .collect(),
                p,
            );
        }
    }
}

fn render_floating_popup(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    rows: Vec<(bool, String)>,
    p: &crate::theme::ThemePalette,
) {
    frame.render_widget(Clear, area);
    let buf = frame.buffer_mut();
    let scrim = p.bg_elevated;

    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ').set_style(Style::default().bg(scrim));
            }
        }
    }
    for x in area.x..area.x + area.width {
        if let Some(c) = buf.cell_mut((x, area.y)) {
            c.set_char('─')
                .set_style(Style::default().fg(p.accent_primary).bg(scrim));
        }
        if let Some(c) = buf.cell_mut((x, area.y + area.height - 1)) {
            c.set_char('─')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
    }
    for (i, ch) in title
        .chars()
        .take(area.width.saturating_sub(4) as usize)
        .enumerate()
    {
        if let Some(c) = buf.cell_mut((area.x + 2 + i as u16, area.y)) {
            c.set_char(ch).set_style(
                Style::default()
                    .fg(p.bg_base_rgb.into())
                    .bg(p.accent_primary)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    for (idx, (sel, text)) in rows
        .into_iter()
        .take(area.height.saturating_sub(2) as usize)
        .enumerate()
    {
        let y = area.y + 1 + idx as u16;
        let (fg, bg) = if sel {
            (
                Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2),
                p.accent_primary,
            )
        } else {
            (p.fg_secondary, scrim)
        };
        for x in area.x + 1..area.x + area.width.saturating_sub(1) {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ').set_style(Style::default().bg(bg));
            }
        }
        for (i, ch) in text
            .chars()
            .take(area.width.saturating_sub(2) as usize)
            .enumerate()
        {
            if let Some(c) = buf.cell_mut((area.x + 1 + i as u16, y)) {
                c.set_char(ch).set_style(Style::default().fg(fg).bg(bg));
            }
        }
    }
}
