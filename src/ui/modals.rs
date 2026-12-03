use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear;

use crate::app::{ActiveModal, AppState};
use crate::theme::ThemePalette;
use crate::ui::layout::{adjust_scroll, render_sleek_scrollbar};

pub fn render_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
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

fn render_session_switcher(frame: &mut Frame, area: Rect, app: &mut AppState) {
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
    let mw = popup.width.saturating_sub(3);
    let all_filtered: Vec<(String, String)> = app
        .filtered_sessions()
        .into_iter()
        .map(|s| {
            let title = s
                .title
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or(&s.session_id)
                .to_string();
            let short_id: String = s.session_id.chars().take(8).collect();
            (short_id, title)
        })
        .collect();

    put_str(
        buf,
        popup.x + 2,
        popup.y + 1,
        &format!(
            "FILTER: {}_  ({} matches)",
            app.session_query,
            all_filtered.len()
        ),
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

    let max_rows = popup.height.saturating_sub(5).max(1) as usize;
    if app.session_selected == 0 {
        app.session_scroll = 0;
    } else {
        let sess_cursor = app.session_selected.saturating_sub(1);
        adjust_scroll(&mut app.session_scroll, sess_cursor, max_rows);
    }
    let max_scroll = all_filtered.len().saturating_sub(max_rows);
    app.session_scroll = app.session_scroll.min(max_scroll);
    let scroll_start = app.session_scroll;

    for (i, (short_id, title)) in all_filtered
        .iter()
        .skip(scroll_start)
        .take(max_rows)
        .enumerate()
    {
        let abs_idx = scroll_start + i + 1;
        let sel = app.session_selected == abs_idx;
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

    if all_filtered.len() > max_rows {
        let sb_area = Rect {
            x: popup.x + popup.width.saturating_sub(2),
            y: popup.y + 4,
            width: 1,
            height: max_rows as u16,
        };
        let p_clone = app.palette.clone();
        render_sleek_scrollbar(
            frame,
            sb_area,
            all_filtered.len(),
            max_rows,
            scroll_start,
            &p_clone,
        );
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

fn render_model_picker(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = app.palette.clone();
    let popup = centered_rect(72, 54, area);
    frame.render_widget(Clear, popup);

    let fam_len = app.model_families.len();
    let max_rows = popup.height.saturating_sub(5).max(1) as usize;
    let focused = if fam_len == 0 {
        0
    } else {
        app.model_picker_family.min(fam_len - 1)
    };
    if fam_len > 0 {
        adjust_scroll(&mut app.model_picker_scroll, focused, max_rows);
        app.model_picker_scroll = app
            .model_picker_scroll
            .min(fam_len.saturating_sub(max_rows));
    } else {
        app.model_picker_scroll = 0;
    }
    let scroll_start = app.model_picker_scroll;

    {
        let buf = frame.buffer_mut();
        draw_cinema_modal_box(
            popup,
            buf,
            " Select Model · ↑↓ model · ←→ quality/tier · Enter apply ",
            &p,
        );

        let scrim = p.bg_elevated;
        let inv_fg = if p.is_ansi {
            Color::Black
        } else {
            Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
        };
        let mw = popup.width.saturating_sub(3);

        if fam_len == 0 {
            put_str(
                buf,
                popup.x + 2,
                popup.y + 2,
                "No models available from ACP backend.",
                Style::default().fg(p.fg_muted).bg(scrim),
                mw.saturating_sub(2),
            );
            return;
        }

        for (row_offset, (fi, fam)) in app
            .model_families
            .iter()
            .enumerate()
            .skip(scroll_start)
            .take(max_rows)
            .enumerate()
        {
            let y = popup.y + 2 + row_offset as u16;
            let is_focused = fi == focused;
            let is_active_fam = app
                .current_model_id
                .as_deref()
                .is_some_and(|cid| fam.variants.iter().any(|v| v.model_id == cid));
            let sel_vi = app
                .model_picker_variants
                .get(fi)
                .copied()
                .unwrap_or(0)
                .min(fam.variants.len().saturating_sub(1));

            let cursor = if is_focused { "▶" } else { " " };
            let dot = if is_active_fam { "●" } else { " " };
            let name_col = if is_focused {
                p.fg_primary
            } else {
                p.fg_secondary
            };
            let mut name_st = Style::default().fg(name_col).bg(scrim);
            if is_focused {
                name_st = name_st.add_modifier(Modifier::BOLD);
            }

            let name_str = format!(
                "{cursor} {dot} {:<20}",
                fam.name.chars().take(20).collect::<String>()
            );
            put_str(buf, popup.x + 1, y, &name_str, name_st, 25);

            let mut x = popup.x + 26;
            let max_x = popup.x + popup.width.saturating_sub(3);
            if fam.variants.len() > 1 {
                let arrow_col = if is_focused {
                    p.accent_primary
                } else {
                    p.fg_dim
                };
                put_str(buf, x, y, "◂ ", Style::default().fg(arrow_col).bg(scrim), 2);
                x += 2;
            } else {
                x += 2;
            }

            for (vi, var) in fam.variants.iter().enumerate() {
                let pill = format!(" {} ", var.label);
                let pw = pill.chars().count() as u16;
                if x + pw + 2 >= max_x {
                    break;
                }
                let is_sel_var = vi == sel_vi;
                let is_active_var = app.current_model_id.as_deref() == Some(var.model_id.as_str());
                let pill_st = if is_focused && is_sel_var {
                    Style::default()
                        .fg(inv_fg)
                        .bg(p.accent_primary)
                        .add_modifier(Modifier::BOLD)
                } else if is_sel_var || is_active_var {
                    Style::default()
                        .fg(p.accent_primary)
                        .bg(scrim)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(p.fg_dim).bg(scrim)
                };
                put_str(buf, x, y, &pill, pill_st, pw);
                x += pw + 1;
            }

            if fam.variants.len() > 1 && x + 1 < max_x {
                let arrow_col = if is_focused {
                    p.accent_primary
                } else {
                    p.fg_dim
                };
                put_str(buf, x, y, "▸", Style::default().fg(arrow_col).bg(scrim), 1);
            }
        }

        let sel_vi = app.model_picker_variants.get(focused).copied().unwrap_or(0);
        if let Some(variant) = app.model_families[focused].variants.get(sel_vi) {
            let footer_y = popup.y + popup.height.saturating_sub(2);
            let footer = format!(
                "Selected: {}  ({}/{})",
                variant.full_name,
                focused + 1,
                fam_len
            );
            put_str(
                buf,
                popup.x + 2,
                footer_y,
                &footer,
                Style::default().fg(p.fg_muted).bg(scrim),
                mw.saturating_sub(2),
            );
        }
    }

    if fam_len > max_rows {
        let sb_area = Rect {
            x: popup.x + popup.width.saturating_sub(2),
            y: popup.y + 2,
            width: 1,
            height: max_rows as u16,
        };
        render_sleek_scrollbar(frame, sb_area, fam_len, max_rows, scroll_start, &p);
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
            "Cycle Braille Pulse visualizer (mini / full / off)",
        ),
        (
            "Alt+M / /model",
            "Model & quality/Orchestrator tier selector (←→)",
        ),
        ("/mode", "Switch agent permission mode"),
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
