use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use unicode_width::UnicodeWidthChar;

use crate::app::state::{KittyImagePlacement, display_path};
use crate::app::vim::{self, VimMode};
use crate::app::{ActiveModal, AppState, Focus};
use crate::ui::clipboard::fit_kitty_cells;
use crate::ui::layout::{adjust_scroll, draw_hline, render_sleek_scrollbar};

/// Entries visible at once in the `/command` and `@file` popups.
const POPUP_ROWS: usize = 8;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashHighlight {
    Normal,
    Valid,
    Partial,
    Typo,
    /// Part of a `!command`.
    Shell,
}

pub fn style_composer_line(app: &AppState, row_idx: usize, line: &str) -> Vec<SlashHighlight> {
    let chars: Vec<char> = line.chars().collect();
    if app.typing_shell_command() {
        return vec![SlashHighlight::Shell; chars.len()];
    }
    let mut kinds = vec![SlashHighlight::Normal; chars.len()];
    let mut i = 0usize;
    while i < chars.len() {
        let at_word_start = i == 0 || chars[i - 1].is_whitespace();
        if chars[i] == '/' && at_word_start {
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].is_ascii_alphanumeric() || matches!(chars[j], '-' | '_'))
            {
                j += 1;
            }
            let followed_by_slash = j < chars.len() && chars[j] == '/';
            if j > i + 1 && !followed_by_slash {
                let token: String = chars[i + 1..j].iter().collect();
                let kind = if app.is_valid_slash_command(&token) {
                    Some(SlashHighlight::Valid)
                } else if row_idx == 0 && i == 0 {
                    if app.is_slash_command_prefix(&token) {
                        Some(SlashHighlight::Partial)
                    } else {
                        Some(SlashHighlight::Typo)
                    }
                } else {
                    None
                };
                if let Some(k) = kind {
                    for slot in &mut kinds[i..j] {
                        *slot = k;
                    }
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    kinds
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedLine {
    pub is_prompt_start: bool,
    pub row_idx: usize,
    pub char_start: usize,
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
        let mut seg_start = 0usize;

        for (char_idx, ch) in line.chars().enumerate() {
            let ch_w = UnicodeWidthChar::width(ch).unwrap_or(0);
            if buf_w + ch_w > content_w && !buf.is_empty() {
                visual.push(WrappedLine {
                    is_prompt_start: row_idx == 0 && is_first_wrap,
                    row_idx,
                    char_start: seg_start,
                    text: std::mem::take(&mut buf),
                });
                buf_w = 0;
                is_first_wrap = false;
                seg_start = char_idx;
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
            row_idx,
            char_start: seg_start,
            text: buf,
        });
    }

    if visual.is_empty() {
        visual.push(WrappedLine {
            is_prompt_start: true,
            row_idx: 0,
            char_start: 0,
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
    app.popup_rows_rect = None;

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
    // Where `!commands` run. Hidden while writing to agy.
    let shell = app.typing_shell_command();
    let idle = !app.composer.has_text() && app.composer.images.is_empty() && !app.streaming;
    if shell || idle {
        let end = sidebar_x.unwrap_or(area.x + area.width);
        let room = end.saturating_sub(area.x + 6);
        let text = format!(" {} ", display_path(&app.shell_cwd, room as usize));
        let style = if shell {
            Style::default().fg(p.warning).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(p.fg_muted)
        };
        frame
            .buffer_mut()
            .set_stringn(area.x + 2, chunks[0].y, text, room as usize, style.bg(bg));
    }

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

    let row_highlights: Vec<Vec<SlashHighlight>> = app
        .composer
        .lines
        .iter()
        .enumerate()
        .map(|(ri, l)| style_composer_line(app, ri, l))
        .collect();

    let display_lines: Vec<Line<'static>> = if !app.composer.has_text()
        && app.composer.images.is_empty()
        && !is_focused
    {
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
                let mut spans = vec![Span::styled(
                    prefix.to_string(),
                    Style::default()
                        .fg(if shell {
                            p.warning
                        } else if is_focused {
                            p.accent_primary
                        } else {
                            p.fg_dim
                        })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                )];
                let line_hl = row_highlights.get(vl.row_idx);
                let selected = vim::selected_cols(&app.composer, vl.row_idx);
                let mut run_kind: Option<(SlashHighlight, bool)> = None;
                let mut run_text = String::new();
                let style_for = |(k, selected): (SlashHighlight, bool)| match k {
                    _ if selected => Style::default()
                        .fg(p.fg_primary)
                        .bg(bg)
                        .add_modifier(Modifier::REVERSED),
                    SlashHighlight::Normal => Style::default().fg(p.fg_primary).bg(bg),
                    SlashHighlight::Valid => Style::default()
                        .fg(p.success)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                    SlashHighlight::Shell => Style::default().fg(p.warning).bg(bg),
                    SlashHighlight::Partial => Style::default()
                        .fg(p.warning)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                    SlashHighlight::Typo => Style::default()
                        .fg(p.error)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                };
                for (offset, ch) in vl.text.chars().enumerate() {
                    let k = line_hl
                        .and_then(|v| v.get(vl.char_start + offset))
                        .copied()
                        .unwrap_or(SlashHighlight::Normal);
                    let col = vl.char_start + offset;
                    let k = (k, selected.is_some_and(|(s, e)| col >= s && col < e));
                    if run_kind == Some(k) {
                        run_text.push(ch);
                    } else {
                        if let Some(prev) = run_kind {
                            spans
                                .push(Span::styled(std::mem::take(&mut run_text), style_for(prev)));
                        }
                        run_kind = Some(k);
                        run_text.push(ch);
                    }
                }
                if let Some(prev) = run_kind {
                    spans.push(Span::styled(run_text, style_for(prev)));
                }
                Line::from(spans)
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
    let shell_hint = "Enter run · agy sees the output with your next message";
    let legend = if shell {
        format!("  {shell_hint}")
    } else {
        format!(
            "  {tok_prefix}Enter send · S-Enter newline · Ctrl+V img · /theme · /usage · /settings · Tab panels · /help"
        )
    };
    let dim = Style::default().fg(p.fg_dim).bg(bg);
    let legend_line = if app.config.ui.vim_mode {
        let vim = &app.composer.vim;
        let (label, hint) = match (app.focus, vim.mode) {
            (Focus::Composer, VimMode::Insert) if shell => ("INSERT", shell_hint),
            (Focus::Composer, VimMode::Insert) => {
                ("INSERT", "Enter send · Esc normal · / commands")
            }
            (Focus::Composer, VimMode::Normal) => (
                "NORMAL",
                "i insert · v select · Enter send · Esc chat · ? help",
            ),
            (Focus::Composer, mode) => (mode.label(), "d delete · y yank · c change · Esc normal"),
            _ => ("VIEW", "j/k scroll · gg/G top/bottom · i insert · ? help"),
        };
        Line::from(vec![
            Span::styled(
                format!("  {label} "),
                Style::default()
                    .fg(p.accent_primary)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{:<4} {tok_prefix}{hint}", vim.pending_label()),
                dim,
            ),
        ])
    } else {
        Line::from(Span::styled(legend, dim))
    };
    frame.render_widget(
        Paragraph::new(legend_line).style(Style::default().bg(bg)),
        chunks[3],
    );

    // Floating @file or /command autocomplete popup
    if app.modal != ActiveModal::None {
        return;
    }
    let (title, max_w, rows): (String, u16, Vec<String>) = if app.composer.file_popup.active {
        (
            format!(" @file · {} ", app.composer.file_popup.query),
            68,
            app.filtered_popup_files()
                .iter()
                .map(|path| format!(" {path}"))
                .collect(),
        )
    } else if app.composer.cmd_popup.active {
        (
            format!(" /command · {} ", app.composer.cmd_popup.query),
            72,
            app.filtered_slash_commands()
                .iter()
                .map(|cmd| format!(" /{:<12} {}", cmd.name, cmd.description))
                .collect(),
        )
    } else {
        return;
    };
    if rows.is_empty() {
        return;
    }

    let total = rows.len();
    let h = (total.min(POPUP_ROWS) as u16 + 2).min(chunks[0].y.max(3));
    let popup_area = Rect {
        x: input_area.x,
        y: chunks[0].y.saturating_sub(h),
        width: input_area.width.min(max_w),
        height: h,
    };
    app.kitty_placements
        .retain(|kp| !rects_intersect(kp.rect, popup_area));

    let view = h as usize - 2;
    let popup = if app.composer.file_popup.active {
        &mut app.composer.file_popup
    } else {
        &mut app.composer.cmd_popup
    };
    popup.selected = popup.selected.min(total - 1);
    adjust_scroll(&mut popup.scroll, popup.selected, view);
    popup.scroll = popup.scroll.min(total.saturating_sub(view));
    let (selected, scroll) = (popup.selected, popup.scroll);

    let visible = rows
        .into_iter()
        .enumerate()
        .skip(scroll)
        .take(view)
        .map(|(i, text)| (i == selected, text))
        .collect();
    render_floating_popup(frame, popup_area, &title, visible, &p);

    let rows_rect = Rect {
        y: popup_area.y + 1,
        height: view as u16,
        ..popup_area
    };
    app.popup_rows_rect = Some(rows_rect);
    let sb_area = Rect {
        x: popup_area.x + popup_area.width - 1,
        width: 1,
        ..rows_rect
    };
    render_sleek_scrollbar(frame, sb_area, total, view, scroll, &p);
}

fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.width > 0
        && a.height > 0
        && b.width > 0
        && b.height > 0
        && a.x < b.x + b.width
        && b.x < a.x + a.width
        && a.y < b.y + b.height
        && b.y < a.y + a.height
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

    if app.modal == ActiveModal::None {
        app.image_remove_rects = remove_rects;
        app.image_preview_rects = preview_rects;
    }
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
            .map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c })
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

    #[test]
    fn slash_command_highlighter_distinguishes_valid_partial_typo_and_paths() {
        let app = AppState::new(crate::config::Config::default(), "/tmp".to_string());
        let valid = style_composer_line(&app, 0, "/goal fix bug");
        assert_eq!(&valid[0..5], &[SlashHighlight::Valid; 5]);
        assert_eq!(valid[5], SlashHighlight::Normal);

        let partial = style_composer_line(&app, 0, "/go");
        assert_eq!(partial, vec![SlashHighlight::Partial; 3]);

        let typo = style_composer_line(&app, 0, "/gola fix");
        assert_eq!(&typo[0..5], &[SlashHighlight::Typo; 5]);

        let path = style_composer_line(&app, 0, "/home/andy/file");
        assert!(path.iter().all(|&k| k == SlashHighlight::Normal));
    }
}
