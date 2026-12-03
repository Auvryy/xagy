use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};

use crate::app::{ActiveModal, AppState};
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

    let comp_h = composer_height(app).min(area.height.saturating_sub(4));
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(6),
            Constraint::Length(comp_h),
        ])
        .split(area);

    render_header(frame, root[0], app);

    let show_sidebar = app.sidebar_open && root[1].width >= 96;
    if show_sidebar {
        let sb_pct = app.config.ui.sidebar_width_percent.clamp(22, 45);
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(100 - sb_pct),
                Constraint::Percentage(sb_pct),
            ])
            .split(root[1]);

        if app.diff_inspector_open {
            render_diff_inspector(frame, body[0], app);
        } else {
            render_conversation(frame, body[0], app);
        }
        render_sidebar(frame, body[1], app);
    } else if app.diff_inspector_open {
        render_diff_inspector(frame, root[1], app);
    } else {
        render_conversation(frame, root[1], app);
    }

    render_composer(frame, root[2], app);
    render_modal(frame, area, app);
}
