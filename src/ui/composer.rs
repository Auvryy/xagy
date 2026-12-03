use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use unicode_width::UnicodeWidthChar;

use crate::app::files::fuzzy_filter;
use crate::app::state::KittyImagePlacement;
use crate::app::{ActiveModal, AppState, Focus};
use crate::ui::clipboard::fit_kitty_cells;
use crate::ui::layout::draw_hline;

pub fn render_halfblock_pixels(
    buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    pixels: &[Vec<(u8, u8, u8)>],
) {
    let pair_rows = pixels.len() / 2;
    for ry in 0..pair_rows.min(area.height as usize) {
        let top = &pixels[ry * 2];
        let bot = &pixels[ry * 2 + 1];
        let cols = top.len().min(bot.len()).min(area.width as usize);
        for cx in 0..cols {
            let (tr, tg, tb) = top[cx];
            let (br, bgc, bb) = bot[cx];
            if let Some(c) = buf.cell_mut((area.x + cx as u16, area.y + ry as u16)) {
                c.set_char('▀').set_style(
                    Style::default()
                        .fg(Color::Rgb(tr, tg, tb))
                        .bg(Color::Rgb(br, bgc, bb)),
                );
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedLine {
    pub is_prompt_start: bool,
    pub text: String,
}

pub fn wrap_composer(
    lines: &[String],
    cursor_row: usize,
    cursor_col: usize,
    content_w: usize,
) -> (Vec<WrappedLine>, usize, usize) {
    let content_w = content_w.max(1);
    let mut visual: Vec<WrappedLine> = Vec::new();
    let mut cur_vis_row = 0usize;
    let mut cur_vis_col = 0usize;

    for (row_idx, line) in lines.iter().enumerate() {
        let mut buf = String::new();
        let mut buf_w = 0usize;
        let mut is_first_wrap = true;

        for (char_idx, ch) in line.chars().enumerate() {
            let ch_w = UnicodeWidthChar::width(ch).unwrap_or(0);
            if buf_w + ch_w > content_w && !buf.is_empty() {
                visual.push(WrappedLine {
                    is_prompt_start: row_idx == 0 && is_first_wrap,
                    text: std::mem::take(&mut buf),
                });
                buf_w = 0;
                is_first_wrap = false;
            }
            if row_idx == cursor_row && char_idx == cursor_col {
                cur_vis_row = visual.len();
                cur_vis_col = buf_w;
            }
            buf.push(ch);
            buf_w += ch_w;
        }

        if row_idx == cursor_row && cursor_col >= line.chars().count() {
            cur_vis_row = visual.len();
            cur_vis_col = buf_w;
        }

        visual.push(WrappedLine {
            is_prompt_start: row_idx == 0 && is_first_wrap,
            text: buf,
        });
    }

    if visual.is_empty() {
        visual.push(WrappedLine {
            is_prompt_start: true,
            text: String::new(),
        });
    }

    (visual, cur_vis_row, cur_vis_col)
}

pub fn composer_height(app: &AppState, area_width: u16) -> u16 {
    let input_w = area_width.saturating_sub(4).max(10);
    let content_w = input_w.saturating_sub(3).max(6) as usize;
    let (visual, _, _) = wrap_composer(
        &app.composer.lines,
        app.composer.row,
        app.composer.col,
        content_w,
    );
    let lines = visual.len().clamp(1, 6) as u16;
    let attach_h = if app.composer.images.is_empty() { 0 } else { 5 };
    lines + 3 + attach_h // 1 top hairline + optional attachments + N input lines + 1 bottom hairline + 1 hint line
}

pub fn render_composer(
    frame: &mut Frame,
    area: Rect,
    app: &mut AppState,
    line_col: Color,
    sidebar_x: Option<u16>,
) {
    app.image_remove_rects.clear();
    app.image_preview_rects.clear();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Top hairline
            Constraint::Min(1),    // Attachments (optional) + transparent prompt lines
            Constraint::Length(1), // Bottom hairline separating input from key legend
            Constraint::Length(1), // Minimalist key legend
        ])
        .split(area);

    let p = app.palette.clone();
    let bg = p.bg_base;
    let is_focused = app.focus == Focus::Composer && app.modal == ActiveModal::None;

    draw_hline(
        chunks[0],
        frame.buffer_mut(),
        line_col,
        bg,
        sidebar_x.map(|x| (x, '┴')),
    );

    let has_images = !app.composer.images.is_empty() && chunks[1].height >= 6;
    let text_chunk = if has_images {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(5), Constraint::Min(1)])
            .split(chunks[1]);
        render_attachment_strip(frame, split[0], app);
        split[1]
    } else {
        chunks[1]
    };

    let input_area = Rect {
        x: text_chunk.x.saturating_add(2),
        y: text_chunk.y,
        width: text_chunk.width.saturating_sub(4).max(10),
        height: text_chunk.height,
    };

    let content_w = input_area.width.saturating_sub(3).max(6) as usize;
    let max_visible = input_area.height.max(1) as usize;
    let (visual_lines, cur_vis_row, cur_vis_col) = wrap_composer(
        &app.composer.lines,
        app.composer.row,
        app.composer.col,
        content_w,
    );
    let scroll_y = if cur_vis_row >= max_visible {
        cur_vis_row - max_visible + 1
    } else {
        0
    };

    let display_lines: Vec<Line<'static>> =
        if !app.composer.has_text() && app.composer.images.is_empty() && !is_focused {
            vec![Line::from(vec![
                Span::styled("› ", Style::default().fg(p.fg_dim).bg(bg)),
                Span::styled(
                    "Press i to compose...",
                    Style::default().fg(p.fg_dim).bg(bg),
                ),
            ])]
        } else {
            visual_lines
                .iter()
                .skip(scroll_y)
                .take(max_visible)
                .map(|vl| {
                    let prefix = if vl.is_prompt_start {
                        if is_focused { "▸ " } else { "› " }
                    } else {
                        "  "
                    };
                    Line::from(vec![
                        Span::styled(
                            prefix.to_string(),
                            Style::default()
                                .fg(if is_focused {
                                    p.accent_primary
                                } else {
                                    p.fg_dim
                                })
                                .bg(bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(vl.text.clone(), Style::default().fg(p.fg_primary).bg(bg)),
                    ])
                })
                .collect()
        };

    frame.render_widget(
        Paragraph::new(display_lines).style(Style::default().bg(bg)),
        input_area,
    );

    if is_focused {
        let vis_y = cur_vis_row.saturating_sub(scroll_y) as u16;
        let x = input_area.x + 2 + cur_vis_col as u16;
        let y = input_area.y + vis_y;
        if x < input_area.x + input_area.width && y < input_area.y + input_area.height {
            frame.set_cursor_position((x, y));
        }
    }

    let tok_prefix = if app.total_input_tokens > 0 || app.total_output_tokens > 0 {
        format!(
            "{} in · {} out  ·  ",
            app.total_input_tokens, app.total_output_tokens
        )
    } else {
        String::new()
    };
    draw_hline(chunks[2], frame.buffer_mut(), p.divider, bg, None);
    let legend = format!(
        "  {tok_prefix}Enter send · S-Enter newline · Ctrl+V img · C-S-V paste · /usage · /settings · Tab inspector · ? help"
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            legend,
            Style::default().fg(p.fg_dim).bg(bg),
        )))
        .style(Style::default().bg(bg)),
        chunks[3],
    );

    // Floating @file or /command autocomplete popup
    if app.composer.file_popup.active {
        let matches = fuzzy_filter(&app.composer.file_popup.query, &app.workspace_files, 8);
        if !matches.is_empty() {
            let h = (matches.len() as u16 + 2).min(10);
            let popup_area = Rect {
                x: input_area.x,
                y: chunks[0].y.saturating_sub(h),
                width: input_area.width.min(68),
                height: h,
            };
            render_floating_popup(
                frame,
                popup_area,
                &format!(" @file · {} ", app.composer.file_popup.query),
                matches
                    .iter()
                    .enumerate()
                    .map(|(i, path)| {
                        let sel = i == app.composer.file_popup.selected;
                        (sel, format!(" {path}"))
                    })
                    .collect(),
                &p,
            );
        }
    } else if app.composer.cmd_popup.active {
        let matches = app.filtered_slash_commands();
        if !matches.is_empty() {
            let h = (matches.len() as u16 + 2).min(10);
            let popup_area = Rect {
                x: input_area.x,
                y: chunks[0].y.saturating_sub(h),
                width: input_area.width.min(72),
                height: h,
            };
            render_floating_popup(
                frame,
                popup_area,
                &format!(" /command · {} ", app.composer.cmd_popup.query),
                matches
                    .iter()
                    .enumerate()
                    .map(|(i, cmd)| {
                        let sel = i == app.composer.cmd_popup.selected;
                        (sel, format!(" /{:<12} {}", cmd.name, cmd.description))
                    })
                    .collect(),
                &p,
            );
        }
    }
}

fn render_attachment_strip(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = app.palette.clone();
    let bg = p.bg_base;
    let buf = frame.buffer_mut();

    let hdr = format!(
        "Attachments ({}) · Ctrl+V add · Alt+P zoom · Alt+X remove · click [×] to remove",
        app.composer.images.len()
    );
    let hdr_w = area.width.saturating_sub(4);
    for (i, ch) in hdr.chars().take(hdr_w as usize).enumerate() {
        if let Some(c) = buf.cell_mut((area.x + 2 + i as u16, area.y)) {
            c.set_char(ch)
                .set_style(Style::default().fg(p.fg_muted).bg(bg));
        }
    }

    let card_y = area.y + 1;
    let mut cur_x = area.x + 2;
    let right_edge = area.x + area.width.saturating_sub(2);
    let mut remove_rects = Vec::new();
    let mut preview_rects = Vec::new();
    let mut kitty_out = Vec::new();
    let use_kitty = app.kitty_graphics && app.modal == ActiveModal::None;

    for (idx, img) in app.composer.images.iter().enumerate() {
        let thumb_w = if use_kitty {
            16u16
        } else {
            img.thumb_rgb.first().map_or(8, |r| r.len()).clamp(4, 16) as u16
        };
        let info_w = 15u16;
        if cur_x + thumb_w + 1 + info_w > right_edge {
            break;
        }

        let thumb_rect = Rect {
            x: cur_x,
            y: card_y,
            width: thumb_w,
            height: 4,
        };
        if use_kitty {
            for ry in thumb_rect.y..thumb_rect.y + thumb_rect.height {
                for rx in thumb_rect.x..thumb_rect.x + thumb_rect.width {
                    if let Some(c) = buf.cell_mut((rx, ry)) {
                        c.set_char(' ').set_style(Style::default().bg(bg));
                    }
                }
            }
            let fit = fit_kitty_cells(img.width, img.height, thumb_rect);
            kitty_out.push(KittyImagePlacement {
                id: img.id as u32,
                rect: fit,
                png_base64: img.thumb_png_base64.clone(),
            });
        } else {
            render_halfblock_pixels(buf, thumb_rect, &img.thumb_rgb);
        }
        preview_rects.push((idx, thumb_rect));

        let info_x = cur_x + thumb_w + 1;
        let id_str = format!("Img #{}", img.id);
        for (i, ch) in id_str.chars().enumerate() {
            if let Some(c) = buf.cell_mut((info_x + i as u16, card_y)) {
                c.set_char(ch).set_style(
                    Style::default()
                        .fg(p.fg_primary)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                );
            }
        }
        let x_btn_x = info_x + id_str.chars().count() as u16 + 1;
        if x_btn_x + 3 <= right_edge {
            for (i, ch) in "[×]".chars().enumerate() {
                if let Some(c) = buf.cell_mut((x_btn_x + i as u16, card_y)) {
                    c.set_char(ch).set_style(
                        Style::default()
                            .fg(p.error)
                            .bg(bg)
                            .add_modifier(Modifier::BOLD),
                    );
                }
            }
            remove_rects.push((
                img.id,
                Rect {
                    x: x_btn_x,
                    y: card_y,
                    width: 3,
                    height: 1,
                },
            ));
        }

        let dim_str = format!("{}×{}", img.width, img.height);
        for (i, ch) in dim_str.chars().take(info_w as usize).enumerate() {
            if let Some(c) = buf.cell_mut((info_x + i as u16, card_y + 1)) {
                c.set_char(ch)
                    .set_style(Style::default().fg(p.fg_secondary).bg(bg));
            }
        }

        let kb = (img.byte_len as f64 / 1024.0).max(0.1);
        let size_str = format!("{kb:.1} KB");
        for (i, ch) in size_str.chars().take(info_w as usize).enumerate() {
            if let Some(c) = buf.cell_mut((info_x + i as u16, card_y + 2)) {
                c.set_char(ch)
                    .set_style(Style::default().fg(p.fg_muted).bg(bg));
            }
        }

        let zoom_str = "[Alt+P] zoom";
        for (i, ch) in zoom_str.chars().take(info_w as usize).enumerate() {
            if let Some(c) = buf.cell_mut((info_x + i as u16, card_y + 3)) {
                c.set_char(ch)
                    .set_style(Style::default().fg(p.accent_primary).bg(bg));
            }
        }

        cur_x += thumb_w + 1 + info_w + 2;
    }

    app.image_remove_rects = remove_rects;
    app.image_preview_rects = preview_rects;
    app.kitty_placements.extend(kitty_out);
}

fn render_floating_popup(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    rows: Vec<(bool, String)>,
    p: &crate::theme::ThemePalette,
) {
    frame.render_widget(Clear, area);
    let buf = frame.buffer_mut();
    let scrim = p.bg_elevated;

    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ').set_style(Style::default().bg(scrim));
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
    for (i, ch) in title
        .chars()
        .take(area.width.saturating_sub(4) as usize)
        .enumerate()
    {
        if let Some(c) = buf.cell_mut((area.x + 2 + i as u16, area.y)) {
            c.set_char(ch).set_style(
                Style::default()
                    .fg(Color::Rgb(
                        p.bg_base_rgb.0,
                        p.bg_base_rgb.1,
                        p.bg_base_rgb.2,
                    ))
                    .bg(p.accent_primary)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    for (idx, (sel, text)) in rows
        .into_iter()
        .take(area.height.saturating_sub(2) as usize)
        .enumerate()
    {
        let y = area.y + 1 + idx as u16;
        let (fg, bg) = if sel {
            (
                Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2),
                p.accent_primary,
            )
        } else {
            (p.fg_secondary, scrim)
        };
        for x in area.x + 1..area.x + area.width.saturating_sub(1) {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ').set_style(Style::default().bg(bg));
            }
        }
        for (i, ch) in text
            .chars()
            .take(area.width.saturating_sub(2) as usize)
            .enumerate()
        {
            if let Some(c) = buf.cell_mut((area.x + 1 + i as u16, y)) {
                c.set_char(ch).set_style(Style::default().fg(fg).bg(bg));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_composer_handles_long_single_line_and_cursor_bounds() {
        let long_line = "a".repeat(250);
        let lines = vec![long_line];
        let (visual, cur_row, cur_col) = wrap_composer(&lines, 0, 250, 70);
        assert_eq!(visual.len(), 4);
        assert!(visual[0].is_prompt_start);
        assert!(!visual[1].is_prompt_start);
        assert_eq!(visual[0].text.len(), 70);
        assert_eq!(visual[3].text.len(), 40);
        assert_eq!(cur_row, 3);
        assert_eq!(cur_col, 40);
        assert!(cur_col <= 70);
    }
}
