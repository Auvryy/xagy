use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Style};

use crate::app::{ActiveModal, AppState, Focus};
use crate::ui::composer::{composer_height, render_composer};
use crate::ui::conversation::render_conversation;
use crate::ui::diff_inspector::render_diff_inspector;
use crate::ui::header::render_header;
use crate::ui::modals::render_modal;
use crate::ui::sidebar::render_sidebar;
use crate::visualizer::render_gargantua_full;

pub fn draw(frame: &mut Frame, app: &mut AppState) {
    let area = frame.area();
    if app.modal == ActiveModal::VisualizerFull {
        render_gargantua_full(area, frame.buffer_mut(), &app.visualizer, &app.palette);
        return;
    }

    // Fill base background (Color::Reset in glass mode, pitch-black void in solid mode)
    fill_bg(area, frame.buffer_mut(), app.palette.bg_base);

    let comp_h = composer_height(app).min(area.height.saturating_sub(6));
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),      // Floating micro-header
            Constraint::Length(1),      // Top hairline
            Constraint::Min(6),         // Main + optional sidebar
            Constraint::Length(comp_h), // Hairline + composer + micro legend
        ])
        .split(area);

    render_header(frame, root[0], app);

    let show_sidebar = app.sidebar_open && root[2].width >= 96;
    let sidebar_x = if show_sidebar {
        let sb_pct = app.config.ui.sidebar_width_percent.clamp(24, 42);
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(100 - sb_pct),
                Constraint::Length(1), // Razor-thin vertical divider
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
        Some(body[1].x)
    } else {
        if app.diff_inspector_open {
            render_diff_inspector(frame, root[2], app);
        } else {
            render_conversation(frame, root[2], app);
        }
        None
    };

    // Top hairline with clean '┬' junction where the sidebar meets it
    draw_hline(
        root[1],
        frame.buffer_mut(),
        app.palette.divider,
        app.palette.bg_base,
        sidebar_x.map(|x| (x, '┬')),
    );

    // Bottom composer (draws its own top hairline with '┴' junction)
    let comp_line_col = if app.focus == Focus::Composer && app.modal == ActiveModal::None {
        app.palette.border_focus
    } else {
        app.palette.divider
    };
    render_composer(frame, root[3], app, comp_line_col, sidebar_x);

    render_modal(frame, area, app);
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
