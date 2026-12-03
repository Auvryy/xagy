use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use crate::app::AppState;
use crate::ui::layout::render_sleek_scrollbar;
use crate::visualizer::render_welcome_canvas;

pub fn render_conversation(frame: &mut Frame, area: Rect, app: &mut AppState) {
    if app.turns.is_empty() {
        app.conv_max_scroll = 0;
        app.conv_scroll = 0;
        render_welcome_canvas(area, frame.buffer_mut(), &app.visualizer, &app.palette);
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
    app.conv_max_scroll = max_scroll;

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
        let sb_area = Rect {
            x: area.x + area.width.saturating_sub(1),
            y: area.y,
            width: 1,
            height: area.height,
        };
        render_sleek_scrollbar(frame, sb_area, total_lines, view_h, app.conv_scroll, p);
    }
}
