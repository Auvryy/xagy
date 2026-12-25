use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::app::state::KittyImagePlacement;
use crate::app::{ActiveModal, AppState};
use crate::theme::ThemePalette;
use crate::theme::contrast::lerp_rgb;
use crate::ui::clipboard::{
    OVERFLOW_TILE_PX_H, OVERFLOW_TILE_PX_W, cached_overflow_thumb_png, fit_kitty_cells,
};
use crate::ui::composer::render_halfblock_tile;
use crate::ui::layout::render_sleek_scrollbar;
use crate::ui::welcome::render_welcome;

/// Colour of something breathing between a faint (`level` 0) and the full accent (`level` 1).
pub fn pulse_style(p: &ThemePalette, level: f32) -> Style {
    let style = Style::default().bg(p.bg_base);
    if p.is_ansi {
        // Terminal palettes cannot be blended, so step between two colours
        return style.fg(if level > 0.5 {
            p.accent_primary
        } else {
            p.fg_dim
        });
    }
    let (r, g, b) = lerp_rgb(p.bg_base_rgb, p.accent_primary_rgb, 0.3 + 0.7 * level);
    style.fg(Color::Rgb(r, g, b))
}

/// Smooth 0..1 wave with one beat every 1.4 seconds.
pub fn pulse_level(secs: f32) -> f32 {
    0.5 - 0.5 * (secs * std::f32::consts::TAU / 1.4).cos()
}

/// Pinned under the chat only while agy works, so its absence means agy is done.
fn render_working_line(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let secs = app.working_since.map_or(0.0, |t| t.elapsed().as_secs_f32());
    let level = pulse_level(secs);
    let dot = match level {
        l if l < 0.25 => "·",
        l if l < 0.6 => "•",
        _ => "●",
    };

    let mut spans = vec![Span::styled(
        format!("{dot} "),
        pulse_style(p, level).add_modifier(Modifier::BOLD),
    )];
    // The beat travels through the label from left to right
    spans.extend(app.activity_label().chars().enumerate().map(|(i, ch)| {
        let level = 0.35 + 0.65 * pulse_level(secs - i as f32 * 0.07);
        Span::styled(
            ch.to_string(),
            pulse_style(p, level).add_modifier(Modifier::BOLD),
        )
    }));

    let total = secs as u64;
    let time = if total < 60 {
        format!("{total}s")
    } else {
        format!("{}m {:02}s", total / 60, total % 60)
    };
    let hint = if app.cancelling {
        ""
    } else if app.scrolled_up() {
        " · Ctrl+C to interrupt"
    } else if app.esc_armed() {
        " · Esc again to interrupt"
    } else if app.config.ui.vim_mode {
        " · Esc Esc to interrupt"
    } else {
        " · Esc to interrupt"
    };
    let queued = match app.queued.len() {
        0 => String::new(),
        n => format!(" · {n} queued"),
    };
    spans.push(Span::styled(
        format!("  {time}{hint}{queued}"),
        Style::default().fg(p.fg_muted).bg(p.bg_base),
    ));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

pub fn render_conversation(frame: &mut Frame, mut area: Rect, app: &mut AppState) {
    if app.turns.is_empty() {
        app.conv_max_scroll = 0;
        app.conv_scroll = 0;
        app.refresh_activity();
        let days = &app.activity.days;
        render_welcome(
            area,
            frame.buffer_mut(),
            &app.config.keys,
            days,
            &app.palette,
            app.connecting,
            app.spinner_tick,
        );
        return;
    }

    if app.streaming && area.height >= 5 {
        area.height -= 2; // blank row + working line
        let line = Rect {
            x: area.x + 2,
            y: area.y + area.height + 1,
            width: area.width.saturating_sub(4),
            height: 1,
        };
        render_working_line(frame, line, app);
    }

    // Generous horizontal breathing room (2 cols left, 2 cols right)
    let inner = Rect {
        x: area.x.saturating_add(2),
        y: area.y,
        width: area.width.saturating_sub(4).max(16),
        height: area.height,
    };

    let render_w = (inner.width as usize).min(98);
    app.update_transcript(render_w);

    let total_lines = app.transcript.len();
    let view_h = inner.height as usize;
    let max_scroll = total_lines.saturating_sub(view_h);
    app.conv_max_scroll = max_scroll;

    // Text does not move away while the mouse selects it
    let selecting = app.selection.is_some_and(|s| s.active);
    if app.conv_follow_tail && !selecting {
        app.conv_scroll = max_scroll;
    } else {
        app.conv_scroll = app.conv_scroll.min(max_scroll);
    }

    let rows = app.transcript.visible(app.conv_scroll, view_h);
    for (y, row) in (inner.y..).zip(&rows) {
        app.copy_rows.insert(y, (inner.x + row.gutter, row.join));
    }
    if app.modal == ActiveModal::None && !app.diff_inspector_open {
        for (row_idx, row) in rows.iter().enumerate() {
            let y = inner.y + row_idx as u16;
            for link in &row.links {
                let x = inner.x.saturating_add(link.col_start);
                if x < inner.right() {
                    let w = link
                        .col_end
                        .saturating_sub(link.col_start)
                        .min(inner.right().saturating_sub(x));
                    if w > 0 {
                        app.link_rects
                            .push((link.url.clone(), Rect::new(x, y, w, 1)));
                    }
                }
            }
        }
        for (line_start, cb) in app.transcript.code_blocks() {
            if line_start >= app.conv_scroll && line_start < app.conv_scroll + view_h {
                let row_idx = line_start - app.conv_scroll;
                let y = inner.y + row_idx as u16;
                if let Some(row) = rows.get(row_idx)
                    && row.line.spans.len() >= 3
                {
                    let prefix_w =
                        row.line.spans[0].width() as u16 + row.line.spans[1].width() as u16;
                    let badge_w = row.line.spans[2].width() as u16;
                    let x = inner.x.saturating_add(prefix_w);
                    let w = badge_w.min(inner.right().saturating_sub(x));
                    if w > 0 {
                        app.code_copy_rects.push((cb.index, Rect::new(x, y, w, 1)));
                    }
                }
            }
        }
    }
    let lines: Vec<Line> = rows.into_iter().map(|r| r.line).collect();
    let para = Paragraph::new(lines).style(Style::default().bg(app.palette.bg_base));

    frame.render_widget(para, inner);

    // Render attached images inside scroll-safe conversation slots
    app.chat_image_preview_rects.clear();
    app.chat_image_nav_rects.clear();
    if app.modal == ActiveModal::None && !app.diff_inspector_open {
        for (line_idx, nav) in app.transcript.image_navs() {
            if line_idx >= app.conv_scroll && line_idx < app.conv_scroll + view_h {
                let y = inner.y + (line_idx - app.conv_scroll) as u16;
                let px = inner.x + 2 + nav.prev_col;
                if nav.can_prev && px + nav.prev_width <= inner.right() {
                    app.chat_image_nav_rects.push((
                        nav.turn_idx,
                        -1,
                        nav.max_offset,
                        Rect::new(px, y, nav.prev_width, 1),
                    ));
                }
                let nx = inner.x + 2 + nav.next_col;
                if nav.can_next && nx + nav.next_width <= inner.right() {
                    app.chat_image_nav_rects.push((
                        nav.turn_idx,
                        1,
                        nav.max_offset,
                        Rect::new(nx, y, nav.next_width, 1),
                    ));
                }
            }
        }
        let bg = app.palette.bg_base;
        for (line_start, slot) in app.transcript.images() {
            if line_start >= app.conv_scroll
                && line_start + slot.line_height <= app.conv_scroll + view_h
            {
                let x = inner.x + 2 + slot.col_offset;
                let y = inner.y + (line_start - app.conv_scroll) as u16;
                let w = slot.col_width.min(inner.right().saturating_sub(x));
                let slot_rect = Rect {
                    x,
                    y,
                    width: w,
                    height: slot.line_height as u16,
                };
                if slot_rect.width >= 4 && slot_rect.height >= 2 {
                    if app.kitty_graphics {
                        let buf = frame.buffer_mut();
                        for ry in slot_rect.y..slot_rect.y + slot_rect.height {
                            for rx in slot_rect.x..slot_rect.x + slot_rect.width {
                                if let Some(c) = buf.cell_mut((rx, ry)) {
                                    c.set_char(' ').set_style(Style::default().bg(bg));
                                }
                            }
                        }
                        let (png_base64, fit) = if slot.overflow_more > 0 {
                            (
                                cached_overflow_thumb_png(
                                    &mut app.overflow_thumb_cache,
                                    slot.image_id,
                                    &slot.png_base64,
                                    slot.overflow_more,
                                ),
                                fit_kitty_cells(OVERFLOW_TILE_PX_W, OVERFLOW_TILE_PX_H, slot_rect),
                            )
                        } else {
                            (
                                slot.png_base64.clone(),
                                fit_kitty_cells(slot.width, slot.height, slot_rect),
                            )
                        };
                        app.kitty_placements.push(KittyImagePlacement {
                            id: 20_000 + slot.image_id as u32,
                            rect: fit,
                            png_base64,
                            badge: slot.overflow_more,
                        });
                    } else {
                        render_halfblock_tile(
                            frame.buffer_mut(),
                            slot_rect,
                            &slot.thumb_rgb,
                            slot.overflow_more,
                            &app.palette,
                        );
                    }
                    let hit_rect = if line_start > app.conv_scroll {
                        Rect {
                            y: slot_rect.y - 1,
                            height: slot_rect.height + 1,
                            ..slot_rect
                        }
                    } else {
                        slot_rect
                    };
                    app.chat_image_preview_rects
                        .push((slot.turn_idx, slot.img_idx, hit_rect));
                }
            }
        }
    }

    if app.scrolled_up() {
        let label = " Jump to bottom (Esc) ↓ ";
        let w = label.chars().count() as u16;
        if inner.width >= w && inner.height >= 3 {
            let rect = Rect {
                x: inner.x + (inner.width - w) / 2,
                y: inner.y + inner.height - 1,
                width: w,
                height: 1,
            };
            let style = Style::default()
                .fg(app.palette.fg_primary)
                .bg(app.palette.bg_elevated)
                .add_modifier(Modifier::BOLD);
            frame.render_widget(Clear, rect);
            frame.render_widget(Paragraph::new(label).style(style), rect);
            app.jump_rect = Some(rect);
            crate::ui::links::subtract_overlay(&mut app.link_rects, rect);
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
