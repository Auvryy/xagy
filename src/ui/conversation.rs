use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{
    Block, BorderType, Borders, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
};

use crate::app::{AppState, Focus};

pub fn render_conversation(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let inner_w = area.width.saturating_sub(3) as usize;
    app.rebuild_conversation_cache(inner_w);

    let p = &app.palette;
    let total_lines = app.rendered_lines.len();
    let view_h = area.height.saturating_sub(2) as usize;
    let max_scroll = total_lines.saturating_sub(view_h);

    if app.conv_follow_tail {
        app.conv_scroll = max_scroll;
    } else {
        app.conv_scroll = app.conv_scroll.min(max_scroll);
    }

    let border_col = if app.focus == Focus::Conversation {
        p.border_focus
    } else {
        p.border
    };

    let title = if app.streaming {
        " Conversation (streaming) "
    } else {
        " Conversation "
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(p.bg_base));

    let para = Paragraph::new(app.rendered_lines.clone())
        .block(block)
        .scroll((app.conv_scroll as u16, 0));

    frame.render_widget(para, area);

    if total_lines > view_h {
        let mut sb_state = ScrollbarState::new(total_lines).position(app.conv_scroll);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .style(Style::default().fg(p.fg_dim));
        frame.render_stateful_widget(scrollbar, area, &mut sb_state);
    }
}
