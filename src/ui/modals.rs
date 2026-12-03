use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear;

use crate::app::{ActiveModal, AppState};
use crate::theme::ThemePalette;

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

fn draw_cinema_modal_box(area: Rect, buf: &mut Buffer, title: &str, p: &ThemePalette) {
    let scrim = p.bg_elevated;
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ')
                    .set_style(Style::default().bg(scrim).fg(p.fg_secondary));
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
    for y in area.y..area.y + area.height {
        if let Some(c) = buf.cell_mut((area.x, y)) {
            c.set_char('│')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
        if let Some(c) = buf.cell_mut((area.x + area.width - 1, y)) {
            c.set_char('│')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
    }

    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    put_str(
        buf,
        area.x + 2,
        area.y,
        title,
        Style::default()
            .fg(inv_fg)
            .bg(p.accent_primary)
            .add_modifier(Modifier::BOLD),
        area.width.saturating_sub(4),
    );
}

fn put_str(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max_w: u16) {
    for (i, ch) in s.chars().take(max_w as usize).enumerate() {
        if let Some(c) = buf.cell_mut((x + i as u16, y)) {
            c.set_char(ch).set_style(style);
        }
    }
}

fn render_session_switcher(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(64, 58, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(popup, buf, " SELECT ACP SESSION [ENTER / ESC] ", p);

    let scrim = p.bg_elevated;
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    let mw = popup.width.saturating_sub(2);
    put_str(
        buf,
        popup.x + 2,
        popup.y + 1,
        &format!("FILTER: {}_", app.session_query),
        Style::default().fg(p.accent_secondary).bg(scrim),
        mw.saturating_sub(2),
    );

    let new_sel = app.session_selected == 0;
    let new_style = if new_sel {
        Style::default()
            .fg(inv_fg)
            .bg(p.accent_primary)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(p.success).bg(scrim)
    };
    put_str(
        buf,
        popup.x + 1,
        popup.y + 3,
        &format!("{} + New Session", if new_sel { "▶" } else { " " }),
        new_style,
        mw,
    );

    let max_rows = popup.height.saturating_sub(5) as usize;
    for (i, s) in app
        .filtered_sessions()
        .into_iter()
        .take(max_rows)
        .enumerate()
    {
        let sel = app.session_selected == i + 1;
        let title = s
            .title
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or(&s.session_id);
        let short_id: String = s.session_id.chars().take(8).collect();
        let line = format!("{} {} │ {}", if sel { "▶" } else { " " }, short_id, title);
        let st = if sel {
            Style::default()
                .fg(inv_fg)
                .bg(p.accent_primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_secondary).bg(scrim)
        };
        put_str(buf, popup.x + 1, popup.y + 4 + i as u16, &line, st, mw);
    }
}

fn render_permission_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let Some(req) = &app.pending_permission else {
        return;
    };
    let popup = centered_rect(58, 40, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(popup, buf, " PERMISSION REQUIRED [Y / N / ESC] ", p);

    let scrim = p.bg_elevated;
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    let mw = popup.width.saturating_sub(2);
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

    put_str(
        buf,
        popup.x + 2,
        popup.y + 2,
        &format!("TOOL: {tool_name}"),
        Style::default()
            .fg(p.accent_primary)
            .bg(scrim)
            .add_modifier(Modifier::BOLD),
        mw.saturating_sub(2),
    );
    put_str(
        buf,
        popup.x + 2,
        popup.y + 3,
        tool_title,
        Style::default().fg(p.fg_secondary).bg(scrim),
        mw.saturating_sub(2),
    );

    for (i, opt) in req.options.iter().enumerate() {
        let sel = i == app.picker_selected;
        let st = if sel {
            Style::default()
                .fg(inv_fg)
                .bg(p.accent_primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_primary).bg(scrim)
        };
        put_str(
            buf,
            popup.x + 1,
            popup.y + 5 + i as u16,
            &format!("{} [{}] {}", if sel { "▶" } else { " " }, i + 1, opt.name),
            st,
            mw,
        );
    }
}

fn render_model_picker(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(52, 54, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(popup, buf, " SELECT MODEL [ENTER / ESC] ", p);

    let scrim = p.bg_elevated;
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    let mw = popup.width.saturating_sub(2);
    let max_rows = popup.height.saturating_sub(3) as usize;

    for (i, m) in app.models.iter().take(max_rows).enumerate() {
        let sel = i == app.picker_selected;
        let active = app.current_model_id.as_deref() == Some(m.model_id.as_str());
        let st = if sel {
            Style::default()
                .fg(inv_fg)
                .bg(p.accent_primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_secondary).bg(scrim)
        };
        let mark = if active { "●" } else { " " };
        put_str(
            buf,
            popup.x + 1,
            popup.y + 2 + i as u16,
            &format!("{} {} {}", if sel { "▶" } else { " " }, mark, m.name),
            st,
            mw,
        );
    }
}

fn render_mode_picker(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(54, 38, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(popup, buf, " SELECT AGENT MODE [ENTER / ESC] ", p);

    let scrim = p.bg_elevated;
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    let mw = popup.width.saturating_sub(2);

    for (i, m) in app.modes.iter().enumerate() {
        let sel = i == app.picker_selected;
        let active = app.current_mode_id.as_deref() == Some(m.id.as_str());
        let st = if sel {
            Style::default()
                .fg(inv_fg)
                .bg(p.accent_primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_secondary).bg(scrim)
        };
        let mark = if active { "●" } else { " " };
        let line = format!(
            "{} {} {:<13} {}",
            if sel { "▶" } else { " " },
            mark,
            m.name,
            m.description.as_deref().unwrap_or("")
        );
        put_str(buf, popup.x + 1, popup.y + 2 + i as u16, &line, st, mw);
    }
}

fn render_help_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let popup = centered_rect(64, 58, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(popup, buf, " XAGY // KEYBINDINGS & CONTROLS ", p);

    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);
    let rows = [
        ("Enter / S-Enter", "Send prompt / insert newline (Kitty)"),
        ("@file / /cmd", "Fuzzy file picker / slash-command menu"),
        ("Tab", "Toggle Right Sidebar (tool calls & files)"),
        ("Enter / d", "Open Diff Inspector (s = unified / split)"),
        ("t / Ctrl+T", "Expand or collapse Thinking block"),
        ("Ctrl+Y", "Copy latest code block (OSC 52 + clipboard)"),
        ("[ / ]", "Jump to previous / next User Prompt"),
        ("Ctrl+P", "Fuzzy Session Switcher (resume or new)"),
        ("g / Ctrl+G", "Toggle Glass Transparency vs Solid Void"),
        (
            "v / Ctrl+V",
            "Cycle Gargantua visualizer (mini / full / off)",
        ),
        ("/model / /mode", "Switch active model or permission mode"),
        ("/theme", "Cycle theme tier (dark / ansi / watcher)"),
        ("Ctrl+C", "Cancel generation (or quit when idle)"),
    ];

    for (i, (k, desc)) in rows
        .iter()
        .take(popup.height.saturating_sub(3) as usize)
        .enumerate()
    {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 2 + i as u16,
            &format!("{k:<18} {desc}"),
            Style::default().fg(p.fg_primary).bg(scrim),
            mw,
        );
    }
}
