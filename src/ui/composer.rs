use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::files::fuzzy_filter;
use crate::app::{AppState, Focus};

pub fn composer_height(app: &AppState) -> u16 {
    let lines = app.composer.lines.len().clamp(1, 6) as u16;
    lines + 3 // 2 border lines + 1 bottom status/hint bar
}

pub fn render_composer(frame: &mut Frame, area: Rect, app: &AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);

    let p = &app.palette;
    let is_focused = app.focus == Focus::Composer && app.modal == crate::app::ActiveModal::None;
    let border_col = if is_focused { p.border_focus } else { p.border };

    let title = if is_focused {
        " Prompt [Enter] send · [Shift+Enter] newline · [@] file · [/] cmd "
    } else {
        " Prompt [i] focus "
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(p.bg_panel));

    let display_lines: Vec<Line<'static>> = if app.composer.is_empty() && !is_focused {
        vec![Line::from(Span::styled(
            "Press [i] to compose a prompt...",
            Style::default().fg(p.fg_dim),
        ))]
    } else {
        app.composer
            .lines
            .iter()
            .enumerate()
            .map(|(idx, l)| {
                let prefix = if idx == 0 { "› " } else { "  " };
                Line::from(vec![
                    Span::styled(
                        prefix.to_string(),
                        Style::default()
                            .fg(p.accent_primary)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(l.clone(), Style::default().fg(p.fg_primary)),
                ])
            })
            .collect()
    };

    frame.render_widget(Paragraph::new(display_lines).block(block), chunks[0]);

    if is_focused {
        let cur_line = &app.composer.lines[app.composer.row];
        let before_cursor: String = cur_line.chars().take(app.composer.col).collect();
        let x = chunks[0].x + 1 + 2 + before_cursor.width() as u16;
        let y = chunks[0].y + 1 + app.composer.row as u16;
        if x < chunks[0].x + chunks[0].width.saturating_sub(1)
            && y < chunks[0].y + chunks[0].height.saturating_sub(1)
        {
            frame.set_cursor_position((x, y));
        }
    }

    // Bottom status / telemetry / keybind bar
    let status = format!(
        " in {} · out {} · [Tab] sidebar · [Ctrl+P] sessions · [Ctrl+Y] copy · [t] think · [v] viz · [?] help",
        app.total_input_tokens, app.total_output_tokens
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            status,
            Style::default().fg(p.fg_muted).bg(p.bg_base),
        ))),
        chunks[1],
    );

    // Floating @file or /command autocomplete popup above composer
    if app.composer.file_popup.active {
        let matches = fuzzy_filter(&app.composer.file_popup.query, &app.workspace_files, 8);
        if !matches.is_empty() {
            let h = (matches.len() as u16 + 2).min(10);
            let popup_area = Rect {
                x: chunks[0].x + 1,
                y: chunks[0].y.saturating_sub(h),
                width: chunks[0].width.min(68),
                height: h,
            };
            frame.render_widget(Clear, popup_area);
            let block = Block::default()
                .title(format!(" @file: {} ", app.composer.file_popup.query))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(p.accent_secondary))
                .style(Style::default().bg(p.bg_elevated));
            let lines: Vec<Line<'static>> = matches
                .iter()
                .enumerate()
                .map(|(i, path)| {
                    let sel = i == app.composer.file_popup.selected;
                    let bg = if sel { p.bg_user_card } else { p.bg_elevated };
                    let fg = if sel { p.accent_primary } else { p.fg_primary };
                    Line::from(Span::styled(
                        format!(" {path} "),
                        Style::default().fg(fg).bg(bg),
                    ))
                })
                .collect();
            frame.render_widget(Paragraph::new(lines).block(block), popup_area);
        }
    } else if app.composer.cmd_popup.active {
        let matches = app.filtered_slash_commands();
        if !matches.is_empty() {
            let h = (matches.len() as u16 + 2).min(10);
            let popup_area = Rect {
                x: chunks[0].x + 1,
                y: chunks[0].y.saturating_sub(h),
                width: chunks[0].width.min(72),
                height: h,
            };
            frame.render_widget(Clear, popup_area);
            let block = Block::default()
                .title(format!(" /command: {} ", app.composer.cmd_popup.query))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(p.accent_primary))
                .style(Style::default().bg(p.bg_elevated));
            let lines: Vec<Line<'static>> = matches
                .iter()
                .enumerate()
                .map(|(i, cmd)| {
                    let sel = i == app.composer.cmd_popup.selected;
                    let bg = if sel { p.bg_user_card } else { p.bg_elevated };
                    Line::from(vec![
                        Span::styled(
                            format!(" /{:<12} ", cmd.name),
                            Style::default()
                                .fg(if sel {
                                    p.accent_primary
                                } else {
                                    p.accent_secondary
                                })
                                .bg(bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            cmd.description.clone(),
                            Style::default().fg(p.fg_muted).bg(bg),
                        ),
                    ])
                })
                .collect();
            frame.render_widget(Paragraph::new(lines).block(block), popup_area);
        }
    }
}
