use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear;

use crate::app::models::{ModelPickerFocus, effort_description};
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
    let filtered = app.filtered_model_families();
    let vis_len = filtered.len();

    let box_w = area.width.saturating_sub(2).clamp(48, 76);
    let max_list_h = area.height.saturating_sub(10).clamp(1, 10) as usize;
    let list_rows = vis_len.clamp(1, max_list_h);
    let box_h = (list_rows as u16 + 8).min(area.height.saturating_sub(2));
    let popup = Rect {
        x: area.x + area.width.saturating_sub(box_w) / 2,
        y: area.y + area.height.saturating_sub(box_h) / 2,
        width: box_w,
        height: box_h,
    };
    frame.render_widget(Clear, popup);

    let max_rows = popup.height.saturating_sub(8).max(1) as usize;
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
            " Model & Effort · ↑↓ select · ←→/Tab configure · Enter apply ",
            &p,
        );

        let scrim = p.bg_elevated;
        let mw = popup.width.saturating_sub(3);
        let right_limit = popup.x + popup.width.saturating_sub(2);

        put_str(
            buf,
            popup.x + 2,
            popup.y + 1,
            &format!(
                "Filter: {}_   ({}/{})",
                app.model_picker_query,
                vis_len,
                app.model_families.len()
            ),
            Style::default().fg(p.accent_primary).bg(scrim),
            mw.saturating_sub(2),
        );

        let div_bottom_y = popup.y + 3 + max_rows as u16;
        for x in popup.x + 1..popup.x + popup.width.saturating_sub(1) {
            if let Some(c) = buf.cell_mut((x, popup.y + 2)) {
                c.set_char('─')
                    .set_style(Style::default().fg(p.divider).bg(scrim));
            }
            if let Some(c) = buf.cell_mut((x, div_bottom_y)) {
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

        let max_name_w = app
            .model_families
            .iter()
            .map(|f| f.name.chars().count())
            .max()
            .unwrap_or(18)
            .min(26);
        let current_col_x = popup.x + 4 + max_name_w as u16 + 3;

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

            let prefix = if is_focused { "> " } else { "  " };
            let prefix_col = if is_focused && app.model_picker_focus == ModelPickerFocus::List {
                p.accent_primary
            } else if is_focused {
                p.accent_secondary
            } else {
                p.fg_dim
            };
            let name_st = if is_focused && app.model_picker_focus == ModelPickerFocus::List {
                Style::default()
                    .fg(p.accent_primary)
                    .bg(scrim)
                    .add_modifier(Modifier::BOLD)
            } else if is_focused {
                Style::default()
                    .fg(p.accent_secondary)
                    .bg(scrim)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(p.fg_primary).bg(scrim)
            };

            put_str(
                buf,
                popup.x + 2,
                y,
                prefix,
                Style::default()
                    .fg(prefix_col)
                    .bg(scrim)
                    .add_modifier(Modifier::BOLD),
                2,
            );
            put_str(buf, popup.x + 4, y, &fam.name, name_st, max_name_w as u16);

            if is_active_fam && current_col_x + 9 <= right_limit {
                put_str(
                    buf,
                    current_col_x,
                    y,
                    "(current)",
                    Style::default().fg(p.fg_muted).bg(scrim),
                    9,
                );
            }
        }

        // Bottom panel: either Effort slider (single model) or Planner/Executor (Orchestrator)
        let panel_y = div_bottom_y + 1;
        if let Some((fi, _)) = filtered.get(focused_vis).copied()
            && let Some(fam) = app.model_families.get(fi)
        {
            if fam.is_orchestrator {
                let non_orch: Vec<_> = app
                    .model_families
                    .iter()
                    .filter(|f| !f.is_orchestrator)
                    .collect();
                let total = non_orch.len().max(1);

                let render_role_row = |buf: &mut Buffer,
                                       row_y: u16,
                                       role_label: &str,
                                       fam_name: &str,
                                       effort_name: &str,
                                       model_focused: bool,
                                       effort_focused: bool| {
                    let row_focused = model_focused || effort_focused;
                    let arrow = if row_focused { "▸" } else { " " };
                    put_str(
                        buf,
                        popup.x + 1,
                        row_y,
                        arrow,
                        Style::default().fg(p.accent_primary).bg(scrim),
                        1,
                    );
                    put_str(
                        buf,
                        popup.x + 3,
                        row_y,
                        role_label,
                        Style::default()
                            .fg(if row_focused {
                                p.fg_primary
                            } else {
                                p.fg_muted
                            })
                            .bg(scrim)
                            .add_modifier(if row_focused {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                        8,
                    );

                    let model_x = popup.x + 12;
                    let short_fam: String = fam_name.chars().take(17).collect();
                    if model_focused {
                        put_str(
                            buf,
                            model_x,
                            row_y,
                            "◂",
                            Style::default().fg(p.accent_primary).bg(scrim),
                            1,
                        );
                        put_str(
                            buf,
                            model_x + 2,
                            row_y,
                            &format!("[{short_fam}]"),
                            Style::default()
                                .fg(p.accent_primary)
                                .bg(scrim)
                                .add_modifier(Modifier::BOLD),
                            19,
                        );
                        put_str(
                            buf,
                            model_x + 2 + short_fam.chars().count() as u16 + 3,
                            row_y,
                            "▸",
                            Style::default().fg(p.accent_primary).bg(scrim),
                            1,
                        );
                    } else {
                        put_str(
                            buf,
                            model_x + 3,
                            row_y,
                            &short_fam,
                            Style::default().fg(p.fg_secondary).bg(scrim),
                            17,
                        );
                    }

                    let idx_1 = non_orch
                        .iter()
                        .position(|f| f.name == fam_name)
                        .map_or(1, |i| i + 1);
                    let count_x = popup.x + 35;
                    if count_x + 6 <= right_limit {
                        put_str(
                            buf,
                            count_x,
                            row_y,
                            &format!("{idx_1} of {total}"),
                            Style::default().fg(p.fg_muted).bg(scrim),
                            7,
                        );
                    }

                    let eff_lbl_x = popup.x + 43;
                    if eff_lbl_x + 6 <= right_limit {
                        put_str(
                            buf,
                            eff_lbl_x,
                            row_y,
                            "Effort",
                            Style::default()
                                .fg(if effort_focused {
                                    p.accent_primary
                                } else {
                                    p.fg_muted
                                })
                                .bg(scrim)
                                .add_modifier(if effort_focused {
                                    Modifier::BOLD
                                } else {
                                    Modifier::empty()
                                }),
                            6,
                        );
                    }

                    let efforts: Vec<String> = non_orch
                        .iter()
                        .find(|f| f.name == fam_name)
                        .map(|f| f.variants.iter().map(|v| v.label.clone()).collect())
                        .filter(|v: &Vec<String>| !v.is_empty())
                        .unwrap_or_else(|| {
                            vec!["Low".into(), "Medium".into(), "High".into(), "XHigh".into()]
                        });
                    let cur_eff = efforts
                        .iter()
                        .position(|l| l.eq_ignore_ascii_case(effort_name))
                        .unwrap_or(0);

                    let slider_x = popup.x + 51;
                    let step = 4u16;
                    for (i, _) in efforts.iter().enumerate() {
                        let nx = slider_x + i as u16 * step;
                        if nx >= right_limit {
                            break;
                        }
                        let (ch, col) = if i < cur_eff {
                            ("●", p.accent_primary)
                        } else if i == cur_eff {
                            ("◉", p.accent_primary)
                        } else {
                            ("○", p.fg_dim)
                        };
                        put_str(buf, nx, row_y, ch, Style::default().fg(col).bg(scrim), 1);
                        if i + 1 < efforts.len() && nx + step <= right_limit {
                            let line_col = if i < cur_eff {
                                p.accent_primary
                            } else {
                                p.fg_dim
                            };
                            put_str(
                                buf,
                                nx + 1,
                                row_y,
                                "───",
                                Style::default().fg(line_col).bg(scrim),
                                3,
                            );
                        }
                    }

                    let eff_name_x = slider_x + (efforts.len().saturating_sub(1) as u16) * step + 3;
                    if eff_name_x + 4 <= right_limit {
                        put_str(
                            buf,
                            eff_name_x,
                            row_y,
                            &effort_name.to_ascii_lowercase(),
                            Style::default()
                                .fg(if effort_focused {
                                    p.accent_primary
                                } else {
                                    p.fg_muted
                                })
                                .bg(scrim),
                            right_limit.saturating_sub(eff_name_x),
                        );
                    }
                };

                render_role_row(
                    buf,
                    panel_y,
                    "Planner",
                    &app.orch_config.planner_family,
                    &app.orch_config.planner_effort,
                    app.model_picker_focus == ModelPickerFocus::PlannerModel,
                    app.model_picker_focus == ModelPickerFocus::PlannerEffort,
                );
                render_role_row(
                    buf,
                    panel_y + 1,
                    "Executor",
                    &app.orch_config.executor_family,
                    &app.orch_config.executor_effort,
                    app.model_picker_focus == ModelPickerFocus::ExecutorModel,
                    app.model_picker_focus == ModelPickerFocus::ExecutorEffort,
                );
                put_str(
                    buf,
                    popup.x + 3,
                    panel_y + 2,
                    "Tab/→ configure Planner & Executor · ←→ adjust · Enter apply",
                    Style::default().fg(p.fg_muted).bg(scrim),
                    mw.saturating_sub(3),
                );
            } else {
                let sel_vi = app
                    .model_picker_variants
                    .get(fi)
                    .copied()
                    .unwrap_or(0)
                    .min(fam.variants.len().saturating_sub(1));

                put_str(
                    buf,
                    popup.x + 2,
                    panel_y,
                    "Effort",
                    Style::default()
                        .fg(p.fg_primary)
                        .bg(scrim)
                        .add_modifier(Modifier::BOLD),
                    6,
                );

                let n = fam.variants.len();
                if n <= 1 {
                    let lbl = fam.variants.first().map_or("Default", |v| v.label.as_str());
                    put_str(
                        buf,
                        popup.x + 13,
                        panel_y,
                        lbl,
                        Style::default().fg(p.accent_primary).bg(scrim),
                        20,
                    );
                    if let Some(v) = fam.variants.first() {
                        put_str(
                            buf,
                            popup.x + 13,
                            panel_y + 2,
                            effort_description(&v.label),
                            Style::default().fg(p.fg_muted).bg(scrim),
                            mw.saturating_sub(12),
                        );
                    }
                } else {
                    let slider_start = popup.x + 14;
                    let avail = right_limit.saturating_sub(slider_start + 4);
                    let step = (avail / (n as u16 - 1)).clamp(6, 12);

                    put_str(
                        buf,
                        popup.x + 11,
                        panel_y,
                        "◂",
                        Style::default().fg(p.accent_primary).bg(scrim),
                        1,
                    );

                    for (i, var) in fam.variants.iter().enumerate() {
                        let nx = slider_start + i as u16 * step;
                        let (ch, col) = if i < sel_vi {
                            ("●", p.accent_primary)
                        } else if i == sel_vi {
                            ("◉", p.accent_primary)
                        } else {
                            ("○", p.fg_dim)
                        };
                        put_str(buf, nx, panel_y, ch, Style::default().fg(col).bg(scrim), 1);
                        if i + 1 < n {
                            let line_col = if i < sel_vi {
                                p.accent_primary
                            } else {
                                p.fg_dim
                            };
                            let seg: String = "─".repeat((step as usize).saturating_sub(1));
                            put_str(
                                buf,
                                nx + 1,
                                panel_y,
                                &seg,
                                Style::default().fg(line_col).bg(scrim),
                                step.saturating_sub(1),
                            );
                        }

                        let lbl = var.label.to_ascii_lowercase();
                        let lw = lbl.chars().count() as u16;
                        let lx = nx.saturating_sub(lw / 2).max(popup.x + 2);
                        let lbl_st = if i == sel_vi {
                            Style::default()
                                .fg(p.accent_primary)
                                .bg(scrim)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(p.fg_muted).bg(scrim)
                        };
                        put_str(buf, lx, panel_y + 1, &lbl, lbl_st, lw);
                    }

                    let end_arrow_x = slider_start + (n as u16 - 1) * step + 3;
                    if end_arrow_x < right_limit {
                        put_str(
                            buf,
                            end_arrow_x,
                            panel_y,
                            "▸",
                            Style::default().fg(p.accent_primary).bg(scrim),
                            1,
                        );
                    }

                    if let Some(variant) = fam.variants.get(sel_vi) {
                        put_str(
                            buf,
                            popup.x + 13,
                            panel_y + 2,
                            effort_description(&variant.label),
                            Style::default().fg(p.fg_muted).bg(scrim),
                            mw.saturating_sub(12),
                        );
                    }
                }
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
