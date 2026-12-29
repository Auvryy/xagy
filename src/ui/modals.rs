use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear;

use unicode_width::UnicodeWidthStr;

use crate::app::agy_data::format_refresh_countdown;
use crate::app::commands;
use crate::app::keymap::with_current_keys;
use crate::app::models::{ModelChoice, ModelPickerFocus, effort_description};
use crate::app::session_list::time_ago;
use crate::app::state::{
    KittyImagePlacement, PreviewImage, ThemeCategory, ThemePickerPane, Turn, display_path, fit,
    wrap_line,
};
use crate::app::{ActiveModal, AppState};
use crate::config::{BackgroundPreset, BackgroundSpec, ThemePreset, parse_background_spec};
use crate::theme::ThemePalette;
use crate::theme::palette::{inspect_watcher_source, preset_accents, preset_background};
use crate::ui::clipboard::{encode_resized_png_base64, fit_kitty_cells, render_image_halfblocks};
use crate::ui::composer::render_halfblock_pixels;
use crate::ui::layout::{adjust_scroll, render_sleek_scrollbar};

pub fn render_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    match app.modal {
        ActiveModal::None => {}
        ActiveModal::SessionSwitcher => render_session_switcher(frame, area, app),
        ActiveModal::DeleteSessions => {
            render_session_switcher(frame, area, app);
            app.key_buttons.clear();
            render_delete_dialog(frame, area, app);
        }
        ActiveModal::Panel => crate::ui::panel::render_panel(frame, area, app),
        ActiveModal::PermissionPrompt => crate::ui::requests::render_permission(frame, area, app),
        ActiveModal::ModelPicker => render_model_picker(frame, area, app),
        ActiveModal::ModePicker => render_mode_picker(frame, area, app),
        ActiveModal::ThemePicker => render_theme_picker(frame, area, app),
        ActiveModal::Help => render_help_modal(frame, area, app),
        ActiveModal::ImagePreview => render_image_preview_modal(frame, area, app),
        ActiveModal::UsageModal => render_usage_modal(frame, area, app),
        ActiveModal::InfoModal => render_info_modal(frame, area, app),
        ActiveModal::Question => render_question_modal(frame, area, app),
        ActiveModal::Confirm => render_confirm_modal(frame, area, app),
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

pub fn draw_cinema_modal_box(area: Rect, buf: &mut Buffer, title: &str, p: &ThemePalette) {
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
    if area.width >= 2 && area.height >= 2 {
        if let Some(c) = buf.cell_mut((area.x, area.y)) {
            c.set_char('╭')
                .set_style(Style::default().fg(p.accent_primary).bg(scrim));
        }
        if let Some(c) = buf.cell_mut((area.x + area.width - 1, area.y)) {
            c.set_char('╮')
                .set_style(Style::default().fg(p.accent_primary).bg(scrim));
        }
        if let Some(c) = buf.cell_mut((area.x, area.y + area.height - 1)) {
            c.set_char('╰')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
        if let Some(c) = buf.cell_mut((area.x + area.width - 1, area.y + area.height - 1)) {
            c.set_char('╯')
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

pub fn text_width(s: &str) -> u16 {
    u16::try_from(s.width()).unwrap_or(u16::MAX)
}

/// Write text in at most `max_w` columns. Tabs and control characters become spaces.
pub fn put_str(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max_w: u16) {
    let area = *buf.area();
    if y < area.y || y >= area.bottom() || x >= area.right() || max_w == 0 {
        return;
    }
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    buf.set_stringn(x, y, s, max_w as usize, style);
}

fn render_session_switcher(frame: &mut Frame, area: Rect, app: &mut AppState) {
    struct Row {
        favorite: bool,
        marked: bool,
        current: bool,
        title: String,
        dir: String,
        ago: String,
    }
    let p = app.palette.clone();
    let popup = centered_rect(72, 60, area);
    frame.render_widget(Clear, popup);
    app.session_modal_rect = Some(popup);

    let rows: Vec<Row> = app
        .filtered_sessions()
        .into_iter()
        .map(|s| Row {
            favorite: app.favorites.contains(&s.session_id),
            marked: app.session_marks.contains(&s.session_id),
            current: app.session_id.as_ref() == Some(&s.session_id),
            title: s.display_title().to_string(),
            dir: s
                .cwd
                .rsplit(['/', '\\'])
                .next()
                .filter(|d| !d.is_empty())
                .unwrap_or("~")
                .chars()
                .take(14)
                .collect(),
            ago: s.updated_at.as_deref().map(time_ago).unwrap_or_default(),
        })
        .collect();

    let max_rows = popup.height.saturating_sub(5).max(1) as usize;
    app.session_selected = app.session_selected.min(rows.len().saturating_sub(1));
    adjust_scroll(&mut app.session_scroll, app.session_selected, max_rows);
    app.session_scroll = app.session_scroll.min(rows.len().saturating_sub(max_rows));
    let scroll_start = app.session_scroll;

    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, " Resume Session ", &p);

    let base = Style::default().bg(p.bg_elevated);
    let mw = popup.width.saturating_sub(3);
    let cursor = if app.session_view { "" } else { "▏" };
    put_str(
        buf,
        popup.x + 2,
        popup.y + 1,
        &format!(
            "Filter: {}{cursor}   ({} conversations{})",
            app.session_query,
            rows.len(),
            match app.session_marks.len() {
                0 => String::new(),
                n => format!(" · {n} selected"),
            }
        ),
        base.fg(if app.session_view {
            p.fg_muted
        } else {
            p.accent_primary
        }),
        mw.saturating_sub(2),
    );
    for x in popup.x + 1..popup.x + popup.width.saturating_sub(1) {
        if let Some(c) = buf.cell_mut((x, popup.y + 2)) {
            c.set_char('─').set_style(base.fg(p.divider));
        }
    }

    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    let delete = match app.session_marks.len() {
        0 => "delete".to_string(),
        n => format!("delete {n}"),
    };
    let delete = match app.session_view {
        true => (format!("d {delete}"), key(KeyCode::Char('d'))),
        false => (format!("Ctrl+D {delete}"), ctrl('d')),
    };
    let esc = match (app.session_marks.is_empty(), app.config.ui.vim_mode) {
        (false, _) => "Esc unselect",
        (true, true) if !app.session_view => "Esc list keys",
        _ => "Esc close",
    };
    let esc = (esc.to_string(), key(KeyCode::Esc));
    let mut buttons = if app.session_marks.is_empty() {
        vec![
            ("Enter open".to_string(), key(KeyCode::Enter)),
            ("Ctrl+Space ★".to_string(), ctrl(' ')),
        ]
    } else {
        Vec::new()
    };
    buttons.push(delete);
    buttons.push(("Tab select".to_string(), key(KeyCode::Tab)));
    if app.session_marks.is_empty() {
        let rename = match app.session_view {
            true => ("r rename".to_string(), key(KeyCode::Char('r'))),
            false => ("Ctrl+R rename".to_string(), ctrl('r')),
        };
        buttons.extend([rename, esc, ("Ctrl+N new".to_string(), ctrl('n'))]);
    } else {
        buttons.extend([("Ctrl+A all".to_string(), ctrl('a')), esc]);
    }
    let row = Rect {
        x: popup.x + 2,
        y: popup.y + popup.height.saturating_sub(2),
        width: mw.saturating_sub(2),
        height: 1,
    };
    draw_key_buttons(buf, row, buttons, &p, &mut app.key_buttons);

    if rows.is_empty() {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 3,
            "Nothing found · Ctrl+N starts a new conversation",
            base.fg(p.fg_muted),
            mw.saturating_sub(2),
        );
        return;
    }

    let list = Rect {
        x: popup.x + 1,
        y: popup.y + 3,
        width: mw,
        height: max_rows as u16,
    };
    app.session_rows_rect = Some(list);
    // "12 minutes ago" is the longest usual time
    let ago_w = 14u16;
    let dir_w = if mw >= 64 { 16u16 } else { 0 };
    let title_w = mw.saturating_sub(6 + dir_w + ago_w + 3);
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    for (i, row) in rows.iter().skip(scroll_start).take(max_rows).enumerate() {
        let y = list.y + i as u16;
        let sel = app.session_selected == scroll_start + i;
        let style = |fg: Color| {
            if sel {
                Style::default()
                    .fg(inv_fg)
                    .bg(p.accent_primary)
                    .add_modifier(Modifier::BOLD)
            } else {
                base.fg(fg)
            }
        };
        put_str(
            buf,
            list.x,
            y,
            &" ".repeat(mw as usize),
            style(p.fg_primary),
            mw,
        );
        if row.marked {
            put_str(buf, list.x, y, "✓", style(p.error), 1);
        }
        let star = match (row.favorite, sel) {
            (true, _) => "★",
            (false, true) => "☆",
            _ => " ",
        };
        put_str(buf, list.x + 2, y, star, style(p.warning), 1);
        if row.current {
            put_str(buf, list.x + 4, y, "●", style(p.success), 1);
        }
        let title_fg = if row.favorite {
            p.fg_primary
        } else {
            p.fg_secondary
        };
        let title = fit(&row.title, title_w as usize);
        put_str(buf, list.x + 6, y, &title, style(title_fg), title_w);
        let right = list.x + 6 + title_w + 1;
        if dir_w > 0 {
            put_str(buf, right, y, &row.dir, style(p.fg_dim), dir_w - 1);
        }
        let ago = format!("{:>w$}", row.ago, w = ago_w as usize);
        put_str(buf, right + dir_w, y, &ago, style(p.fg_dim), ago_w);
    }

    if rows.len() > max_rows {
        let sb_area = Rect {
            x: popup.x + popup.width.saturating_sub(2),
            y: popup.y + 3,
            width: 1,
            height: max_rows as u16,
        };
        render_sleek_scrollbar(frame, sb_area, rows.len(), max_rows, scroll_start, &p);
    }
}

/// Hints in a row that also work as buttons. Leaves out what does not fit.
pub fn draw_key_buttons(
    buf: &mut Buffer,
    row: Rect,
    buttons: Vec<(String, KeyEvent)>,
    p: &ThemePalette,
    rects: &mut Vec<(Rect, KeyEvent)>,
) {
    let style = Style::default().fg(p.fg_muted).bg(p.bg_elevated);
    let mut x = row.x;
    for (i, (label, key)) in buttons.into_iter().enumerate() {
        let gap = if i == 0 { 0 } else { 3 };
        let w = text_width(&label);
        if x + gap + w > row.x + row.width {
            break;
        }
        if gap > 0 {
            put_str(buf, x, row.y, " · ", style, gap);
        }
        x += gap;
        put_str(buf, x, row.y, &label, style, w);
        let rect = Rect { x, width: w, ..row };
        rects.push((rect, key));
        x += w;
    }
}

fn render_delete_dialog(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let Some(r) = app.delete_request.clone() else {
        return;
    };
    let p = app.palette.clone();
    let base = Style::default().bg(p.bg_elevated);
    let inner = 70u16.min(area.width.saturating_sub(2)).saturating_sub(4);

    // Title, what is deleted, and what that means
    let shown = r.rows.len().min(if r.rows.len() > 6 { 5 } else { 6 });
    let mut notes: Vec<(String, Style)> = Vec::new();
    let mut note = |text: &str, color: Color| {
        for part in wrap_line(text, inner as usize) {
            notes.push((part, base.fg(color)));
        }
    };
    let freed = match &r.size {
        Some(size) => format!(" Frees {size}."),
        None => String::new(),
    };
    note(
        &format!("This cannot be undone.{freed} Your project files stay."),
        p.fg_primary,
    );
    if r.has_current {
        note(
            "This includes the open conversation. A new one starts.",
            p.warning,
        );
    }
    if r.used_recently {
        note(
            if r.rows.len() == 1 {
                "Used minutes ago. Close it in other windows first."
            } else {
                "Some were used minutes ago. Close them in other windows first."
            },
            p.warning,
        );
    }
    let more = r.rows.len() - shown;
    let height = shown + usize::from(more > 0) + 1 + notes.len() + 2;
    let popup = dialog_rect(area, 70, height);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    let title = match r.rows.len() {
        1 => " Delete this conversation? ".to_string(),
        n => format!(" Delete {n} conversations? "),
    };
    draw_cinema_modal_box(popup, buf, &title, &p);

    let x = popup.x + 2;
    let mut y = popup.y + 2;
    let last = popup.y + popup.height.saturating_sub(2);
    for (title, time) in r.rows.iter().take(shown) {
        if y < last {
            let time_w = (time.chars().count() as u16).min(inner);
            let bold = base.fg(p.fg_primary).add_modifier(Modifier::BOLD);
            put_str(buf, x, y, title, bold, inner.saturating_sub(time_w + 2));
            put_str(
                buf,
                x + inner - time_w,
                y,
                time,
                base.fg(p.fg_muted),
                time_w,
            );
        }
        y += 1;
    }
    if more > 0 {
        if y < last {
            let text = format!("and {more} more");
            put_str(buf, x, y, &text, base.fg(p.fg_muted), inner);
        }
        y += 1;
    }
    y += 1;
    for (text, style) in notes {
        if y < last {
            put_str(buf, x, y, &text, style, inner);
        }
        y += 1;
    }

    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    let mut bx = x;
    for (label, code, active, color) in [
        (
            " Cancel (Esc) ",
            KeyCode::Esc,
            !r.on_delete,
            p.accent_primary,
        ),
        (" Delete (y) ", KeyCode::Char('y'), r.on_delete, p.error),
    ] {
        let style = if active {
            Style::default()
                .fg(inv_fg)
                .bg(color)
                .add_modifier(Modifier::BOLD)
        } else {
            base.fg(color)
        };
        let w = label.chars().count() as u16;
        put_str(buf, bx, last, label, style, w);
        let rect = Rect {
            x: bx,
            y: last,
            width: w,
            height: 1,
        };
        app.key_buttons
            .push((rect, KeyEvent::new(code, KeyModifiers::NONE)));
        bx += w + 2;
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
                                       choice: &ModelChoice,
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
                    let (fam_name, effort_name) = (&choice.family, &choice.effort);
                    let is_set = !fam_name.is_empty();
                    let shown = if is_set { fam_name } else { "agy decides" };
                    let short_fam = fit(shown, 17);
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

                    if !is_set {
                        return;
                    }
                    let idx_1 = non_orch
                        .iter()
                        .position(|f| f.name == *fam_name)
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

                    let efforts = choice.efforts(&app.model_families);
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
                    &app.orch_config.planner,
                    app.model_picker_focus == ModelPickerFocus::PlannerModel,
                    app.model_picker_focus == ModelPickerFocus::PlannerEffort,
                );
                render_role_row(
                    buf,
                    panel_y + 1,
                    "Executor",
                    &app.orch_config.executor,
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
                    let lbl = fam.variants.first().map_or("", |v| v.label.as_str());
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

const HELP: &[(&str, &[(&str, &str)])] = &[
    (
        "Prompt",
        &[
            ("Enter", "Send. While agy works, the message waits its turn"),
            ("Shift+Enter", "New line (also Alt+Enter, Ctrl+J)"),
            ("/", "Commands"),
            ("@", "Name a file"),
            (
                "!command",
                "Run a command here and share its output with agy",
            ),
            ("↑ ↓", "Earlier prompts"),
            ("Ctrl+V", "Attach an image from the clipboard"),
            ("Alt+P / Alt+X", "Enlarge / remove the image"),
            ("Ctrl+Shift+V", "Paste text"),
            ("Alt+V", "Talk instead of typing"),
            ("Alt+E", "Write the prompt in your editor"),
            ("Ctrl+Z", "Undo (Ctrl+Shift+Z: redo)"),
            ("Ctrl+W", "Delete the word before the cursor"),
            ("Ctrl+U / Ctrl+K", "Delete to the start / end of the line"),
            ("Ctrl+A / Ctrl+E", "Start / end of the line"),
        ],
    ),
    (
        "agy",
        &[
            ("Esc", "Interrupt agy (twice in vim mode)"),
            ("Ctrl+C", "Interrupt agy. When idle: twice to quit"),
            ("Shift+Tab", "Next agent mode"),
            ("Alt+M", "Model"),
            ("Ctrl+P", "Past conversations"),
            ("Alt+U", "Token usage and quota"),
            ("Alt+S", "Settings"),
            ("Alt+T", "Theme"),
        ],
    ),
    (
        "Reading",
        &[
            ("PgUp / PgDn", "Scroll"),
            ("Esc", "Back to the bottom if scrolled up, then to the chat"),
            ("i", "From the chat back to the prompt"),
            ("Alt+[ / Alt+]", "Previous / next prompt"),
            ("Ctrl+Y", "Copy the latest code block"),
            ("Mouse", "Drag to copy text"),
            ("Tab", "Show or hide the side panels"),
            ("Alt+1 / Alt+2", "Show or hide Thinking / Live Activity"),
            ("Ctrl+T", "Expand the latest thinking"),
            ("d", "Changed files, from the chat"),
            ("Ctrl+G", "Transparent or solid background"),
        ],
    ),
];

const VIM_HELP: &[(&str, &str)] = &[
    ("Esc", "INSERT → NORMAL → chat"),
    ("i a I A o O", "Insert"),
    ("h j k l w b e 0 ^ $", "Move (also gg G f t ; , % { })"),
    ("d c y + motion", "Delete / change / yank (dd ciw da\" y$)"),
    ("x s r ~ J D C S", "Quick edits"),
    ("p P / u Ctrl+R / .", "Put / undo, redo / repeat"),
    ("v V", "Select characters / lines"),
    ("/ or : (empty)", "Commands"),
    ("j k at the edge", "Next / previous prompt"),
    ("Ctrl+D / Ctrl+U", "Scroll half a page"),
    ("gg G in the chat", "Top / bottom"),
    ("Ctrl+N / Ctrl+P", "Move in the / and @ menus"),
];

fn render_help_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette.clone();
    let popup = centered_rect(68, 66, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, " Keys and commands · Esc close ", p);

    let base = Style::default().bg(p.bg_elevated);
    let mw = popup.width.saturating_sub(5);
    let key_w = 21u16.min(mw / 2);
    let commands: Vec<(String, &str)> = commands::COMMANDS
        .iter()
        .map(|c| (format!("/{}", c.name), c.help))
        .collect();
    let own = |rows: &[(&str, &'static str)]| -> Vec<(String, &'static str)> {
        rows.iter().map(|(k, d)| (k.to_string(), *d)).collect()
    };
    let mut parts: Vec<(&str, Vec<(String, &str)>)> =
        HELP.iter().map(|(t, rows)| (*t, own(rows))).collect();
    if app.config.ui.vim_mode {
        parts.push(("Vim", own(VIM_HELP)));
    }
    parts.push(("Commands", commands));

    let mut lines: Vec<(String, String, Style)> = Vec::new();
    for (title, rows) in parts {
        if !lines.is_empty() {
            lines.push((String::new(), String::new(), base));
        }
        let style = base.fg(p.accent_primary).add_modifier(Modifier::BOLD);
        lines.push((title.to_string(), String::new(), style));
        for (key, text) in rows {
            let mut key = with_current_keys(&app.config.keys, &key);
            let text = with_current_keys(&app.config.keys, text);
            for part in wrap_line(&text, mw.saturating_sub(key_w) as usize) {
                lines.push((std::mem::take(&mut key), part, base.fg(p.fg_primary)));
            }
        }
    }

    let view = popup.height.saturating_sub(3) as usize;
    app.help_scroll = app.help_scroll.min(lines.len().saturating_sub(view));
    let shown = lines.iter().skip(app.help_scroll).take(view);
    for (i, (key, text, style)) in shown.enumerate() {
        let (x, y) = (popup.x + 2, popup.y + 2 + i as u16);
        let w = if text.is_empty() { mw } else { key_w - 1 };
        put_str(buf, x, y, &fit(key, w as usize), *style, w);
        put_str(buf, x + key_w, y, text, *style, mw - key_w);
    }
    let sb_area = Rect {
        x: popup.x + popup.width.saturating_sub(2),
        y: popup.y + 2,
        width: 1,
        height: view as u16,
    };
    render_sleek_scrollbar(frame, sb_area, lines.len(), view, app.help_scroll, p);
}

fn nav_pills_width<F>(start: usize, end: usize, total: usize, pill_lbl: &F) -> usize
where
    F: Fn(usize) -> String,
{
    let count = end.saturating_sub(start);
    if count == 0 {
        return 0;
    }
    let labels_w: usize = (start..end)
        .map(|i| text_width(&pill_lbl(i)) as usize)
        .sum();
    let spaces = count.saturating_sub(1);
    let left_ell = if start > 0 { 2 } else { 0 };
    let right_ell = if end < total { 2 } else { 0 };
    labels_w + spaces + left_ell + right_ell
}

fn render_image_preview_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = app.palette.clone();
    let popup = centered_rect(80, 80, area);
    frame.render_widget(Clear, popup);
    app.kitty_placements.clear();
    app.preview_modal_rect = Some(popup);
    app.preview_remove_rect = None;
    app.preview_close_rect = None;
    app.preview_prev_rects.clear();
    app.preview_next_rects.clear();
    app.preview_index_rects.clear();

    let chat_target = app.preview_chat_image;
    let (img_opt, cur_idx, total, title) = if let Some((turn_idx, img_idx)) = chat_target {
        let turn_imgs = app.turns.get(turn_idx).and_then(|t| match t {
            Turn::User { images, .. } => Some(images),
            _ => None,
        });
        let total = turn_imgs.map_or(0, Vec::len);
        let cur_idx = if total > 0 { img_idx.min(total - 1) } else { 0 };
        let found = turn_imgs.and_then(|imgs| imgs.get(cur_idx)).cloned();
        let title = match (&found, total) {
            (Some(_), n) if n > 1 => format!(
                " Image Preview ({}/{}) · Sent in chat · ←→ switch · Esc/Enter close ",
                cur_idx + 1,
                n
            ),
            (Some(img), _) => format!(
                " Image Preview · Img #{} (sent in chat) · Esc/Enter close ",
                img.id
            ),
            (None, _) => " Image Preview · Esc close ".to_string(),
        };
        (found, cur_idx, total, title)
    } else {
        let total = app.composer.images.len();
        if total > 0 {
            let idx = app.image_preview_idx.min(total - 1);
            let found = app.composer.images.get(idx).cloned();
            let title = format!(
                " Image Preview ({}/{}) · ←→ switch · x/Del remove · Esc/Enter close ",
                idx + 1,
                total
            );
            (found, idx, total, title)
        } else {
            (None, 0, 0, " Image Preview · Esc close ".to_string())
        }
    };

    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, &title, &p);

    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);
    let Some(img) = img_opt else {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 2,
            "No attached images.",
            Style::default().fg(p.fg_muted).bg(scrim),
            mw,
        );
        return;
    };

    let show_side_arrows = total > 1 && popup.width >= 20 && popup.height >= 9;
    let show_nav_strip = total > 1 && popup.height >= 10;
    let footer_y = popup.y + popup.height.saturating_sub(2);
    let nav_strip_y = footer_y.saturating_sub(1);
    let img_x = if show_side_arrows {
        popup.x + 4
    } else {
        popup.x + 2
    };
    let img_w = if show_side_arrows {
        popup.width.saturating_sub(8)
    } else {
        popup.width.saturating_sub(4)
    };
    let img_y = if popup.height <= 8 {
        popup.y + 1
    } else {
        popup.y + 2
    };
    let img_bottom = if show_nav_strip {
        nav_strip_y
    } else {
        footer_y
    };
    let img_h = img_bottom.saturating_sub(img_y);
    let inner_rect = Rect {
        x: img_x,
        y: img_y,
        width: img_w,
        height: img_h,
    };

    if inner_rect.width >= 2 && inner_rect.height >= 1 {
        let cache_id = img.id + chat_target.map_or(0, |(ti, _)| (ti + 1) * 1_000_000);
        // Scaling a large image takes long, so only once
        if !matches!(&app.preview_cache, Some((id, rect, _)) if (*id, *rect) == (cache_id, inner_rect))
        {
            let drawn = if app.kitty_graphics {
                PreviewImage::Png(
                    encode_resized_png_base64(&img.raw_bytes, 1280, 800)
                        .unwrap_or_else(|| img.data_base64.clone()),
                )
            } else {
                let pixels = render_image_halfblocks(&img.raw_bytes, img_w, img_h);
                PreviewImage::Pixels(pixels.unwrap_or_default())
            };
            app.preview_cache = Some((cache_id, inner_rect, drawn));
        }
        let drawn = app.preview_cache.as_ref().map(|(_, _, drawn)| drawn);
        if let Some(PreviewImage::Png(png)) = drawn {
            let fit = fit_kitty_cells(img.width, img.height, inner_rect);
            let png_b64 = png.clone();
            let kitty_id = if chat_target.is_some() {
                30_000 + img.id as u32
            } else {
                10_000 + img.id as u32
            };
            app.kitty_placements.push(KittyImagePlacement {
                id: kitty_id,
                rect: fit,
                png_base64: png_b64,
                badge: 0,
            });
        } else if let Some(PreviewImage::Pixels(pixels)) = drawn {
            let pw = pixels.first().map_or(0, |r| r.len()) as u16;
            let ph = (pixels.len() / 2) as u16;
            let img_area = Rect {
                x: img_x + img_w.saturating_sub(pw) / 2,
                y: img_y + img_h.saturating_sub(ph) / 2,
                width: pw,
                height: ph,
            };
            render_halfblock_pixels(buf, img_area, pixels);
        }
    }

    if show_side_arrows && img_h >= 3 {
        let arrow_y = img_y + img_h / 2;
        let arrow_style = Style::default()
            .fg(p.accent_primary)
            .bg(scrim)
            .add_modifier(Modifier::BOLD);
        let left_x = popup.x + 1;
        let right_x = popup.right().saturating_sub(4);
        put_str(buf, left_x, arrow_y, " ‹ ", arrow_style, 3);
        put_str(buf, right_x, arrow_y, " › ", arrow_style, 3);
        app.preview_prev_rects
            .push(Rect::new(left_x, arrow_y.saturating_sub(1), 3, 3));
        app.preview_next_rects
            .push(Rect::new(right_x, arrow_y.saturating_sub(1), 3, 3));
    }

    if show_nav_strip {
        let prev_lbl = "[← Prev]";
        let next_lbl = "[Next →]";
        let prev_w = text_width(prev_lbl);
        let next_w = text_width(next_lbl);
        let nav_style = Style::default()
            .fg(p.accent_primary)
            .bg(scrim)
            .add_modifier(Modifier::BOLD);
        let dim_style = Style::default().fg(p.fg_muted).bg(scrim);
        let inv_fg = if p.is_ansi {
            Color::Black
        } else {
            Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
        };
        let active_pill_style = Style::default()
            .fg(inv_fg)
            .bg(p.accent_primary)
            .add_modifier(Modifier::BOLD);
        let pill_style = Style::default().fg(p.fg_secondary).bg(scrim);

        if mw >= prev_w + next_w + 4 {
            let pill_lbl = |idx: usize| {
                if idx == cur_idx {
                    format!("[{}]", idx + 1)
                } else {
                    format!("{}", idx + 1)
                }
            };
            let room = mw.saturating_sub(prev_w + next_w + 4) as usize;
            let mut win_start = cur_idx;
            let mut win_end = cur_idx + 1;
            let show_pills = nav_pills_width(win_start, win_end, total, &pill_lbl) <= room;
            if show_pills {
                loop {
                    let mut expanded = false;
                    if win_start > 0 {
                        let cand = win_start - 1;
                        if nav_pills_width(cand, win_end, total, &pill_lbl) <= room {
                            win_start = cand;
                            expanded = true;
                        }
                    }
                    if win_end < total {
                        let cand = win_end + 1;
                        if nav_pills_width(win_start, cand, total, &pill_lbl) <= room {
                            win_end = cand;
                            expanded = true;
                        }
                    }
                    if !expanded {
                        break;
                    }
                }
            }
            let pills_w = if show_pills {
                nav_pills_width(win_start, win_end, total, &pill_lbl) as u16
            } else {
                0
            };
            let total_bar_w = if show_pills {
                prev_w + 2 + pills_w + 2 + next_w
            } else {
                prev_w + 2 + next_w
            };
            let mut cx = popup.x + 2 + mw.saturating_sub(total_bar_w) / 2;
            put_str(buf, cx, nav_strip_y, prev_lbl, nav_style, prev_w);
            app.preview_prev_rects
                .push(Rect::new(cx, nav_strip_y, prev_w, 1));
            cx += prev_w + 2;

            if show_pills {
                if win_start > 0 {
                    put_str(buf, cx, nav_strip_y, "… ", dim_style, 2);
                    cx += 2;
                }
                for idx in win_start..win_end {
                    if idx > win_start {
                        cx += 1;
                    }
                    let lbl = pill_lbl(idx);
                    let w = text_width(&lbl);
                    let st = if idx == cur_idx {
                        active_pill_style
                    } else {
                        pill_style
                    };
                    put_str(buf, cx, nav_strip_y, &lbl, st, w);
                    app.preview_index_rects
                        .push((idx, Rect::new(cx, nav_strip_y, w, 1)));
                    cx += w;
                }
                if win_end < total {
                    put_str(buf, cx, nav_strip_y, " …", dim_style, 2);
                    cx += 2;
                }
                cx += 2;
            }

            put_str(buf, cx, nav_strip_y, next_lbl, nav_style, next_w);
            app.preview_next_rects
                .push(Rect::new(cx, nav_strip_y, next_w, 1));
        } else if mw >= 7 {
            let cx = popup.x + 2 + mw.saturating_sub(7) / 2;
            put_str(buf, cx, nav_strip_y, "[‹]", nav_style, 3);
            app.preview_prev_rects
                .push(Rect::new(cx, nav_strip_y, 3, 1));
            put_str(buf, cx + 4, nav_strip_y, "[›]", nav_style, 3);
            app.preview_next_rects
                .push(Rect::new(cx + 4, nav_strip_y, 3, 1));
        }
    }

    let kb = (img.byte_len as f64 / 1024.0).max(0.1);
    let footer = format!(
        "Img #{} · {} · {}×{} · {kb:.1} KB",
        img.id, img.mime_type, img.width, img.height
    );
    put_str(
        buf,
        popup.x + 2,
        footer_y,
        &footer,
        Style::default().fg(p.fg_secondary).bg(scrim),
        mw.saturating_sub(24),
    );

    let close_lbl = "[Esc Close]";
    let close_w = close_lbl.chars().count() as u16;
    let right_x = popup.x + popup.width.saturating_sub(2);
    if right_x > popup.x + close_w + 4 {
        let close_x = right_x - close_w;
        put_str(
            buf,
            close_x,
            footer_y,
            close_lbl,
            Style::default()
                .fg(p.accent_primary)
                .bg(scrim)
                .add_modifier(Modifier::BOLD),
            close_w,
        );
        app.preview_close_rect = Some(Rect {
            x: close_x,
            y: footer_y,
            width: close_w,
            height: 1,
        });
        if chat_target.is_none() {
            let remove_lbl = "[× Remove]";
            let remove_w = remove_lbl.chars().count() as u16;
            if close_x > popup.x + remove_w + 4 {
                let remove_x = close_x - 2 - remove_w;
                put_str(
                    buf,
                    remove_x,
                    footer_y,
                    remove_lbl,
                    Style::default()
                        .fg(p.error)
                        .bg(scrim)
                        .add_modifier(Modifier::BOLD),
                    remove_w,
                );
                app.preview_remove_rect = Some(Rect {
                    x: remove_x,
                    y: footer_y,
                    width: remove_w,
                    height: 1,
                });
            }
        }
    }
}

fn put_spans(buf: &mut Buffer, x: u16, y: u16, spans: &[(String, Style)], max_w: u16) {
    let mut cx = x;
    let limit = x.saturating_add(max_w);
    for (text, style) in spans {
        let rem = limit.saturating_sub(cx);
        if rem == 0 {
            break;
        }
        put_str(buf, cx, y, text, *style, rem);
        cx = cx.saturating_add(text_width(text).min(rem));
    }
}

fn render_usage_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    const SPIN: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];
    let p = app.palette.clone();
    let scrim = p.bg_elevated;
    let accent_bar = p.bright_accent();
    let warn_bar = p.bright_warning();
    let err_bar = p.bright_error();
    let empty_bar = p.bar_empty();

    let show_token_detail = app.total_cached_read_tokens > 0
        || app.total_cached_write_tokens > 0
        || app.total_thought_tokens > 0;
    let extra_tok_rows = usize::from(show_token_detail);
    let box_w = area.width.saturating_sub(2).clamp(56, 84).min(area.width);
    let max_box_h = area.height.saturating_sub(2).min(area.height);
    if box_w < 12 || max_box_h < 6 {
        return;
    }

    let mw = box_w.saturating_sub(4);
    let build_quota_lines = |row_w: u16| -> Vec<Vec<(String, Style)>> {
        let mut quota_lines: Vec<Vec<(String, Style)>> = Vec::new();
        let Some(data) = &app.usage_data else {
            return quota_lines;
        };
        // Reserve 12 fixed cols (`  [` + `] 100.00%`) so the bar fills all remaining width.
        let bar_w = (row_w as usize).saturating_sub(12).max(10);
        for (gi, group) in data.groups.iter().enumerate() {
            if gi > 0 {
                quota_lines.push(Vec::new());
            }
            let mut grp_spans = vec![(
                group.name.clone(),
                Style::default()
                    .fg(p.accent_secondary)
                    .bg(scrim)
                    .add_modifier(Modifier::BOLD),
            )];
            let desc = group
                .description
                .strip_prefix("Models within this group:")
                .unwrap_or(&group.description)
                .trim();
            if !desc.is_empty() && !group.buckets.is_empty() {
                let left = (row_w as usize).saturating_sub(group.name.chars().count() + 2);
                if left >= 10 {
                    grp_spans.push((
                        format!("  {}", fit(desc, left)),
                        Style::default().fg(p.fg_dim).bg(scrim),
                    ));
                }
            }
            quota_lines.push(grp_spans);

            if group.buckets.is_empty() {
                if !desc.is_empty() {
                    for line in wrap_line(desc, (row_w as usize).saturating_sub(2)) {
                        quota_lines.push(vec![(
                            format!("  {line}"),
                            Style::default().fg(p.fg_secondary).bg(scrim),
                        )]);
                    }
                } else {
                    quota_lines.push(vec![(
                        "  Quota info unavailable".to_string(),
                        Style::default().fg(p.fg_dim).bg(scrim),
                    )]);
                }
                continue;
            }

            for b in &group.buckets {
                quota_lines.push(vec![(
                    format!("  {}", b.name),
                    Style::default().fg(p.fg_primary).bg(scrim),
                )]);
                let refresh = format_refresh_countdown(&b.reset_time, &b.description);
                match (b.remaining_fraction, b.remaining_amount) {
                    (Some(frac), _) => {
                        let pct = (frac * 100.0).clamp(0.0, 100.0);
                        let (bar_fg, sub_fg) = if pct <= 20.0 {
                            (err_bar, p.error)
                        } else if pct <= 50.0 {
                            (warn_bar, p.warning)
                        } else {
                            (accent_bar, p.accent_primary)
                        };
                        let filled = ((frac * bar_w as f64).round() as usize).min(bar_w);
                        let empty = bar_w.saturating_sub(filled);
                        quota_lines.push(vec![
                            (
                                "  [".to_string(),
                                Style::default().fg(p.fg_secondary).bg(scrim),
                            ),
                            ("█".repeat(filled), Style::default().fg(bar_fg).bg(scrim)),
                            ("░".repeat(empty), Style::default().fg(empty_bar).bg(scrim)),
                            (
                                format!("] {pct:.2}%"),
                                Style::default().fg(p.fg_muted).bg(scrim),
                            ),
                        ]);
                        let sub_line = if !refresh.is_empty() {
                            (
                                format!("  {refresh}"),
                                Style::default().fg(sub_fg).bg(scrim),
                            )
                        } else if pct >= 99.995 {
                            (
                                "  Full quota available".to_string(),
                                Style::default().fg(p.fg_muted).bg(scrim),
                            )
                        } else {
                            (
                                "  Active rolling window".to_string(),
                                Style::default().fg(p.fg_dim).bg(scrim),
                            )
                        };
                        quota_lines.push(vec![sub_line]);
                    }
                    (None, Some(amount)) => {
                        quota_lines.push(vec![(
                            format!("  {amount} remaining"),
                            Style::default().fg(p.fg_secondary).bg(scrim),
                        )]);
                        if !refresh.is_empty() {
                            quota_lines.push(vec![(
                                format!("  {refresh}"),
                                Style::default().fg(p.accent_primary).bg(scrim),
                            )]);
                        }
                    }
                    (None, None) => {
                        quota_lines.push(vec![(
                            "  Quota info unavailable".to_string(),
                            Style::default().fg(p.fg_dim).bg(scrim),
                        )]);
                    }
                }
            }
        }
        quota_lines
    };

    let mut quota_lines = build_quota_lines(mw);
    let content_rows = quota_lines.len().max(1);
    let desired_h = (content_rows + 10 + extra_tok_rows).min(u16::MAX as usize) as u16;
    let box_h = desired_h.min(max_box_h);
    if box_h < 6 {
        return;
    }
    let popup = Rect {
        x: area.x + area.width.saturating_sub(box_w) / 2,
        y: area.y + area.height.saturating_sub(box_h) / 2,
        width: box_w,
        height: box_h,
    };
    frame.render_widget(Clear, popup);

    let header_h: u16 = 6 + extra_tok_rows as u16; // Session header + divider + Account hdr + spacer
    let quota_y = popup.y + 2 + header_h;
    let bottom_pad = u16::from(box_h >= 11);
    let max_y = popup.y + popup.height.saturating_sub(1 + bottom_pad);
    let quota_view_h = max_y.saturating_sub(quota_y) as usize;
    let scrolling = quota_view_h > 0 && content_rows > quota_view_h;
    let row_w = if scrolling { mw.saturating_sub(2) } else { mw };
    if scrolling {
        quota_lines = build_quota_lines(row_w);
    }

    let total_quota_lines = quota_lines.len();
    app.usage_max_scroll = total_quota_lines.saturating_sub(quota_view_h);
    app.usage_scroll = app.usage_scroll.min(app.usage_max_scroll);

    let title = if scrolling {
        " Usage & Account Quota · ↑↓ scroll · r refresh · Esc close "
    } else {
        " Usage & Account Quota · r refresh · Esc close "
    };

    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, title, &p);

    let mut y = popup.y + 2;
    let total_tok = if app.total_tokens > 0 {
        app.total_tokens
    } else {
        app.total_input_tokens
            .saturating_add(app.total_cached_read_tokens)
            .saturating_add(app.total_cached_write_tokens)
            .saturating_add(app.total_thought_tokens)
            .saturating_add(app.total_output_tokens)
    };
    if y < max_y {
        put_str(
            buf,
            popup.x + 2,
            y,
            "Session Token Usage",
            Style::default()
                .fg(p.accent_primary)
                .bg(scrim)
                .add_modifier(Modifier::BOLD),
            mw,
        );
    }
    y += 1;
    if y < max_y {
        put_str(
            buf,
            popup.x + 2,
            y,
            &format!(
                "Input: {:<10} Output: {:<10} Total: {}",
                app.total_input_tokens, app.total_output_tokens, total_tok
            ),
            Style::default().fg(p.fg_primary).bg(scrim),
            mw,
        );
    }
    y += 1;
    if show_token_detail {
        if y < max_y {
            let mut parts = Vec::new();
            let prompt_total = app
                .total_input_tokens
                .saturating_add(app.total_cached_read_tokens);
            if app.total_cached_read_tokens > 0 || app.total_cached_write_tokens > 0 {
                if prompt_total > 0 {
                    let hit = app.total_cached_read_tokens as f64 / prompt_total as f64 * 100.0;
                    parts.push(format!(
                        "Cached: {} ({hit:.0}% hit)",
                        app.total_cached_read_tokens
                    ));
                } else {
                    parts.push(format!("Cached: {}", app.total_cached_read_tokens));
                }
            }
            if app.total_cached_write_tokens > 0 {
                parts.push(format!("Cache write: {}", app.total_cached_write_tokens));
            }
            if app.total_thought_tokens > 0 {
                parts.push(format!("Thought: {}", app.total_thought_tokens));
            }
            put_str(
                buf,
                popup.x + 2,
                y,
                &parts.join("  "),
                Style::default().fg(p.fg_secondary).bg(scrim),
                mw,
            );
        }
        y += 1;
    }

    let ctx_frac = if app.context_size > 0 {
        (app.context_used as f64 / app.context_size as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if y < max_y {
        if app.context_size == 0 {
            put_str(
                buf,
                popup.x + 2,
                y,
                "Context Window  known after the first answer",
                Style::default().fg(p.fg_secondary).bg(scrim),
                mw,
            );
        } else {
            let ctx_bar_w = 20usize;
            let filled = ((ctx_frac * ctx_bar_w as f64).round() as usize).min(ctx_bar_w);
            let empty = ctx_bar_w.saturating_sub(filled);
            put_spans(
                buf,
                popup.x + 2,
                y,
                &[
                    (
                        "Context Window  [".to_string(),
                        Style::default().fg(p.fg_secondary).bg(scrim),
                    ),
                    (
                        "█".repeat(filled),
                        Style::default().fg(accent_bar).bg(scrim),
                    ),
                    ("░".repeat(empty), Style::default().fg(empty_bar).bg(scrim)),
                    (
                        format!(
                            "] {:>3.0}% ({}/{})",
                            ctx_frac * 100.0,
                            app.context_used,
                            app.context_size
                        ),
                        Style::default().fg(p.fg_secondary).bg(scrim),
                    ),
                ],
                mw,
            );
        }
    }
    y += 2;

    if y - 1 < max_y {
        for x in popup.x + 1..popup.x + popup.width.saturating_sub(1) {
            if let Some(c) = buf.cell_mut((x, y - 1)) {
                c.set_char('─')
                    .set_style(Style::default().fg(p.divider).bg(scrim));
            }
        }
    }

    let status_note = if app.usage_loading && app.usage_data.is_some() {
        let sp = SPIN[app.spinner_tick % SPIN.len()];
        format!("  {sp} refreshing…")
    } else if let Some(ts) = app.usage_fetched_at {
        let secs = ts.elapsed().as_secs();
        if secs < 5 {
            "  live".to_string()
        } else {
            format!("  updated {secs}s ago")
        }
    } else if app.usage_data.is_some() {
        "  cached".to_string()
    } else {
        String::new()
    };
    let hdr_title = "Account quota of agy";
    if y < max_y {
        put_str(
            buf,
            popup.x + 2,
            y,
            hdr_title,
            Style::default()
                .fg(p.accent_secondary)
                .bg(scrim)
                .add_modifier(Modifier::BOLD),
            mw,
        );
        if !status_note.is_empty() {
            let sx = popup.x + 2 + hdr_title.chars().count() as u16;
            let rem = (popup.x + popup.width.saturating_sub(2)).saturating_sub(sx);
            if rem > 2 {
                put_str(
                    buf,
                    sx,
                    y,
                    &status_note,
                    Style::default()
                        .fg(if app.usage_loading {
                            p.warning
                        } else {
                            p.fg_dim
                        })
                        .bg(scrim),
                    rem,
                );
            }
        }
    }

    if quota_y >= max_y {
        return;
    }

    if app.usage_data.is_none() && app.usage_loading {
        let sp = SPIN[app.spinner_tick % SPIN.len()];
        put_str(
            buf,
            popup.x + 2,
            quota_y,
            &format!("{sp} Fetching account quota..."),
            Style::default().fg(p.warning).bg(scrim),
            mw,
        );
    } else if app.usage_data.is_none()
        && let Some(err) = &app.usage_error
    {
        put_str(
            buf,
            popup.x + 2,
            quota_y,
            &format!("Error: {err}"),
            Style::default().fg(p.error).bg(scrim),
            mw,
        );
    } else {
        for (i, spans) in quota_lines
            .iter()
            .skip(app.usage_scroll)
            .take(quota_view_h)
            .enumerate()
        {
            if !spans.is_empty() {
                put_spans(buf, popup.x + 2, quota_y + i as u16, spans, row_w);
            }
        }
        if scrolling {
            let sb_area = Rect {
                x: popup.x + popup.width.saturating_sub(2),
                y: quota_y,
                width: 1,
                height: quota_view_h as u16,
            };
            render_sleek_scrollbar(
                frame,
                sb_area,
                total_quota_lines,
                quota_view_h,
                app.usage_scroll,
                &p,
            );
        }
    }
}

fn render_info_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let preserve_qr = app.info_modal_title == "Remote Control pairing";
    let mut popup = centered_rect(76, 62, area);
    if preserve_qr {
        let max_qr_w = app
            .info_modal_lines
            .iter()
            .filter(|l| l.contains(['█', '▀', '▄']))
            .map(|l| text_width(l).saturating_add(4))
            .max()
            .unwrap_or(0);
        if max_qr_w > popup.width {
            let w = max_qr_w.min(area.width);
            popup.width = w;
            popup.x = area.x + area.width.saturating_sub(w) / 2;
        }
    }
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    let title = format!(" {} · ↑↓ scroll · Esc close ", app.info_modal_title);
    draw_cinema_modal_box(popup, buf, &title, p);
    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);
    let max_rows = popup.height.saturating_sub(3).max(1) as usize;
    let lines: Vec<String> = app
        .info_modal_lines
        .iter()
        .flat_map(|l| {
            if preserve_qr && l.contains(['█', '▀', '▄']) {
                vec![l.clone()]
            } else {
                wrap_line(l, mw as usize)
            }
        })
        .collect();
    app.info_modal_rows = lines.len();
    let scroll = app
        .info_modal_scroll
        .min(lines.len().saturating_sub(max_rows));
    app.info_modal_scroll = scroll;

    for (i, line) in lines.iter().skip(scroll).take(max_rows).enumerate() {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 2 + i as u16,
            line,
            Style::default().fg(p.fg_primary).bg(scrim),
            mw,
        );
    }
}

/// A box in the middle, just high enough for its content.
pub fn dialog_rect(area: Rect, width: u16, rows: usize) -> Rect {
    let w = width
        .min(area.width.saturating_sub(2))
        .max(20)
        .min(area.width);
    let h = (rows as u16 + 4).min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn render_confirm_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let Some(c) = &app.confirm else { return };
    let p = &app.palette;
    let inner = 70u16.min(area.width.saturating_sub(2)).saturating_sub(4);
    let mut lines: Vec<String> = c
        .lines
        .iter()
        .flat_map(|l| wrap_line(l, inner as usize))
        .collect();
    lines.push(String::new());
    let popup = dialog_rect(area, 70, lines.len() + 1);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, &format!(" {} ", c.title), p);
    let base = Style::default().bg(p.bg_elevated);
    for (i, line) in lines.iter().enumerate() {
        let y = popup.y + 2 + i as u16;
        put_str(buf, popup.x + 2, y, line, base.fg(p.fg_primary), inner);
    }
    let hint = if c.job.is_some() {
        format!("Enter {} · Esc cancel", c.action)
    } else {
        "Enter go back · s send it to agy as a message".to_string()
    };
    put_str(
        buf,
        popup.x + 2,
        popup.y + popup.height.saturating_sub(2),
        &hint,
        base.fg(p.accent_primary).add_modifier(Modifier::BOLD),
        inner,
    );
}

fn render_question_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    app.question_row_rects.clear();
    let Some(q) = app.question.as_mut() else {
        return;
    };
    let p = &app.palette;
    let base = Style::default().bg(p.bg_elevated);
    let strong = base.fg(p.accent_primary).add_modifier(Modifier::BOLD);
    let inner = 76u16.min(area.width.saturating_sub(2)).saturating_sub(4);
    let wrap = |text: &str, indent: usize| -> Vec<String> {
        text.lines()
            .flat_map(|l| wrap_line(l, (inner as usize).saturating_sub(indent)))
            .collect()
    };

    let mut lines: Vec<(String, Style, Option<usize>)> = Vec::new();
    let mut cursor_line = 0;
    let Some(field) = q.field() else {
        // A form without fields only needs a yes or no
        lines.extend(
            wrap(&q.request.message, 0)
                .into_iter()
                .map(|l| (l, base.fg(p.fg_primary), None)),
        );
        let rects = draw_question_box(
            frame,
            area,
            p,
            (" agy asks ", "Enter OK · Esc cancel"),
            &lines,
            0,
            &mut q.scroll_up,
        );
        app.question_row_rects = rects;
        return;
    };
    let msg = q.request.message.trim();
    let generic_msg = msg.is_empty()
        || msg == "The agent has a question."
        || (msg.starts_with("The agent has ") && msg.ends_with(" questions."));
    if !generic_msg {
        lines.extend(
            wrap(msg, 0)
                .into_iter()
                .map(|l| (l, base.fg(p.fg_secondary), None)),
        );
        lines.push((String::new(), base, None));
    }
    lines.extend(
        wrap(&field.title, 0)
            .into_iter()
            .map(|l| (l, base.fg(p.fg_primary).add_modifier(Modifier::BOLD), None)),
    );
    if let Some(desc) = &field.description {
        lines.extend(
            wrap(desc, 0)
                .into_iter()
                .map(|l| (l, base.fg(p.fg_secondary), None)),
        );
    }
    lines.push((String::new(), base, None));

    let typed = format!("{}▏", q.text);
    for (i, (_, label)) in field.choices.iter().enumerate() {
        let here = i == q.selected;
        let mark = match (field.multiple, q.checked.get(i)) {
            (true, Some(true)) => "[x] ",
            (true, _) => "[ ] ",
            _ => "",
        };
        if here {
            cursor_line = lines.len();
        }
        let style = if here { strong } else { base.fg(p.fg_primary) };
        let prefix = format!("  {}. {mark}", i + 1);
        let prefix_w = prefix.chars().count();
        let pad = " ".repeat(prefix_w);
        for (n, part) in wrap(label, prefix_w).into_iter().enumerate() {
            let head = if n == 0 {
                format!("{} {}. {mark}", if here { "▸" } else { " " }, i + 1)
            } else {
                pad.clone()
            };
            lines.push((format!("{head}{part}"), style, Some(i)));
        }
    }
    if field.choices.is_empty() {
        cursor_line = lines.len();
        lines.extend(
            wrap(&typed, 2)
                .into_iter()
                .map(|l| (format!("▸ {l}"), strong, None)),
        );
    } else if field.other_key.is_some() {
        let here = q.on_other();
        if here {
            cursor_line = lines.len();
        }
        let text = match (here, q.text.is_empty()) {
            (true, _) => typed,
            (false, true) => "type your own answer".to_string(),
            (false, false) => q.text.clone(),
        };
        let other_num = field.choices.len() + 1;
        let prefix = format!("  {other_num}. Other: ");
        let prefix_w = prefix.chars().count();
        let pad = " ".repeat(prefix_w);
        let style = if here { strong } else { base.fg(p.fg_muted) };
        for (n, part) in wrap(&text, prefix_w).into_iter().enumerate() {
            let head = if n == 0 {
                format!("{} {other_num}. Other: ", if here { "▸" } else { " " })
            } else {
                pad.clone()
            };
            lines.push((format!("{head}{part}"), style, Some(field.choices.len())));
        }
    }
    if let Some(problem) = &q.problem {
        lines.push((String::new(), base, None));
        lines.push((problem.clone(), base.fg(p.error), None));
    }
    let total = q.request.fields.len();
    let title = if total > 1 {
        format!(" agy asks · {} of {total} ", q.step + 1)
    } else {
        " agy asks ".to_string()
    };
    let base_hint = match (field.choices.is_empty(), field.multiple) {
        (true, _) => "Type answer · Enter submit · Esc cancel",
        (_, true) => "Space/1-N toggle · ↑↓ move · Enter submit · Esc cancel",
        _ => "1-N pick · ↑↓ move · Enter confirm · Esc cancel",
    };
    let hint = if q.step > 0 {
        format!("{base_hint} · Shift+Tab back")
    } else {
        base_hint.to_string()
    };
    let up = &mut q.scroll_up;
    let rects = draw_question_box(frame, area, p, (&title, &hint), &lines, cursor_line, up);
    app.question_row_rects = rects;
}

fn draw_question_box(
    frame: &mut Frame,
    area: Rect,
    p: &ThemePalette,
    (title, hint): (&str, &str),
    lines: &[(String, Style, Option<usize>)],
    cursor_line: usize,
    scroll_up: &mut usize,
) -> Vec<(usize, Rect)> {
    let popup = dialog_rect(area, 76, lines.len() + 2);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, title, p);
    let inner = popup.width.saturating_sub(4);
    let view = popup.height.saturating_sub(5).max(1) as usize;
    let scroll = (cursor_line + 2)
        .saturating_sub(view)
        .min(lines.len().saturating_sub(view));
    *scroll_up = (*scroll_up).min(scroll);
    let scroll = scroll - *scroll_up;
    let hint = if lines.len() > view {
        format!("{hint} · PgUp/PgDn scroll")
    } else {
        hint.to_string()
    };
    let mut row_rects = Vec::new();
    for (i, (line, style, row_idx)) in lines.iter().skip(scroll).take(view).enumerate() {
        let y = popup.y + 2 + i as u16;
        put_str(buf, popup.x + 2, y, line, *style, inner);
        if let Some(row_idx) = row_idx {
            row_rects.push((
                *row_idx,
                Rect {
                    x: popup.x + 2,
                    y,
                    width: inner,
                    height: 1,
                },
            ));
        }
    }
    put_str(
        buf,
        popup.x + 2,
        popup.y + popup.height.saturating_sub(2),
        &hint,
        Style::default().fg(p.fg_muted).bg(p.bg_elevated),
        inner,
    );
    row_rects
}

fn render_theme_picker(frame: &mut Frame, area: Rect, app: &mut AppState) {
    if area.width < 20 || area.height < 10 {
        return;
    }
    let p = app.palette.clone();
    let scrim = p.bg_elevated;
    let box_w = area.width.saturating_sub(4).clamp(64, 86).min(area.width);
    let box_h = 21u16.min(area.height.saturating_sub(2)).max(10);
    let popup = Rect {
        x: area.x + area.width.saturating_sub(box_w) / 2,
        y: area.y + area.height.saturating_sub(box_h) / 2,
        width: box_w,
        height: box_h,
    };
    frame.render_widget(Clear, popup);
    app.theme_modal_rect = Some(popup);
    app.theme_left_rects.clear();
    app.theme_right_rects.clear();
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(
        popup,
        buf,
        " Theme & Color Sync · ←→ box · ↑↓ preview · Enter apply · Esc cancel ",
        &p,
    );

    let div_y = popup.y + popup.height.saturating_sub(3);
    let hdr_div_y = popup.y + 2;
    let footer_y = popup.y + popup.height.saturating_sub(2);
    let left_w = 24u16.min(popup.width / 3).max(16);
    let split_x = popup.x + 1 + left_w;

    // Vertical split line between Left & Right boxes
    for y in (popup.y + 1)..div_y {
        if let Some(c) = buf.cell_mut((split_x, y)) {
            c.set_char('│')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
    }

    // Header divider line beneath column titles (`CATEGORIES` / right pane title)
    if hdr_div_y < div_y {
        for x in (popup.x + 1)..(popup.x + popup.width.saturating_sub(1)) {
            if let Some(c) = buf.cell_mut((x, hdr_div_y)) {
                c.set_char(if x == split_x { '┼' } else { '─' })
                    .set_style(Style::default().fg(p.border).bg(scrim));
            }
        }
        if let Some(c) = buf.cell_mut((popup.x, hdr_div_y)) {
            c.set_char('├')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
        if let Some(c) = buf.cell_mut((popup.x + popup.width.saturating_sub(1), hdr_div_y)) {
            c.set_char('┤')
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
    }

    // Footer horizontal divider
    for x in (popup.x + 1)..(popup.x + popup.width.saturating_sub(1)) {
        if let Some(c) = buf.cell_mut((x, div_y)) {
            c.set_char(if x == split_x { '┴' } else { '─' })
                .set_style(Style::default().fg(p.border).bg(scrim));
        }
    }
    if let Some(c) = buf.cell_mut((popup.x, div_y)) {
        c.set_char('├')
            .set_style(Style::default().fg(p.border).bg(scrim));
    }
    if let Some(c) = buf.cell_mut((popup.x + popup.width.saturating_sub(1), div_y)) {
        c.set_char('┤')
            .set_style(Style::default().fg(p.border).bg(scrim));
    }

    let left_focused = app.theme_picker_pane == ThemePickerPane::Left;
    let right_focused = app.theme_picker_pane == ThemePickerPane::Right;
    let header_y = popup.y + 1;

    // Left box: Grouped & indented category list
    let left_hdr_style = if left_focused {
        Style::default()
            .fg(p.accent_primary)
            .bg(scrim)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(p.fg_muted).bg(scrim)
    };
    put_str(
        buf,
        popup.x + 2,
        header_y,
        if left_focused {
            "▸ CATEGORIES"
        } else {
            "  CATEGORIES"
        },
        left_hdr_style,
        left_w.saturating_sub(2),
    );

    let mut left_rects = Vec::new();
    let content_top = popup.y + 3;
    let avail_h = div_y.saturating_sub(content_top);
    let draw_left_cat = |buf: &mut Buffer,
                         left_rects: &mut Vec<(usize, Rect)>,
                         idx: usize,
                         cat: ThemeCategory,
                         y: u16| {
        if y >= div_y {
            return;
        }
        let is_sel = idx == app.theme_picker_category;
        let arrow = if is_sel {
            if left_focused { "▸ " } else { "• " }
        } else {
            "  "
        };
        let row_style = if is_sel {
            Style::default()
                .fg(p.accent_primary)
                .bg(scrim)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_primary).bg(scrim)
        };
        let label_text = format!("{arrow}{}", cat.label());
        put_str(
            buf,
            popup.x + 3,
            y,
            &label_text,
            row_style,
            left_w.saturating_sub(5),
        );
        if cat == ThemeCategory::Builtin {
            let count_txt = format!("{}", ThemePreset::ALL.len());
            put_str(
                buf,
                split_x.saturating_sub(2),
                y,
                &count_txt,
                Style::default().fg(p.fg_dim).bg(scrim),
                2,
            );
        } else if cat == ThemeCategory::Background {
            let (r, g, b) = p.bg_base_rgb;
            put_str(
                buf,
                split_x.saturating_sub(3),
                y,
                "██",
                Style::default().fg(Color::Rgb(r, g, b)).bg(scrim),
                2,
            );
        } else if let Some(src) = cat.watcher_source() {
            let insp = inspect_watcher_source(src, None);
            let (dot, dot_color) = if insp.found {
                ("●", p.success)
            } else {
                ("○", p.fg_dim)
            };
            put_str(
                buf,
                split_x.saturating_sub(2),
                y,
                dot,
                Style::default().fg(dot_color).bg(scrim),
                1,
            );
        }
        left_rects.push((
            idx,
            Rect {
                x: popup.x + 1,
                y,
                width: left_w,
                height: 1,
            },
        ));
    };

    if avail_h >= 13 {
        let group_style = Style::default()
            .fg(p.fg_dim)
            .bg(scrim)
            .add_modifier(Modifier::BOLD);
        put_str(
            buf,
            popup.x + 2,
            content_top,
            "PRESETS",
            group_style,
            left_w.saturating_sub(2),
        );
        draw_left_cat(
            buf,
            &mut left_rects,
            0,
            ThemeCategory::Builtin,
            content_top + 1,
        );

        put_str(
            buf,
            popup.x + 2,
            content_top + 3,
            "LIVE SYNC",
            group_style,
            left_w.saturating_sub(2),
        );
        draw_left_cat(
            buf,
            &mut left_rects,
            1,
            ThemeCategory::Matugen,
            content_top + 4,
        );
        draw_left_cat(
            buf,
            &mut left_rects,
            2,
            ThemeCategory::Caelestia,
            content_top + 5,
        );
        draw_left_cat(
            buf,
            &mut left_rects,
            3,
            ThemeCategory::Pywal,
            content_top + 6,
        );

        put_str(
            buf,
            popup.x + 2,
            content_top + 8,
            "TERMINAL",
            group_style,
            left_w.saturating_sub(2),
        );
        draw_left_cat(
            buf,
            &mut left_rects,
            4,
            ThemeCategory::Ansi,
            content_top + 9,
        );

        put_str(
            buf,
            popup.x + 2,
            content_top + 11,
            "SURFACE",
            group_style,
            left_w.saturating_sub(2),
        );
        draw_left_cat(
            buf,
            &mut left_rects,
            5,
            ThemeCategory::Background,
            content_top + 12,
        );

        if div_y > popup.y + 16 {
            let nav_hint = if left_focused {
                "→ / Tab: select"
            } else {
                "← / Tab: categories"
            };
            put_str(
                buf,
                popup.x + 2,
                div_y.saturating_sub(1),
                nav_hint,
                Style::default().fg(p.fg_dim).bg(scrim),
                left_w.saturating_sub(2),
            );
        }
    } else {
        let hidden = (app.theme_picker_category + 1).saturating_sub(avail_h as usize);
        for (i, &cat) in ThemeCategory::ALL.iter().enumerate().skip(hidden) {
            let y = content_top + (i - hidden) as u16;
            draw_left_cat(buf, &mut left_rects, i, cat, y);
        }
    }
    app.theme_left_rects = left_rects;

    // Right box: Theme / Sync options for the focused category
    let rx = split_x + 2;
    let right_col_w = (popup.x + popup.width.saturating_sub(1)).saturating_sub(split_x + 1);
    let right_w = right_col_w.saturating_sub(2);
    let active_cat =
        ThemeCategory::ALL[app.theme_picker_category.min(ThemeCategory::ALL.len() - 1)];

    let right_hdr_title = match active_cat {
        ThemeCategory::Builtin => "SELECT THEME · BUILT-IN",
        ThemeCategory::Matugen => "MATUGEN · WALLPAPER SYNC",
        ThemeCategory::Caelestia => "CAELESTIA · SHELL SYNC",
        ThemeCategory::Pywal => "PYWAL · WAL CACHE SYNC",
        ThemeCategory::Ansi => "TERMINAL ANSI · NATIVE",
        ThemeCategory::Background => "SOLID BACKGROUND · NON-GLASS",
    };
    let right_hdr_style = if right_focused {
        Style::default()
            .fg(p.accent_primary)
            .bg(scrim)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(p.fg_muted).bg(scrim)
    };
    put_str(
        buf,
        rx,
        header_y,
        &format!(
            "{}{right_hdr_title}",
            if right_focused { "▸ " } else { "  " }
        ),
        right_hdr_style,
        right_w,
    );

    let mut right_rects = Vec::new();
    let item_start_y = popup.y + 4;
    let right_cap_style = Style::default()
        .fg(p.fg_dim)
        .bg(scrim)
        .add_modifier(Modifier::BOLD);
    match active_cat {
        ThemeCategory::Builtin => {
            if content_top < div_y {
                put_str(
                    buf,
                    rx,
                    content_top,
                    "Built-in palettes (default: Ocean Blue)",
                    Style::default().fg(p.fg_dim).bg(scrim),
                    right_w,
                );
            }
            let room = div_y.saturating_sub(item_start_y) as usize;
            let hidden = (app.theme_picker_item + 1).saturating_sub(room);
            for (i, &preset) in ThemePreset::ALL.iter().enumerate().skip(hidden) {
                let y = item_start_y + (i - hidden) as u16;
                if y >= div_y {
                    break;
                }
                let is_sel = i == app.theme_picker_item;
                let arrow = if is_sel {
                    if right_focused { "▸ " } else { "• " }
                } else {
                    "  "
                };
                let (c1, c2) = preset_accents(preset);
                let name_style = if is_sel {
                    Style::default()
                        .fg(p.accent_primary)
                        .bg(scrim)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(p.fg_primary).bg(scrim)
                };
                put_str(buf, rx + 2, y, arrow, name_style, 2);
                put_str(
                    buf,
                    rx + 4,
                    y,
                    "██",
                    Style::default().fg(Color::Rgb(c1.0, c1.1, c1.2)).bg(scrim),
                    2,
                );
                put_str(
                    buf,
                    rx + 7,
                    y,
                    "██",
                    Style::default().fg(Color::Rgb(c2.0, c2.1, c2.2)).bg(scrim),
                    2,
                );
                let label_part = if preset == ThemePreset::OceanBlue {
                    format!("{} (default)", preset.label())
                } else {
                    preset.label().to_string()
                };
                let avail_lbl = right_w.saturating_sub(10).min(22);
                put_str(buf, rx + 10, y, &label_part, name_style, avail_lbl);
                let tag_x = rx + 32;
                let avail_tag = (rx + right_w).saturating_sub(tag_x);
                if avail_tag >= 8 {
                    put_str(
                        buf,
                        tag_x,
                        y,
                        preset.tagline(),
                        Style::default().fg(p.fg_muted).bg(scrim),
                        avail_tag,
                    );
                }
                right_rects.push((
                    i,
                    Rect {
                        x: split_x + 1,
                        y,
                        width: right_col_w,
                        height: 1,
                    },
                ));
            }
            let tip_y = item_start_y + ThemePreset::ALL.len() as u16 + 1;
            if tip_y < div_y {
                put_str(
                    buf,
                    rx,
                    tip_y,
                    "Tip: [←→] pane · [g] glass · [b] bg · [Enter] save",
                    Style::default().fg(p.fg_dim).bg(scrim),
                    right_w,
                );
            }
        }
        ThemeCategory::Matugen | ThemeCategory::Caelestia | ThemeCategory::Pywal => {
            if let Some(src) = active_cat.watcher_source() {
                if content_top < div_y {
                    put_str(buf, rx, content_top, "Sync mode:", right_cap_style, right_w);
                }
                let opts = ["Auto-Sync Live (Glass)", "Auto-Sync Live (Solid)"];
                for (i, opt_label) in opts.iter().enumerate() {
                    let y = item_start_y + i as u16;
                    if y >= div_y {
                        break;
                    }
                    let is_sel = i == app.theme_picker_item;
                    let arrow = if is_sel {
                        if right_focused { "▸ " } else { "• " }
                    } else {
                        "  "
                    };
                    let st = if is_sel {
                        Style::default()
                            .fg(p.accent_primary)
                            .bg(scrim)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(p.fg_primary).bg(scrim)
                    };
                    put_str(
                        buf,
                        rx + 2,
                        y,
                        &format!("{arrow}{opt_label}"),
                        st,
                        right_w.saturating_sub(2),
                    );
                    right_rects.push((
                        i,
                        Rect {
                            x: split_x + 1,
                            y,
                            width: right_col_w,
                            height: 1,
                        },
                    ));
                }

                let override_path = if app.config.theme.watcher_source == src {
                    app.config.theme.watcher_path.as_deref()
                } else {
                    None
                };
                let insp = inspect_watcher_source(src, override_path);
                let info_y = item_start_y + 3;
                if info_y < div_y {
                    let (status_txt, status_col) = if insp.found {
                        ("Status: ● Detected (live auto-reload)", p.success)
                    } else {
                        ("Status: ○ File not found (uses preset fallback)", p.warning)
                    };
                    put_str(
                        buf,
                        rx,
                        info_y,
                        status_txt,
                        Style::default().fg(status_col).bg(scrim),
                        right_w,
                    );
                }
                if info_y + 1 < div_y {
                    let path_txt = format!(
                        "File:   {}",
                        display_path(
                            &insp.path.to_string_lossy(),
                            right_w.saturating_sub(8) as usize
                        )
                    );
                    put_str(
                        buf,
                        rx,
                        info_y + 1,
                        &path_txt,
                        Style::default().fg(p.fg_muted).bg(scrim),
                        right_w,
                    );
                }
                if info_y + 3 < div_y {
                    if let Some((c1, c2)) = insp.accents {
                        put_str(
                            buf,
                            rx,
                            info_y + 3,
                            "Colors: ",
                            Style::default().fg(p.fg_muted).bg(scrim),
                            8,
                        );
                        put_str(
                            buf,
                            rx + 8,
                            info_y + 3,
                            "██",
                            Style::default().fg(Color::Rgb(c1.0, c1.1, c1.2)).bg(scrim),
                            2,
                        );
                        put_str(
                            buf,
                            rx + 11,
                            info_y + 3,
                            &format!("#{:02x}{:02x}{:02x}", c1.0, c1.1, c1.2),
                            Style::default().fg(p.fg_secondary).bg(scrim),
                            9,
                        );
                        if right_w >= 32 {
                            put_str(
                                buf,
                                rx + 21,
                                info_y + 3,
                                "██",
                                Style::default().fg(Color::Rgb(c2.0, c2.1, c2.2)).bg(scrim),
                                2,
                            );
                            put_str(
                                buf,
                                rx + 24,
                                info_y + 3,
                                &format!("#{:02x}{:02x}{:02x}", c2.0, c2.1, c2.2),
                                Style::default().fg(p.fg_secondary).bg(scrim),
                                9,
                            );
                        }
                    } else {
                        put_str(
                            buf,
                            rx,
                            info_y + 3,
                            &format!("Run {} to generate palette colors.", src.label()),
                            Style::default().fg(p.fg_dim).bg(scrim),
                            right_w,
                        );
                    }
                }
                if info_y + 5 < div_y {
                    put_str(
                        buf,
                        rx,
                        info_y + 5,
                        "Changes apply immediately & watch file updates live.",
                        Style::default().fg(p.fg_dim).bg(scrim),
                        right_w,
                    );
                }
            }
        }
        ThemeCategory::Ansi => {
            if content_top < div_y {
                put_str(
                    buf,
                    rx,
                    content_top,
                    "Palette mode:",
                    right_cap_style,
                    right_w,
                );
            }
            if item_start_y < div_y {
                let arrow = if right_focused { "▸ " } else { "• " };
                let st = Style::default()
                    .fg(p.accent_primary)
                    .bg(scrim)
                    .add_modifier(Modifier::BOLD);
                put_str(
                    buf,
                    rx + 2,
                    item_start_y,
                    &format!("{arrow}Native Terminal ANSI (16-color)"),
                    st,
                    right_w.saturating_sub(2),
                );
                right_rects.push((
                    0,
                    Rect {
                        x: split_x + 1,
                        y: item_start_y,
                        width: right_col_w,
                        height: 1,
                    },
                ));
            }
            if item_start_y + 2 < div_y {
                put_str(
                    buf,
                    rx,
                    item_start_y + 2,
                    "Palette:",
                    Style::default().fg(p.fg_muted).bg(scrim),
                    8,
                );
                let ansi_cols = [
                    Color::Cyan,
                    Color::Blue,
                    Color::Green,
                    Color::Yellow,
                    Color::Red,
                    Color::Magenta,
                ];
                for (ci, col) in ansi_cols.iter().enumerate() {
                    let sx = rx + 9 + (ci as u16) * 3;
                    if sx + 2 <= rx + right_w {
                        put_str(
                            buf,
                            sx,
                            item_start_y + 2,
                            "██",
                            Style::default().fg(*col).bg(scrim),
                            2,
                        );
                    }
                }
            }
            if item_start_y + 4 < div_y {
                put_str(
                    buf,
                    rx,
                    item_start_y + 4,
                    "Inherits your Kitty / terminal ANSI 0-15 palette.",
                    Style::default().fg(p.fg_secondary).bg(scrim),
                    right_w,
                );
            }
        }
        ThemeCategory::Background => {
            if content_top < div_y {
                put_str(
                    buf,
                    rx,
                    content_top,
                    "Background when Glass is off (auto-previews solid)",
                    Style::default().fg(p.fg_dim).bg(scrim),
                    right_w,
                );
            }
            let total_bg = BackgroundPreset::ALL.len() + 1;
            let room = div_y.saturating_sub(item_start_y).max(1) as usize;
            let hidden = (app.theme_picker_item + 1).saturating_sub(room);
            for i in hidden..total_bg {
                let y = item_start_y + (i - hidden) as u16;
                if y >= div_y {
                    break;
                }
                let is_sel = i == app.theme_picker_item;
                let arrow = if is_sel {
                    if right_focused { "▸ " } else { "• " }
                } else {
                    "  "
                };
                let name_style = if is_sel {
                    Style::default()
                        .fg(p.accent_primary)
                        .bg(scrim)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(p.fg_primary).bg(scrim)
                };
                if let Some(&bgp) = BackgroundPreset::ALL.get(i) {
                    let swatch_rgb = bgp
                        .rgb()
                        .unwrap_or_else(|| preset_background(app.config.theme.preset));
                    put_str(buf, rx + 2, y, arrow, name_style, 2);
                    put_str(
                        buf,
                        rx + 4,
                        y,
                        "██",
                        Style::default()
                            .fg(Color::Rgb(swatch_rgb.0, swatch_rgb.1, swatch_rgb.2))
                            .bg(scrim),
                        2,
                    );
                    let avail_lbl = right_w.saturating_sub(7).min(21);
                    put_str(buf, rx + 7, y, bgp.label(), name_style, avail_lbl);
                    let detail = match bgp.rgb() {
                        Some((r, g, b)) => format!("#{r:02x}{g:02x}{b:02x} · {}", bgp.tagline()),
                        None => bgp.tagline().to_string(),
                    };
                    let tag_x = rx + 28;
                    let avail_tag = (rx + right_w).saturating_sub(tag_x);
                    if avail_tag >= 8 {
                        put_str(
                            buf,
                            tag_x,
                            y,
                            &detail,
                            Style::default().fg(p.fg_muted).bg(scrim),
                            avail_tag,
                        );
                    }
                } else {
                    let custom_rgb = parse_background_spec(&app.theme_bg_input)
                        .and_then(|s| s.rgb())
                        .or_else(|| match app.config.theme.background_spec() {
                            BackgroundSpec::CustomHex(rgb, _) => Some(rgb),
                            BackgroundSpec::Preset(_) => None,
                        })
                        .unwrap_or(p.bg_base_rgb);
                    put_str(buf, rx + 2, y, arrow, name_style, 2);
                    put_str(
                        buf,
                        rx + 4,
                        y,
                        "██",
                        Style::default()
                            .fg(Color::Rgb(custom_rgb.0, custom_rgb.1, custom_rgb.2))
                            .bg(scrim),
                        2,
                    );
                    if app.theme_bg_editing {
                        let edit_txt =
                            format!("Hex: {}_  (Enter apply · Esc back)", app.theme_bg_input);
                        put_str(
                            buf,
                            rx + 7,
                            y,
                            &edit_txt,
                            Style::default()
                                .fg(p.accent_primary)
                                .bg(scrim)
                                .add_modifier(Modifier::BOLD),
                            right_w.saturating_sub(7),
                        );
                    } else {
                        let lbl = match app.config.theme.background_spec() {
                            BackgroundSpec::CustomHex(_, hex) => format!("Custom ({hex})"),
                            BackgroundSpec::Preset(_) => "Custom hex…".to_string(),
                        };
                        let avail_lbl = right_w.saturating_sub(7).min(21);
                        put_str(buf, rx + 7, y, &lbl, name_style, avail_lbl);
                        let tag_x = rx + 28;
                        let avail_tag = (rx + right_w).saturating_sub(tag_x);
                        if avail_tag >= 8 {
                            put_str(
                                buf,
                                tag_x,
                                y,
                                "Enter to type #rrggbb",
                                Style::default().fg(p.fg_muted).bg(scrim),
                                avail_tag,
                            );
                        }
                    }
                }
                right_rects.push((
                    i,
                    Rect {
                        x: split_x + 1,
                        y,
                        width: right_col_w,
                        height: 1,
                    },
                ));
            }
        }
    }
    app.theme_right_rects = right_rects;

    // Live active palette footer strip
    let mut fx = popup.x + 2;
    let max_fx = popup.x + popup.width.saturating_sub(2);
    let mut put_foot = |txt: &str, st: Style| {
        let len = txt.chars().count() as u16;
        if fx + len <= max_fx {
            put_str(buf, fx, footer_y, txt, st, len);
            fx += len;
        }
    };
    if app.config.theme.glass {
        put_foot("Preview: ", Style::default().fg(p.fg_muted).bg(scrim));
        for (col, lbl) in [
            (p.accent_primary, " accent  "),
            (p.accent_secondary, " secondary  "),
            (p.success, " ok  "),
            (p.warning, " list  "),
            (p.error, " err  "),
        ] {
            put_foot("██", Style::default().fg(col).bg(scrim));
            put_foot(lbl, Style::default().fg(p.fg_secondary).bg(scrim));
        }
    } else {
        for (col, lbl) in [
            (p.accent_primary, " pri "),
            (p.accent_secondary, " sec "),
            (p.success, " ok "),
            (p.warning, " warn "),
            (p.error, " err "),
        ] {
            put_foot("██", Style::default().fg(col).bg(scrim));
            put_foot(lbl, Style::default().fg(p.fg_secondary).bg(scrim));
        }
    }
    let glass_tag = if app.config.theme.glass {
        "[g] Glass: ON".to_string()
    } else {
        let with_bg = format!(
            "[b] Bg: {}  [g] Glass: OFF",
            fit(&app.config.theme.background_label(), 16)
        );
        let full_w = text_width(&with_bg);
        if fx + full_w < max_fx {
            with_bg
        } else {
            "[g] Glass: OFF".to_string()
        }
    };
    let glass_w = text_width(&glass_tag);
    if fx + glass_w < max_fx {
        put_str(
            buf,
            max_fx.saturating_sub(glass_w),
            footer_y,
            &glass_tag,
            Style::default().fg(p.fg_muted).bg(scrim),
            glass_w,
        );
    }
}
