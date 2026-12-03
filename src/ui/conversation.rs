use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use crate::app::state::KittyImagePlacement;
use crate::app::{ActiveModal, AppState};
use crate::ui::clipboard::fit_kitty_cells;
use crate::ui::composer::render_halfblock_pixels;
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
        .style(Style::default().bg(app.palette.bg_base))
        .scroll((app.conv_scroll as u16, 0));

    frame.render_widget(para, inner);

    // Render attached images inside scroll-safe conversation slots
    if app.modal == ActiveModal::None && !app.diff_inspector_open {
        for slot in &app.conv_image_slots {
            if slot.line_start >= app.conv_scroll
                && slot.line_start + slot.line_height <= app.conv_scroll + view_h
            {
                let y = inner.y + (slot.line_start - app.conv_scroll) as u16;
                let slot_w = inner.width.saturating_sub(4).min(28);
                let slot_rect = Rect {
                    x: inner.x + 2,
                    y,
                    width: slot_w,
                    height: slot.line_height as u16,
                };
                if slot_rect.width >= 4 && slot_rect.height >= 2 {
                    if app.kitty_graphics {
                        let fit = fit_kitty_cells(slot.width, slot.height, slot_rect);
                        app.kitty_placements.push(KittyImagePlacement {
                            id: 20_000 + slot.image_id as u32,
                            rect: fit,
                            png_base64: slot.png_base64.clone(),
                        });
                    } else {
                        render_halfblock_pixels(frame.buffer_mut(), slot_rect, &slot.thumb_rgb);
                    }
                }
            }
        }
    }

    if total_lines > view_h {
        let sb_area = Rect {
            x: area.x + area.width.saturating_sub(1),
            y: area.y,
            width: 1,
            height: area.height,
        };
        render_sleek_scrollbar(
            frame,
            sb_area,
            total_lines,
            view_h,
            app.conv_scroll,
            &app.palette,
        );
    }
}
