use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use crate::app::{ActiveModal, AppState};

pub fn render_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    match app.modal {
        ActiveModal::None | ActiveModal::VisualizerFull => {}
        ActiveModal::SessionSwitcher => render_session_switcher(frame, area, app),
        ActiveModal::PermissionPrompt => render_permission_modal(frame, area, app),
        ActiveModal::ModelPicker => render_model_picker(frame, area, app),
        ActiveModal::ModePicker => render_mode_picker(frame, area, app),
        ActiveModal::Help => render_help_modal(frame, area, app),
    }
}

fn centered_rect(pct_x: u16, pct_y: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - pct_y) / 2),
            Constraint::Percentage(pct_y),
            Constraint::Percentage((100 - pct_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - pct_x) / 2),
            Constraint::Percentage(pct_x),
            Constraint::Percentage((100 - pct_x) / 2),
        ])
        .split(vert[1])[1]
}

fn render_session_switcher(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(64, 60, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" Sessions [Ctrl+P] · Type to filter · [Enter] load · [Esc] close ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.accent_primary))
        .style(Style::default().bg(p.bg_elevated));

    let mut lines = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(" Search: ", Style::default().fg(p.accent_secondary)),
        Span::styled(
            format!("{}_", app.session_query),
            Style::default().fg(p.fg_primary),
        ),
    ]));
    lines.push(Line::default());

    let new_sel = app.session_selected == 0;
    lines.push(Line::from(Span::styled(
        " + New Session",
        Style::default()
            .fg(if new_sel { p.accent_primary } else { p.success })
            .bg(if new_sel {
                p.bg_user_card
            } else {
                p.bg_elevated
            })
            .add_modifier(Modifier::BOLD),
    )));

    for (i, s) in app.filtered_sessions().into_iter().take(16).enumerate() {
        let sel = app.session_selected == i + 1;
        let bg = if sel { p.bg_user_card } else { p.bg_elevated };
        let title = s
            .title
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or(&s.session_id);
        let short_id: String = s.session_id.chars().take(8).collect();
        lines.push(Line::from(vec![
            Span::styled(
                format!(" [{short_id}] "),
                Style::default().fg(p.fg_dim).bg(bg),
            ),
            Span::styled(
                title.to_string(),
                Style::default()
                    .fg(if sel { p.accent_primary } else { p.fg_primary })
                    .bg(bg),
            ),
        ]));
    }

    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn render_permission_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let Some(req) = &app.pending_permission else {
        return;
    };
    let popup = centered_rect(60, 44, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" Permission Required ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.warning))
        .style(Style::default().bg(p.bg_elevated));

    let tool_name = req
        .tool_call
        .as_ref()
        .and_then(|t| t.name.as_deref())
        .unwrap_or("tool");
    let tool_title = req
        .tool_call
        .as_ref()
        .and_then(|t| t.title.as_deref())
        .unwrap_or("");

    let mut lines = vec![
        Line::from(vec![
            Span::styled(" Tool: ", Style::default().fg(p.fg_muted)),
            Span::styled(
                tool_name.to_string(),
                Style::default()
                    .fg(p.accent_primary)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            format!(" {tool_title}"),
            Style::default().fg(p.fg_secondary),
        )),
        Line::default(),
    ];

    for (i, opt) in req.options.iter().enumerate() {
        let sel = i == app.picker_selected;
        let bg = if sel { p.bg_user_card } else { p.bg_elevated };
        lines.push(Line::from(Span::styled(
            format!(" [{}] {}", i + 1, opt.name),
            Style::default()
                .fg(if sel { p.accent_primary } else { p.fg_primary })
                .bg(bg)
                .add_modifier(if sel {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        )));
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        " [Enter/y] approve · [1-9] choose · [n/Esc] cancel",
        Style::default().fg(p.fg_dim),
    )));

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        popup,
    );
}

fn render_model_picker(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(54, 56, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" Select Model (/model) ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.accent_secondary))
        .style(Style::default().bg(p.bg_elevated));

    let lines: Vec<Line<'static>> = app
        .models
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let sel = i == app.picker_selected;
            let active = app.current_model_id.as_deref() == Some(m.model_id.as_str());
            let bg = if sel { p.bg_user_card } else { p.bg_elevated };
            let mark = if active { "● " } else { "  " };
            Line::from(Span::styled(
                format!(" {mark}{}", m.name),
                Style::default()
                    .fg(if sel { p.accent_primary } else { p.fg_primary })
                    .bg(bg),
            ))
        })
        .collect();

    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn render_mode_picker(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(54, 42, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" Select Agent Mode (/mode) ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.accent_secondary))
        .style(Style::default().bg(p.bg_elevated));

    let lines: Vec<Line<'static>> = app
        .modes
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let sel = i == app.picker_selected;
            let active = app.current_mode_id.as_deref() == Some(m.id.as_str());
            let bg = if sel { p.bg_user_card } else { p.bg_elevated };
            let mark = if active { "● " } else { "  " };
            Line::from(vec![
                Span::styled(
                    format!(" {mark}{:<14} ", m.name),
                    Style::default()
                        .fg(if sel { p.accent_primary } else { p.fg_primary })
                        .bg(bg),
                ),
                Span::styled(
                    m.description.clone().unwrap_or_default(),
                    Style::default().fg(p.fg_muted).bg(bg),
                ),
            ])
        })
        .collect();

    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn render_help_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(64, 62, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" xagy Keybindings [Esc / ?] ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.accent_primary))
        .style(Style::default().bg(p.bg_elevated));

    let rows = [
        (
            "Enter / Shift+Enter",
            "Send prompt / insert newline (Kitty)",
        ),
        ("@file / /cmd", "Fuzzy file picker / slash-command menu"),
        ("Tab", "Toggle Right Sidebar (tool calls & files)"),
        (
            "Enter / d",
            "Open inline Diff Inspector (s = unified/split)",
        ),
        ("t / Ctrl+T", "Expand or collapse Thinking block"),
        ("Ctrl+Y", "Copy latest code block (OSC 52 + clipboard)"),
        ("[ / ] or Alt+[/]", "Jump to previous / next User Prompt"),
        ("Ctrl+P", "Fuzzy Session Switcher (resume or new)"),
        ("v / Ctrl+V", "Cycle Gargantua visualizer (mini/full/off)"),
        ("/model / /mode", "Switch active model or permission mode"),
        ("/theme", "Cycle theme tier (dark / ansi / watcher)"),
        ("Ctrl+C", "Cancel active generation (or quit when idle)"),
    ];

    let lines: Vec<Line<'static>> = rows
        .into_iter()
        .map(|(k, desc)| {
            Line::from(vec![
                Span::styled(
                    format!("  {k:<22} "),
                    Style::default()
                        .fg(p.accent_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(desc.to_string(), Style::default().fg(p.fg_primary)),
            ])
        })
        .collect();

    frame.render_widget(Paragraph::new(lines).block(block), popup);
}
