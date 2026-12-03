use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};

use crate::app::AppState;
use crate::visualizer::render_gargantua_hero;

pub fn render_conversation(frame: &mut Frame, area: Rect, app: &mut AppState) {
    if app.turns.is_empty() {
        let model = app.current_model_label();
        let mode = app.current_mode_label();
        render_gargantua_hero(
            area,
            frame.buffer_mut(),
            &app.visualizer,
            &app.palette,
            &app.agent_name,
            &model,
            &mode,
        );
        return;
    }

    // Generous horizontal breathing room (2 cols left, 2 cols right)
    let inner = Rect {
        x: area.x.saturating_add(2),
        y: area.y,
        width: area.width.saturating_sub(4).max(16),
        height: area.height,
    };

    let render_w = (inner.width as usize).min(98);
    app.rebuild_conversation_cache(render_w);

    let p = &app.palette;
    let total_lines = app.rendered_lines.len();
    let view_h = inner.height as usize;
    let max_scroll = total_lines.saturating_sub(view_h);

    if app.conv_follow_tail {
        app.conv_scroll = max_scroll;
    } else {
        app.conv_scroll = app.conv_scroll.min(max_scroll);
    }

    let para = Paragraph::new(app.rendered_lines.clone())
        .style(Style::default().bg(p.bg_base))
        .scroll((app.conv_scroll as u16, 0));

    frame.render_widget(para, inner);

    if total_lines > view_h {
        let mut sb_state = ScrollbarState::new(total_lines).position(app.conv_scroll);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .style(Style::default().fg(p.fg_dim));
        frame.render_stateful_widget(scrollbar, area, &mut sb_state);
    }
}
