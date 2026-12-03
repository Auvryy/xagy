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
    let p = app.palette.clone();
    let popup = centered_rect(72, 60, area);
    frame.render_widget(Clear, popup);

    let all_filtered: Vec<(String, String, String, String)> = app
        .filtered_sessions()
        .into_iter()
        .map(|s| {
            let title = s
                .title
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or(&s.session_id)
                .to_string();
            let date = s
                .updated_at
                .as_deref()
                .map(format_short_timestamp)
                .unwrap_or_else(|| "          ".to_string());
            let dir = s
                .cwd
                .rsplit('/')
                .next()
                .filter(|d| !d.is_empty())
                .unwrap_or("~")
                .to_string();
            (s.session_id.clone(), date, dir, title)
        })
        .collect();

    let max_rows = popup.height.saturating_sub(5).max(1) as usize;
    if !all_filtered.is_empty() {
        app.session_selected = app.session_selected.min(all_filtered.len() - 1);
        adjust_scroll(&mut app.session_scroll, app.session_selected, max_rows);
        app.session_scroll = app
            .session_scroll
            .min(all_filtered.len().saturating_sub(max_rows));
    } else {
        app.session_selected = 0;
        app.session_scroll = 0;
    }
    let scroll_start = app.session_scroll;

    {
        let buf = frame.buffer_mut();
        draw_cinema_modal_box(
            popup,
            buf,
            " Resume Session · Enter load · Ctrl+N new · Esc close ",
            &p,
        );

        let scrim = p.bg_elevated;
        let inv_fg = if p.is_ansi {
            Color::Black
        } else {
            Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
        };
        let mw = popup.width.saturating_sub(3);

        put_str(
            buf,
            popup.x + 2,
            popup.y + 1,
            &format!(
                "Filter: {}_   ({} conversations)",
                app.session_query,
                all_filtered.len()
            ),
            Style::default().fg(p.accent_primary).bg(scrim),
            mw.saturating_sub(2),
        );
        for x in popup.x + 1..popup.x + popup.width.saturating_sub(1) {
            if let Some(c) = buf.cell_mut((x, popup.y + 2)) {
                c.set_char('─')
                    .set_style(Style::default().fg(p.divider).bg(scrim));
            }
        }

        if all_filtered.is_empty() {
            put_str(
                buf,
                popup.x + 2,
                popup.y + 3,
                "No matching conversations. Press Ctrl+N to start a new session.",
                Style::default().fg(p.fg_muted).bg(scrim),
                mw.saturating_sub(2),
            );
            return;
        }

        for (i, (sid, date, dir, title)) in all_filtered
            .iter()
            .skip(scroll_start)
            .take(max_rows)
            .enumerate()
        {
            let abs_idx = scroll_start + i;
            let sel = app.session_selected == abs_idx;
            let is_cur = app.session_id.as_deref() == Some(sid.as_str());
            let mark = if is_cur { "●" } else { " " };
            let line = format!(
                "{} {mark} {date}  {:<12} │ {title}",
                if sel { "▶" } else { " " },
                dir.chars().take(12).collect::<String>()
            );
            let st = if sel {
                Style::default()
                    .fg(inv_fg)
                    .bg(p.accent_primary)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(p.fg_secondary).bg(scrim)
            };
            put_str(buf, popup.x + 1, popup.y + 3 + i as u16, &line, st, mw);
        }

        let footer_y = popup.y + popup.height.saturating_sub(2);
        put_str(
            buf,
            popup.x + 2,
            footer_y,
            "↑↓ select · type to filter · Enter resume · Ctrl+N new session",
            Style::default().fg(p.fg_dim).bg(scrim),
            mw.saturating_sub(2),
        );
    }

    if all_filtered.len() > max_rows {
        let sb_area = Rect {
            x: popup.x + popup.width.saturating_sub(2),
            y: popup.y + 3,
            width: 1,
            height: max_rows as u16,
        };
        render_sleek_scrollbar(
            frame,
            sb_area,
            all_filtered.len(),
            max_rows,
            scroll_start,
            &p,
        );
    }
}

fn format_short_timestamp(iso: &str) -> String {
    // e.g. "2026-12-03T05:13:35Z" -> "12-03 05:13"
    if iso.len() >= 16 {
        format!("{} {}", &iso[5..10], &iso[11..16])
    } else {
        iso.chars().take(11).collect()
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
    let popup = centered_rect(76, 56, area);
    frame.render_widget(Clear, popup);

    let filtered = app.filtered_model_families();
    let vis_len = filtered.len();
    let max_rows = popup.height.saturating_sub(7).max(1) as usize;
    let focused_vis = if vis_len == 0 {
        0
    } else {
        app.model_picker_family.min(vis_len - 1)
    };
    if vis_len > 0 {
        adjust_scroll(&mut app.model_picker_scroll, focused_vis, max_rows);
        app.model_picker_scroll = app
            .model_picker_scroll
            .min(vis_len.saturating_sub(max_rows));
    } else {
        app.model_picker_scroll = 0;
    }
    let scroll_start = app.model_picker_scroll;

    {
        let buf = frame.buffer_mut();
        draw_cinema_modal_box(
            popup,
            buf,
            " Model & Quality · 1-9 jump · ↑↓ model · ←→/Tab tier · Enter apply ",
            &p,
        );

        let scrim = p.bg_elevated;
        let inv_fg = if p.is_ansi {
            Color::Black
        } else {
            Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
        };
        let mw = popup.width.saturating_sub(3);

        put_str(
            buf,
            popup.x + 2,
            popup.y + 1,
            &format!(
                "Filter: {}_   ({}/{} models)",
                app.model_picker_query,
                vis_len,
                app.model_families.len()
            ),
            Style::default().fg(p.accent_primary).bg(scrim),
            mw.saturating_sub(2),
        );
        for x in popup.x + 1..popup.x + popup.width.saturating_sub(1) {
            if let Some(c) = buf.cell_mut((x, popup.y + 2)) {
                c.set_char('─')
                    .set_style(Style::default().fg(p.divider).bg(scrim));
            }
            if let Some(c) = buf.cell_mut((x, popup.y + popup.height.saturating_sub(3))) {
                c.set_char('─')
                    .set_style(Style::default().fg(p.divider).bg(scrim));
            }
        }

        if vis_len == 0 {
            put_str(
                buf,
                popup.x + 2,
                popup.y + 3,
                "No models match your filter. Press Esc to clear.",
                Style::default().fg(p.fg_muted).bg(scrim),
                mw.saturating_sub(2),
            );
            return;
        }

        for (row_offset, (vis_idx, (fi, _))) in filtered
            .iter()
            .enumerate()
            .skip(scroll_start)
            .take(max_rows)
            .enumerate()
        {
            let fam = &app.model_families[*fi];
            let y = popup.y + 3 + row_offset as u16;
            let is_focused = vis_idx == focused_vis;
            let is_active_fam = app
                .current_model_id
                .as_deref()
                .is_some_and(|cid| fam.variants.iter().any(|v| v.model_id == cid));
            let sel_vi = app
                .model_picker_variants
                .get(*fi)
                .copied()
                .unwrap_or(0)
                .min(fam.variants.len().saturating_sub(1));

            let cursor = if is_focused { "▶" } else { " " };
            let dot = if is_active_fam { "●" } else { " " };
            let num = if vis_idx < 9 {
                format!("{}", vis_idx + 1)
            } else {
                " ".to_string()
            };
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
                "{cursor} {num} {dot} {:<19}",
                fam.name.chars().take(19).collect::<String>()
            );
            put_str(buf, popup.x + 1, y, &name_str, name_st, 26);

            let mut x = popup.x + 27;
            let max_x = popup.x + popup.width.saturating_sub(3);
            if fam.variants.len() > 1 {
                let arrow_col = if is_focused {
                    p.accent_primary
                } else {
                    p.fg_dim
                };
                put_str(buf, x, y, "◂ ", Style::default().fg(arrow_col).bg(scrim), 2);
            }
            x += 2;

            for (vi, var) in fam.variants.iter().enumerate() {
                let pill = format!(" {} ", var.short_label());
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

        if let Some((fi, _)) = filtered.get(focused_vis).copied()
            && let Some(fam) = app.model_families.get(fi)
        {
            let sel_vi = app.model_picker_variants.get(fi).copied().unwrap_or(0);
            if let Some(variant) = fam.variants.get(sel_vi) {
                let footer_y = popup.y + popup.height.saturating_sub(2);
                let desc = fam.describe(variant);
                let footer = format!("{} — {}", variant.full_name, desc);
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
    }

    if vis_len > max_rows {
        let sb_area = Rect {
            x: popup.x + popup.width.saturating_sub(2),
            y: popup.y + 3,
            width: 1,
            height: max_rows as u16,
        };
        render_sleek_scrollbar(frame, sb_area, vis_len, max_rows, scroll_start, &p);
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
        ("Ctrl+P / /resume", "Resume past conversation (Ctrl+N new)"),
        (
            "Shift+Tab / /mode",
            "Cycle agent mode (Default/Accept/Auto/Plan)",
        ),
        ("g / Ctrl+G", "Toggle Glass Transparency vs Solid Void"),
        (
            "v / Ctrl+V",
            "Cycle Braille Pulse visualizer (mini / full / off)",
        ),
        ("Alt+M / /model", "Searchable 2D model & tier selector (←→)"),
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
