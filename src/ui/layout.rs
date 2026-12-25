use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap};

use crate::app::{AppState, Focus, status_script};
use crate::theme::ThemePalette;
use crate::ui::composer::{composer_height, render_composer};
use crate::ui::conversation::render_conversation;
use crate::ui::diff_inspector::render_diff_inspector;
use crate::ui::header::render_header;
use crate::ui::modals::render_modal;
use crate::ui::sidebar::render_sidebar;
use crate::ui::welcome::render_welcome;

/// Narrower terminals show the chat only.
pub const SIDEBAR_MIN_WIDTH: u16 = 96;

/// Columns and rows that the dialogs need.
const MIN_SIZE: (u16, u16) = (24, 8);

pub fn draw(frame: &mut Frame, app: &mut AppState) {
    let area = frame.area();
    app.kitty_placements.clear();
    app.preview_modal_rect = None;
    app.preview_remove_rect = None;
    app.preview_close_rect = None;
    app.preview_prev_rects.clear();
    app.preview_next_rects.clear();
    app.preview_index_rects.clear();
    app.session_modal_rect = None;
    app.session_rows_rect = None;
    app.key_buttons.clear();
    app.copy_rows.clear();
    app.copy_panes.clear();
    app.refresh_branch();
    status_script::refresh(app);
    app.jump_rect = None;
    app.tab_chip_rect = None;
    app.code_copy_rects.clear();
    app.link_rects.clear();

    // Fill base background (Color::Reset in glass mode, dark slate in solid mode)
    fill_bg(area, frame.buffer_mut(), app.palette.bg_base);

    if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
        // Nothing can be clicked or selected now
        app.main_pane_rect = Rect::default();
        app.composer_rect = Rect::default();
        app.sidebar_rect = None;
        let text = Paragraph::new("Make this window larger").wrap(Wrap { trim: true });
        frame.render_widget(
            text.style(Style::default().fg(app.palette.fg_primary)),
            area,
        );
        return;
    }

    if app.connecting {
        // Full-screen loading view: hide sidebar and composer until startup finishes.
        // `app.sidebar_open` is untouched so the sidebar reopens automatically afterward.
        app.main_pane_rect = area;
        app.composer_rect = Rect::default();
        app.sidebar_rect = None;
        render_welcome(
            area,
            frame.buffer_mut(),
            &app.config.keys,
            &app.activity.days,
            &app.palette,
            true,
            app.spinner_tick,
        );
        app.screen.clone_from(frame.buffer_mut());
        return;
    }

    let comp_h = composer_height(app, area.width).min(area.height.saturating_sub(6));
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),      // Minimal header
            Constraint::Length(1),      // Top hairline
            Constraint::Min(6),         // Main + optional sidebar
            Constraint::Length(comp_h), // Hairline + composer + bottom legend
        ])
        .split(area);

    render_header(frame, root[0], app);

    let show_sidebar = app.sidebar_open && root[2].width >= SIDEBAR_MIN_WIDTH;
    let sidebar_x = if show_sidebar {
        let sb_pct = app.config.ui.sidebar_width_percent.clamp(24, 40);
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(100 - sb_pct),
                Constraint::Length(1),
                Constraint::Percentage(sb_pct),
            ])
            .split(root[2]);

        if app.diff_inspector_open {
            render_diff_inspector(frame, body[0], app);
        } else {
            render_conversation(frame, body[0], app);
        }

        draw_vline(
            body[1],
            frame.buffer_mut(),
            app.palette.divider,
            app.palette.bg_base,
        );
        render_sidebar(frame, body[2], app);
        app.main_pane_rect = body[0];
        app.sidebar_rect = Some(body[2]);
        Some(body[1].x)
    } else {
        if app.diff_inspector_open {
            render_diff_inspector(frame, root[2], app);
        } else {
            render_conversation(frame, root[2], app);
        }
        app.main_pane_rect = root[2];
        app.sidebar_rect = None;
        if !app.sidebar_open && root[2].width >= SIDEBAR_MIN_WIDTH {
            app.tab_chip_rect = render_tab_chip(root[2], frame.buffer_mut(), &app.palette);
            if let Some(chip) = app.tab_chip_rect {
                crate::ui::links::subtract_overlay(&mut app.link_rects, chip);
            }
        }
        None
    };

    app.composer_rect = root[3];

    draw_hline(
        root[1],
        frame.buffer_mut(),
        app.palette.divider,
        app.palette.bg_base,
        sidebar_x.map(|x| (x, '┬')),
    );

    let comp_line_col = if app.focus == Focus::Composer {
        app.palette.border_focus
    } else {
        app.palette.divider
    };
    render_composer(frame, root[3], app, comp_line_col, sidebar_x);

    render_modal(frame, area, app);

    // For selecting text with the mouse
    app.screen.clone_from(frame.buffer_mut());
    if let Some(sel) = app.selection {
        for y in 0..area.height {
            let Some((from, to)) = app.selected_columns(&sel, y) else {
                continue;
            };
            for x in from..=to {
                let cell = &mut frame.buffer_mut()[(x, y)];
                cell.set_style(cell.style().add_modifier(Modifier::REVERSED));
            }
        }
    }
}

fn fill_bg(area: Rect, buf: &mut Buffer, bg: Color) {
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ').set_style(Style::default().bg(bg));
            }
        }
    }
}

/// Draw lines from `scroll` on. Only what is visible is drawn, however long the list is.
pub fn draw_lines(frame: &mut Frame, area: Rect, lines: Vec<Line>, scroll: usize, bg: Color) {
    let rows = lines.into_iter().skip(scroll).take(area.height as usize);
    let text: Vec<Line> = rows.collect();
    frame.render_widget(Paragraph::new(text).style(Style::default().bg(bg)), area);
}

pub fn draw_hline(
    area: Rect,
    buf: &mut Buffer,
    fg: Color,
    bg: Color,
    junction: Option<(u16, char)>,
) {
    if area.height == 0 {
        return;
    }
    let y = area.y;
    for x in area.x..area.x + area.width {
        let ch = match junction {
            Some((jx, jch)) if x == jx => jch,
            _ => '─',
        };
        if let Some(c) = buf.cell_mut((x, y)) {
            c.set_char(ch).set_style(Style::default().fg(fg).bg(bg));
        }
    }
}

fn draw_vline(area: Rect, buf: &mut Buffer, fg: Color, bg: Color) {
    if area.width == 0 {
        return;
    }
    let x = area.x;
    for y in area.y..area.y + area.height {
        if let Some(c) = buf.cell_mut((x, y)) {
            c.set_char('│').set_style(Style::default().fg(fg).bg(bg));
        }
    }
}

/// Adjust a viewport scroll offset so `selected` stays cleanly inside `[scroll, scroll + view_len)`.
pub fn adjust_scroll(scroll: &mut usize, selected: usize, view_len: usize) {
    if view_len == 0 {
        *scroll = 0;
        return;
    }
    if selected < *scroll {
        *scroll = selected;
    } else if selected >= *scroll + view_len {
        *scroll = selected + 1 - view_len;
    }
}

/// Render a sleek proportional scrollbar whose thumb reaches 0% at `scroll == 0`
/// and 100% at `scroll == total_items - view_len`.
pub fn render_sleek_scrollbar(
    frame: &mut Frame,
    area: Rect,
    total_items: usize,
    view_len: usize,
    scroll_pos: usize,
    palette: &ThemePalette,
) {
    if total_items <= view_len || area.height < 2 || area.width == 0 {
        return;
    }
    let max_scroll = total_items.saturating_sub(view_len);
    let clamped = scroll_pos.min(max_scroll);
    let mut state = ScrollbarState::new(max_scroll.saturating_add(1))
        .viewport_content_length(view_len)
        .position(clamped);

    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(Some("│"))
        .thumb_symbol("┃")
        .track_style(Style::default().fg(palette.divider).bg(palette.bg_base))
        .thumb_style(
            Style::default()
                .fg(palette.accent_primary)
                .bg(palette.bg_base),
        );

    frame.render_stateful_widget(scrollbar, area, &mut state);
}

/// A handle at the right edge: the side panels are there, and Tab or a click opens them.
fn render_tab_chip(area: Rect, buf: &mut Buffer, p: &ThemePalette) -> Option<Rect> {
    let rows = ["╭─", "│T", "│a", "│b", "╰─"];
    let height = rows.len() as u16;
    if area.height < height {
        return None;
    }
    let chip = Rect {
        x: area.right() - 2,
        y: area.y + (area.height - height) / 2,
        width: 2,
        height,
    };
    let style = Style::default().fg(p.accent_primary).bg(p.bg_base);
    for (y, row) in (chip.y..).zip(rows) {
        buf.set_string(chip.x, y, row, style);
    }
    Some(chip)
}
