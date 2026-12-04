use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear;

use unicode_width::UnicodeWidthStr;

use crate::app::actions::{SettingRow, setting_rows};
use crate::app::agy_data::{format_reset_countdown, short_bucket_name};
use crate::app::keymap::with_current_keys;
use crate::app::models::{ModelPickerFocus, effort_description};
use crate::app::session_list::time_ago;
use crate::app::state::{
    KittyImagePlacement, ThemeCategory, ThemePickerPane, display_path, wrap_line,
};
use crate::app::{ActiveModal, AppState};
use crate::config::ThemePreset;
use crate::theme::ThemePalette;
use crate::theme::palette::{inspect_watcher_source, preset_accents};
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
        ActiveModal::PermissionPrompt => render_permission_modal(frame, area, app),
        ActiveModal::ModelPicker => render_model_picker(frame, area, app),
        ActiveModal::ModePicker => render_mode_picker(frame, area, app),
        ActiveModal::ThemePicker => render_theme_picker(frame, area, app),
        ActiveModal::Help => render_help_modal(frame, area, app),
        ActiveModal::ImagePreview => render_image_preview_modal(frame, area, app),
        ActiveModal::UsageModal => render_usage_modal(frame, area, app),
        ActiveModal::SettingsModal => render_settings_modal(frame, area, app),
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
            "No matching conversations. Press Ctrl+N to start a new session.",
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
        put_str(buf, list.x + 6, y, &row.title, style(title_fg), title_w);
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

fn render_help_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette.clone();
    let popup = centered_rect(68, 66, area);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(popup, buf, " XAGY // KEYBINDINGS & COMMANDS ", p);

    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);
    let mut rows = vec![
        ("Enter / S-Enter", "Send prompt / insert newline"),
        ("Ctrl+V", "Paste image from clipboard (inline preview)"),
        (
            "Ctrl+Shift+V",
            "Paste clipboard text into composer / filter",
        ),
        (
            "Alt+P / Alt+X",
            "Zoom attached image preview / remove image",
        ),
        (
            "Ctrl+Backspace",
            "Delete word (Ctrl+W, Alt+Backspace; Ctrl+Del next)",
        ),
        (
            "Ctrl+← / Ctrl+→",
            "Move by word (Ctrl+A / Ctrl+E: line start / end)",
        ),
        ("Ctrl+U / Ctrl+K", "Delete to the start / end of the line"),
        ("Ctrl+Z", "Undo typing (Ctrl+Shift+Z redo)"),
        ("↑ / ↓", "Previous / next sent prompt"),
        ("PgUp / PgDn", "Scroll the chat while typing"),
        ("@file / /cmd", "Fuzzy file picker / slash-command menu"),
        ("Tab", "Show / hide the side panels"),
        ("Alt+1 / Alt+2", "Show / hide Thinking / Live Activity"),
        (
            "t / Ctrl+T",
            "Jump to Thinking tab / toggle inline thinking",
        ),
        ("Enter / d", "Inspect file diff (s = unified / split)"),
        ("Ctrl+Y", "Copy latest code block (or mouse-drag to copy)"),
        ("Alt+T / /theme", "Theme presets & Matugen/Caelestia sync"),
        ("Alt+U / /usage", "View session tokens & agy account quota"),
        ("Alt+S / /settings", "Edit all agy and xagy settings"),
        (
            "/mcp / /plugins",
            "MCP servers & plugins (/mcp enable <name>)",
        ),
        (
            "!command",
            "Run a shell command and share the output with agy",
        ),
        (
            "/btw <question>",
            "Ask on the side, without changing the chat",
        ),
        ("/fork", "Continue in a copy of this conversation"),
        ("/add-dir <folder>", "Add a folder to the workspace"),
        ("Alt+E", "Write the prompt in your editor"),
        ("/agy", "Open this conversation in agy itself"),
        ("/login / /doctor", "Sign in / check for problems"),
        (
            "Ctrl+P / /resume",
            "Past conversations (Ctrl+Space favorite)",
        ),
        (
            "Ctrl+D in /resume",
            "Delete conversations (Tab selects several)",
        ),
        ("!cd <folder>", "Change the folder shown above the prompt"),
        ("Esc (scrolled up)", "Jump to the bottom of the chat"),
        (
            "Alt+M / /model",
            "Select model, Effort slider & Orchestrator",
        ),
        (
            "Shift+Tab / /mode",
            "Cycle agent mode (Default/Accept/Plan)",
        ),
        ("g / Ctrl+G", "Toggle Glass Transparency vs Solid Slate"),
        (
            "Esc (agy working)",
            "Interrupt agy (press twice in vim mode)",
        ),
        ("Ctrl+C", "Interrupt agy (or quit when idle)"),
        ("/codesearch", "Find text in the workspace"),
        ("/keybindings", "Change these shortcuts"),
        (
            "/statusline / /title",
            "Choose what the top line / title shows",
        ),
        ("/vim", "Turn vim keybindings on or off"),
    ];
    if app.config.ui.vim_mode {
        rows.extend([
            ("", ""),
            ("VIM", "Esc: INSERT → NORMAL → chat"),
            ("i a I A o O", "Insert"),
            ("h j k l w b e 0 ^ $", "Move (also gg G f t ; , % { })"),
            ("d c y + motion", "Delete / change / yank (dd ciw da\" y$)"),
            ("x s r ~ J D C S", "Quick edits"),
            ("p P / u Ctrl+R / .", "Put / undo, redo / repeat"),
            ("v V", "Select characters / lines"),
            ("/ or : (empty)", "Open the command menu"),
            ("j / k at the edge", "Next / previous prompt from history"),
            ("Ctrl+D / Ctrl+U", "Scroll chat half a page"),
            ("gg / G in chat", "Jump to top / bottom"),
            ("Ctrl+N / Ctrl+P", "Move in the / and @ menus"),
        ]);
    }
    let view = popup.height.saturating_sub(3) as usize;
    app.help_scroll = app.help_scroll.min(rows.len().saturating_sub(view));

    for (i, (k, desc)) in rows.iter().skip(app.help_scroll).take(view).enumerate() {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 2 + i as u16,
            &format!("{:<19} {desc}", with_current_keys(&app.config.keys, k)),
            Style::default().fg(p.fg_primary).bg(scrim),
            mw,
        );
    }
    let sb_area = Rect {
        x: popup.x + popup.width.saturating_sub(2),
        y: popup.y + 2,
        width: 1,
        height: view as u16,
    };
    render_sleek_scrollbar(frame, sb_area, rows.len(), view, app.help_scroll, p);
}

fn render_image_preview_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = app.palette.clone();
    let popup = centered_rect(80, 80, area);
    frame.render_widget(Clear, popup);
    app.kitty_placements.clear();
    app.preview_modal_rect = Some(popup);
    let buf = frame.buffer_mut();

    let total = app.composer.images.len();
    let title = if total > 0 {
        let idx = app.image_preview_idx.min(total - 1);
        format!(
            " Image Preview ({}/{}) · ←→ switch · x/Del remove · Esc/Enter close ",
            idx + 1,
            total
        )
    } else {
        " Image Preview · Esc close ".to_string()
    };
    draw_cinema_modal_box(popup, buf, &title, &p);

    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);
    if total == 0 {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 2,
            "No attached images.",
            Style::default().fg(p.fg_muted).bg(scrim),
            mw,
        );
        return;
    }

    let idx = app.image_preview_idx.min(total - 1);
    let img = app.composer.images[idx].clone();
    let inner_w = popup.width.saturating_sub(4);
    let inner_h = popup.height.saturating_sub(4);
    let inner_rect = Rect {
        x: popup.x + 2,
        y: popup.y + 2,
        width: inner_w,
        height: inner_h,
    };

    if app.kitty_graphics {
        let fit = fit_kitty_cells(img.width, img.height, inner_rect);
        let png_b64 = encode_resized_png_base64(&img.raw_bytes, 1280, 800)
            .unwrap_or_else(|| img.data_base64.clone());
        let id = 10_000 + img.id as u32;
        app.kitty_placements.push(KittyImagePlacement {
            id,
            rect: fit,
            png_base64: png_b64,
        });
    } else if let Some(pixels) = render_image_halfblocks(&img.raw_bytes, inner_w, inner_h) {
        let pw = pixels.first().map_or(0, |r| r.len()) as u16;
        let ph = (pixels.len() / 2) as u16;
        let img_area = Rect {
            x: popup.x + 2 + inner_w.saturating_sub(pw) / 2,
            y: popup.y + 2 + inner_h.saturating_sub(ph) / 2,
            width: pw,
            height: ph,
        };
        render_halfblock_pixels(buf, img_area, &pixels);
    }

    let footer_y = popup.y + popup.height.saturating_sub(2);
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

    let remove_lbl = "[× Remove]";
    let close_lbl = "[Esc Close]";
    let close_w = close_lbl.chars().count() as u16;
    let remove_w = remove_lbl.chars().count() as u16;
    let right_x = popup.x + popup.width.saturating_sub(2);
    if right_x > popup.x + close_w + remove_w + 4 {
        let close_x = right_x - close_w;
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
        app.preview_remove_rect = Some(Rect {
            x: remove_x,
            y: footer_y,
            width: remove_w,
            height: 1,
        });
        app.preview_close_rect = Some(Rect {
            x: close_x,
            y: footer_y,
            width: close_w,
            height: 1,
        });
    }
}

fn render_usage_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    const SPIN: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];
    let p = &app.palette;
    let box_w = area.width.saturating_sub(2).clamp(56, 80);
    let box_h = area.height.saturating_sub(2).clamp(16, 24);
    let popup = Rect {
        x: area.x + area.width.saturating_sub(box_w) / 2,
        y: area.y + area.height.saturating_sub(box_h) / 2,
        width: box_w,
        height: box_h,
    };
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(
        popup,
        buf,
        " Usage & Account Quota · r refresh · Esc close ",
        p,
    );
    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);

    let mut y = popup.y + 2;
    let total_tok = app.total_input_tokens + app.total_output_tokens;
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
    y += 1;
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
    y += 1;

    let ctx_frac = if app.context_size > 0 {
        (app.context_used as f64 / app.context_size as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ctx_bar_w = 20usize;
    let filled = (ctx_frac * ctx_bar_w as f64).round() as usize;
    let bar = format!(
        "{}{}",
        "━".repeat(filled),
        "░".repeat(ctx_bar_w.saturating_sub(filled))
    );
    put_str(
        buf,
        popup.x + 2,
        y,
        &format!(
            "Context Window  [{bar}] {:>3.0}% ({}/{})",
            ctx_frac * 100.0,
            app.context_used,
            app.context_size
        ),
        Style::default().fg(p.fg_secondary).bg(scrim),
        mw,
    );
    y += 2;

    for x in popup.x + 1..popup.x + popup.width.saturating_sub(1) {
        if let Some(c) = buf.cell_mut((x, y - 1)) {
            c.set_char('─')
                .set_style(Style::default().fg(p.divider).bg(scrim));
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
    } else {
        String::new()
    };
    let hdr_title = "Antigravity Account Quota (`agy usage`)";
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
    y += 1;

    let max_y = popup.y + popup.height.saturating_sub(2);
    if app.usage_data.is_none() && app.usage_loading {
        let sp = SPIN[app.spinner_tick % SPIN.len()];
        put_str(
            buf,
            popup.x + 2,
            y,
            &format!("{sp} Fetching account quota from `agy usage --json`..."),
            Style::default().fg(p.warning).bg(scrim),
            mw,
        );
    } else if app.usage_data.is_none()
        && let Some(err) = &app.usage_error
    {
        put_str(
            buf,
            popup.x + 2,
            y,
            &format!("Error: {err}"),
            Style::default().fg(p.error).bg(scrim),
            mw,
        );
    } else if let Some(data) = &app.usage_data {
        for group in &data.groups {
            if y >= max_y {
                break;
            }
            put_str(
                buf,
                popup.x + 2,
                y,
                &group.name,
                Style::default()
                    .fg(p.fg_primary)
                    .bg(scrim)
                    .add_modifier(Modifier::BOLD),
                mw,
            );
            y += 1;
            for b in &group.buckets {
                if y >= max_y {
                    break;
                }
                let pct = (b.remaining_fraction * 100.0).round() as u32;
                let short_name = short_bucket_name(&b.name);
                let reset = format_reset_countdown(&b.reset_time, &b.description);
                let reset_suffix = if reset.is_empty() {
                    String::new()
                } else {
                    format!(" · {reset}")
                };
                let fixed_w = 23 + reset_suffix.chars().count();
                let bw = (mw as usize).saturating_sub(fixed_w).clamp(6, 20);
                let bf = (b.remaining_fraction * bw as f64).round() as usize;
                let bbar = format!("{}{}", "━".repeat(bf), "░".repeat(bw.saturating_sub(bf)));
                let col = if pct <= 20 {
                    p.error
                } else if pct <= 50 {
                    p.warning
                } else {
                    p.success
                };
                let line = format!("  {short_name:<13} [{bbar}] {pct:>3}%{reset_suffix}");
                put_str(
                    buf,
                    popup.x + 2,
                    y,
                    &line,
                    Style::default().fg(col).bg(scrim),
                    mw,
                );
                y += 1;
            }
            y += 1;
        }
    }
}

fn render_settings_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let box_w = area.width.saturating_sub(4).clamp(54, 74);
    let box_h = 26u16.min(area.height.saturating_sub(2));
    let popup = Rect {
        x: area.x + area.width.saturating_sub(box_w) / 2,
        y: area.y + area.height.saturating_sub(box_h) / 2,
        width: box_w,
        height: box_h,
    };
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();

    draw_cinema_modal_box(
        popup,
        buf,
        " Settings · ↑↓ select · ←→ change · Esc close ",
        p,
    );
    let scrim = p.bg_elevated;
    let mw = popup.width.saturating_sub(4);

    let on_off = |b: bool| if b { "on" } else { "off" }.to_string();
    let rows = setting_rows(app);
    let ui = &app.config.ui;
    let items: Vec<(String, String)> = rows
        .iter()
        .map(|row| match row {
            SettingRow::Model => ("Model (Alt+M)".to_string(), app.current_model_label()),
            SettingRow::Agy(i) => {
                let spec = &app.agy_settings.specs[*i];
                (spec.label.clone(), app.agy_settings.display(spec))
            }
            SettingRow::Theme => (
                "xagy theme (Alt+T)".to_string(),
                app.config.theme.display_label(),
            ),
            SettingRow::Glass => (
                "xagy transparent background".to_string(),
                on_off(app.config.theme.glass),
            ),
            SettingRow::DiffStyle => (
                "xagy diff style".to_string(),
                ui.diff_style.label().to_string(),
            ),
            SettingRow::LineNumbers => (
                "xagy code line numbers".to_string(),
                on_off(ui.show_line_numbers),
            ),
            SettingRow::Vim => ("xagy vim mode".to_string(), on_off(ui.vim_mode)),
        })
        .collect();
    let help = match rows[app.settings_selected.min(rows.len() - 1)] {
        SettingRow::Agy(i) => {
            let spec = &app.agy_settings.specs[i];
            let note = if spec.agy_screen_only() && !spec.help.contains("agy") {
                " (agy's own screen)"
            } else {
                ""
            };
            format!("{}{note}", spec.help)
        }
        _ => String::new(),
    };

    let max_rows = popup.height.saturating_sub(6).max(1) as usize;
    let sel = app.settings_selected.min(items.len() - 1);
    let scroll = sel.saturating_sub(max_rows.saturating_sub(1));

    for (vis_i, (abs_i, (label, val))) in items
        .iter()
        .enumerate()
        .skip(scroll)
        .take(max_rows)
        .enumerate()
    {
        let is_sel = abs_i == sel;
        let y = popup.y + 2 + vis_i as u16;
        let arrow = if is_sel { "▸" } else { " " };
        let st_lbl = if is_sel {
            Style::default()
                .fg(p.accent_primary)
                .bg(scrim)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_primary).bg(scrim)
        };
        let st_val = if is_sel {
            Style::default()
                .fg(p.accent_primary)
                .bg(scrim)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_secondary).bg(scrim)
        };
        put_str(
            buf,
            popup.x + 2,
            y,
            &format!("{arrow} {label:<28}"),
            st_lbl,
            31,
        );
        let val_str = if is_sel {
            format!("◂ {val} ▸")
        } else {
            format!("  {val}")
        };
        let vx = popup.x + 34;
        if vx < popup.x + popup.width.saturating_sub(2) {
            put_str(
                buf,
                vx,
                y,
                &val_str,
                st_val,
                (popup.x + popup.width.saturating_sub(2)).saturating_sub(vx),
            );
        }
    }

    put_str(
        buf,
        popup.x + 2,
        popup.y + popup.height.saturating_sub(3),
        &help,
        Style::default().fg(p.fg_secondary).bg(scrim),
        mw,
    );
    put_str(
        buf,
        popup.x + 2,
        popup.y + popup.height.saturating_sub(2),
        "Saved immediately · e edit settings.json · r refresh the list",
        Style::default().fg(p.fg_muted).bg(scrim),
        mw,
    );
}

fn render_info_modal(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let popup = centered_rect(76, 62, area);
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
        .flat_map(|l| wrap_line(l, mw as usize))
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
fn dialog_rect(area: Rect, width: u16, rows: usize) -> Rect {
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
    let send = if c.text.is_some() {
        " · s send as a message"
    } else {
        ""
    };
    put_str(
        buf,
        popup.x + 2,
        popup.y + popup.height.saturating_sub(2),
        &format!("Enter {}{send} · Esc cancel", c.action),
        base.fg(p.accent_primary).add_modifier(Modifier::BOLD),
        inner,
    );
}

fn render_question_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let Some(q) = &app.question else { return };
    let p = &app.palette;
    let base = Style::default().bg(p.bg_elevated);
    let strong = base.fg(p.accent_primary).add_modifier(Modifier::BOLD);
    let inner = 76u16.min(area.width.saturating_sub(2)).saturating_sub(4);
    let wrap = |text: &str, indent: usize| -> Vec<String> {
        text.lines()
            .flat_map(|l| wrap_line(l, (inner as usize).saturating_sub(indent)))
            .collect()
    };

    let mut lines: Vec<(String, Style)> = Vec::new();
    let mut cursor_line = 0;
    let Some(field) = q.field() else {
        // A form without fields only needs a yes or no
        lines.extend(
            wrap(&q.request.message, 0)
                .into_iter()
                .map(|l| (l, base.fg(p.fg_primary))),
        );
        draw_question_box(
            frame,
            area,
            p,
            " agy asks ",
            &lines,
            0,
            "Enter OK · Esc cancel",
        );
        return;
    };
    if q.request.message != "The agent has a question." {
        lines.extend(
            wrap(&q.request.message, 0)
                .into_iter()
                .map(|l| (l, base.fg(p.fg_secondary))),
        );
        lines.push((String::new(), base));
    }
    lines.extend(
        wrap(&field.title, 0)
            .into_iter()
            .map(|l| (l, base.fg(p.fg_primary).add_modifier(Modifier::BOLD))),
    );
    lines.push((String::new(), base));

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
        for (n, part) in wrap(label, 10).into_iter().enumerate() {
            let head = if n == 0 {
                format!("{} {}. {mark}", if here { "▸" } else { " " }, i + 1)
            } else {
                " ".repeat(5 + mark.len())
            };
            lines.push((format!("{head}{part}"), style));
        }
    }
    if field.choices.is_empty() {
        cursor_line = lines.len();
        lines.extend(
            wrap(&typed, 2)
                .into_iter()
                .map(|l| (format!("▸ {l}"), strong)),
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
        let style = if here { strong } else { base.fg(p.fg_muted) };
        for (n, part) in wrap(&text, 12).into_iter().enumerate() {
            let head = match (n, here) {
                (0, true) => "▸ Other: ",
                (0, false) => "  Other: ",
                _ => "         ",
            };
            lines.push((format!("{head}{part}"), style));
        }
    }
    if let Some(problem) = &q.problem {
        lines.push((String::new(), base));
        lines.push((problem.clone(), base.fg(p.error)));
    }
    let total = q.request.fields.len();
    let title = if total > 1 {
        format!(" agy asks · {} of {total} ", q.step + 1)
    } else {
        " agy asks ".to_string()
    };
    let hint = match (field.choices.is_empty(), field.multiple) {
        (true, _) => "Enter answer · Esc skip",
        (_, true) => "↑↓ move · Space select · Enter answer · Esc skip",
        _ => "↑↓ move · Enter answer · Esc skip",
    };
    draw_question_box(frame, area, p, &title, &lines, cursor_line, hint);
}

fn draw_question_box(
    frame: &mut Frame,
    area: Rect,
    p: &ThemePalette,
    title: &str,
    lines: &[(String, Style)],
    cursor_line: usize,
    hint: &str,
) {
    let popup = dialog_rect(area, 76, lines.len() + 2);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, title, p);
    let inner = popup.width.saturating_sub(4);
    let view = popup.height.saturating_sub(5).max(1) as usize;
    let scroll = (cursor_line + 2)
        .saturating_sub(view)
        .min(lines.len().saturating_sub(view));
    for (i, (line, style)) in lines.iter().skip(scroll).take(view).enumerate() {
        put_str(
            buf,
            popup.x + 2,
            popup.y + 2 + i as u16,
            line,
            *style,
            inner,
        );
    }
    put_str(
        buf,
        popup.x + 2,
        popup.y + popup.height.saturating_sub(2),
        hint,
        Style::default().fg(p.fg_muted).bg(p.bg_elevated),
        inner,
    );
}

fn render_theme_picker(frame: &mut Frame, area: Rect, app: &mut AppState) {
    if area.width < 20 || area.height < 10 {
        return;
    }
    let p = app.palette.clone();
    let scrim = p.bg_elevated;
    let box_w = area.width.saturating_sub(4).clamp(64, 86).min(area.width);
    let box_h = 19u16.min(area.height.saturating_sub(2)).max(10);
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

    if avail_h >= 10 {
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

        if div_y > popup.y + 14 {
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
        for (i, &cat) in ThemeCategory::ALL.iter().enumerate() {
            draw_left_cat(buf, &mut left_rects, i, cat, content_top + i as u16);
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
            for (i, &preset) in ThemePreset::ALL.iter().enumerate() {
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
                    "Tip: [←→] switch pane · [g] toggle glass · [Enter] save",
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
    put_foot("Preview: ", Style::default().fg(p.fg_muted).bg(scrim));
    put_foot("██", Style::default().fg(p.accent_primary).bg(scrim));
    put_foot(" accent  ", Style::default().fg(p.fg_secondary).bg(scrim));
    put_foot("██", Style::default().fg(p.accent_secondary).bg(scrim));
    put_foot(
        " secondary  ",
        Style::default().fg(p.fg_secondary).bg(scrim),
    );
    put_foot("██", Style::default().fg(p.success).bg(scrim));
    put_foot(" ok  ", Style::default().fg(p.fg_secondary).bg(scrim));
    put_foot("██", Style::default().fg(p.warning).bg(scrim));
    put_foot(" list  ", Style::default().fg(p.fg_secondary).bg(scrim));
    put_foot("██", Style::default().fg(p.error).bg(scrim));
    put_foot(" err  ", Style::default().fg(p.fg_secondary).bg(scrim));
    let glass_tag = if app.config.theme.glass {
        "[g] Glass: ON"
    } else {
        "[g] Glass: OFF"
    };
    let glass_w = glass_tag.chars().count() as u16;
    if fx + glass_w < max_fx {
        put_str(
            buf,
            max_fx.saturating_sub(glass_w),
            footer_y,
            glass_tag,
            Style::default().fg(p.fg_muted).bg(scrim),
            glass_w,
        );
    }
}
