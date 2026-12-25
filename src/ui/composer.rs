use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::keymap::with_current_keys;
use crate::app::state::{ComposerState, KittyImagePlacement, display_path, fit};
use crate::app::vim::{self, VimMode};
use crate::app::{ActiveModal, AppState, Focus};
use crate::markdown::Join;
use crate::theme::ThemePalette;
use crate::ui::clipboard::{
    OVERFLOW_TILE_PX_H, OVERFLOW_TILE_PX_W, cached_overflow_thumb_png, fit_kitty_cells,
};
use crate::ui::layout::{adjust_scroll, draw_hline, render_sleek_scrollbar};
use crate::ui::modals::{put_str, text_width};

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

/// Draw a half-block thumbnail tile, overlaying a centered `+N` badge when `overflow > 0`.
pub fn render_halfblock_tile(
    buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    pixels: &[Vec<(u8, u8, u8)>],
    overflow: usize,
    p: &ThemePalette,
) {
    if overflow == 0 {
        render_halfblock_pixels(buf, area, pixels);
        return;
    }
    let scrim = if p.is_ansi {
        p.bg_elevated
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    for ry in area.y..area.y + area.height {
        for rx in area.x..area.x + area.width {
            if let Some(c) = buf.cell_mut((rx, ry)) {
                c.set_char(' ').set_style(Style::default().bg(scrim));
            }
        }
    }
    let pw = pixels.first().map_or(0, Vec::len) as u16;
    let dx = area.width.saturating_sub(pw) / 2;
    let pair_rows = pixels.len() / 2;
    let dim = |v: u8| (v as f32 * 0.42).round() as u8;
    for ry in 0..pair_rows.min(area.height as usize) {
        let top = &pixels[ry * 2];
        let bot = &pixels[ry * 2 + 1];
        let cols = top
            .len()
            .min(bot.len())
            .min(area.width.saturating_sub(dx) as usize);
        for cx in 0..cols {
            let (tr, tg, tb) = top[cx];
            let (br, bgc, bb) = bot[cx];
            if let Some(c) = buf.cell_mut((area.x + dx + cx as u16, area.y + ry as u16)) {
                c.set_char('▀').set_style(
                    Style::default()
                        .fg(Color::Rgb(dim(tr), dim(tg), dim(tb)))
                        .bg(Color::Rgb(dim(br), dim(bgc), dim(bb))),
                );
            }
        }
    }

    let padded = format!(" +{overflow} ");
    let badge = if text_width(&padded) <= area.width {
        padded
    } else {
        format!("+{overflow}")
    };
    let bw = text_width(&badge).min(area.width);
    let bx = area.x + area.width.saturating_sub(bw) / 2;
    let by = area.y + area.height / 2;
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    let badge_style = Style::default()
        .fg(inv_fg)
        .bg(p.accent_primary)
        .add_modifier(Modifier::BOLD);
    put_str(buf, bx, by, &badge, badge_style, bw);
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

const TAB: &str = "    ";

fn column_width(g: &str) -> usize {
    if g == "\t" { TAB.len() } else { g.width() }
}

/// Columns for the text of the prompt.
fn prompt_width(area_width: u16) -> usize {
    area_width.saturating_sub(7).max(6) as usize
}

/// Move the cursor one row on screen. False at the first or last row.
pub fn move_row(c: &mut ComposerState, area_width: u16, down: bool) -> bool {
    let (rows, row, col) = wrap_composer(&c.lines, c.row, c.col, prompt_width(area_width));
    let target = if down { row + 1 } else { row.wrapping_sub(1) };
    let Some(target) = rows.get(target) else {
        return false;
    };
    let (mut used, mut chars) = (0, 0);
    let mut parts = target.text.graphemes(true).peekable();
    while let Some(g) = parts.next() {
        let goes_on = rows
            .iter()
            .any(|r| r.row_idx == target.row_idx && r.char_start > target.char_start);
        // The place behind the last character belongs to the next row
        if used + column_width(g) > col || (parts.peek().is_none() && goes_on) {
            break;
        }
        used += column_width(g);
        chars += g.chars().count();
    }
    c.row = target.row_idx;
    c.col = target.char_start + chars;
    true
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
        // Byte index and char count right after the last whitespace grapheme in `buf`.
        let mut last_ws: Option<(usize, usize)> = None;
        let mut line_vis_start = visual.len();
        let mut char_idx = 0usize;

        for g in line.graphemes(true) {
            let width = column_width(g);
            let is_ws = g.chars().all(char::is_whitespace);
            if buf_w + width > content_w && !buf.is_empty() {
                // Wrap after the last whitespace so words stay intact on the next line.
                if !is_ws
                    && let Some((split_byte, split_chars)) = last_ws
                    && split_byte > 0
                    && split_byte < buf.len()
                {
                    let head = buf[..split_byte].to_string();
                    let tail = buf[split_byte..].to_string();
                    visual.push(WrappedLine {
                        is_prompt_start: row_idx == 0 && is_first_wrap,
                        row_idx,
                        char_start: seg_start,
                        text: head,
                    });
                    seg_start += split_chars;
                    buf_w = tail.graphemes(true).map(column_width).sum();
                    buf = tail;
                } else {
                    visual.push(WrappedLine {
                        is_prompt_start: row_idx == 0 && is_first_wrap,
                        row_idx,
                        char_start: seg_start,
                        text: std::mem::take(&mut buf),
                    });
                    buf_w = 0;
                    seg_start = char_idx;
                }
                last_ws = None;
                is_first_wrap = false;
            }
            let chars = g.chars().count();
            buf.push_str(g);
            buf_w += width;
            char_idx += chars;
            if is_ws {
                last_ws = Some((buf.len(), char_idx - seg_start));
            }
        }

        visual.push(WrappedLine {
            is_prompt_start: row_idx == 0 && is_first_wrap,
            row_idx,
            char_start: seg_start,
            text: buf,
        });

        if row_idx == cursor_row {
            let mut found = false;
            for (offset, seg) in visual[line_vis_start..].iter().enumerate() {
                let mut col_w = 0usize;
                let mut seg_char_idx = seg.char_start;
                for g in seg.text.graphemes(true) {
                    let chars = g.chars().count();
                    if (seg_char_idx..seg_char_idx + chars).contains(&cursor_col) {
                        cur_vis_row = line_vis_start + offset;
                        cur_vis_col = col_w;
                        found = true;
                        break;
                    }
                    col_w += column_width(g);
                    seg_char_idx += chars;
                }
                if found {
                    break;
                }
            }
            if !found {
                let last = visual.len() - 1;
                cur_vis_row = last;
                cur_vis_col = visual[last].text.graphemes(true).map(column_width).sum();
            }
        }
        line_vis_start = visual.len();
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
    let content_w = prompt_width(area_width);
    let (visual, _, _) = wrap_composer(
        &app.composer.lines,
        app.composer.row,
        app.composer.col,
        content_w,
    );
    let lines = visual.len().clamp(1, 6) as u16;
    let img_h = if app.composer.images.is_empty() { 0 } else { 5 };
    let media_h = if app.composer.media.is_empty() { 0 } else { 1 };
    lines + 3 + img_h + media_h // 1 top hairline + optional attachments + N input lines + 1 bottom hairline + 1 hint line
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
    app.composer_image_nav_rects.clear();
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
    let idle = !app.composer.has_text()
        && app.composer.images.is_empty()
        && app.composer.media.is_empty()
        && !app.streaming;
    if (shell || idle) && chunks[0].height > 0 {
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
    let after_images = if has_images {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(5), Constraint::Min(1)])
            .split(chunks[1]);
        render_attachment_strip(frame, split[0], app);
        split[1]
    } else {
        chunks[1]
    };
    let text_chunk = if !app.composer.media.is_empty() && after_images.height >= 2 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(1)])
            .split(after_images);
        render_media_strip(frame, split[0], app);
        split[1]
    } else {
        after_images
    };

    let input_area = Rect {
        x: text_chunk.x.saturating_add(2),
        y: text_chunk.y,
        width: text_chunk.width.saturating_sub(4),
        height: text_chunk.height,
    };

    let content_w = prompt_width(text_chunk.width);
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

    let display_lines: Vec<Line<'static>> = if app.connecting {
        const SPIN: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];
        let spin = SPIN[app.spinner_tick % SPIN.len()];
        vec![Line::from(vec![
            Span::styled(format!("{spin} "), Style::default().fg(p.warning).bg(bg)),
            Span::styled(
                "Loading agy… please wait before typing",
                Style::default().fg(p.fg_muted).bg(bg),
            ),
        ])]
    } else if !app.composer.has_text()
        && app.composer.images.is_empty()
        && app.composer.media.is_empty()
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
                let push = |text: &mut String, ch: char| match ch {
                    '\t' => text.push_str(TAB),
                    ch => text.push(ch),
                };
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
                        push(&mut run_text, ch);
                    } else {
                        if let Some(prev) = run_kind {
                            spans
                                .push(Span::styled(std::mem::take(&mut run_text), style_for(prev)));
                        }
                        run_kind = Some(k);
                        push(&mut run_text, ch);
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

    let rows = visual_lines.iter().skip(scroll_y).take(max_visible);
    for (y, row) in (input_area.y..).zip(rows) {
        let join = if row.char_start > 0 {
            Join::Nothing
        } else {
            Join::Newline
        };
        app.copy_rows.insert(y, (input_area.x + 2, join));
    }

    if is_focused && !app.connecting {
        let vis_y = cur_vis_row.saturating_sub(scroll_y) as u16;
        let x = input_area.x + 2 + cur_vis_col as u16;
        let y = input_area.y + vis_y;
        if x < input_area.x + input_area.width && y < input_area.y + input_area.height {
            frame.set_cursor_position((x, y));
        }
    }

    let mut tok_prefix = String::new();
    if app.total_input_tokens > 0 || app.total_output_tokens > 0 {
        tok_prefix.push_str(&format!(
            "{} in · {} out  ·  ",
            app.total_input_tokens, app.total_output_tokens
        ));
    }
    if !app.shell_context.is_empty() {
        let chars = app.shell_context.chars().count();
        if chars >= 1000 {
            tok_prefix.push_str(&format!("shell ctx {:.1}k · ", chars as f64 / 1000.0));
        } else {
            tok_prefix.push_str("shell ctx · ");
        }
    }
    draw_hline(chunks[2], frame.buffer_mut(), p.divider, bg, None);
    if app.agy_settings.list_has("usageIndicators", "context") && app.context_size > 0 {
        let pct = crate::app::status::context_used_percent(app.context_used, app.context_size);
        let label = format!(" ctx {pct:.0}% ");
        let lw = text_width(&label);
        if chunks[2].width >= lw + 4 {
            put_str(
                frame.buffer_mut(),
                chunks[2].right().saturating_sub(lw + 2),
                chunks[2].y,
                &label,
                Style::default().fg(p.fg_muted).bg(bg),
                lw,
            );
        }
    }
    let shell_hint = "Enter run · agy sees the output with your next message";
    let legend = if shell {
        format!("  {shell_hint}")
    } else {
        // The last ones go first when there is no room
        let keys = |text| with_current_keys(&app.config.keys, text);
        let mut hints = vec![
            (0, "Enter send".to_string()),
            (6, "/help".to_string()),
            (5, keys("Tab panels")),
            (1, "S-Enter newline".to_string()),
            (2, keys("Ctrl+V img")),
            (4, "/settings".to_string()),
            (3, "/usage".to_string()),
        ];
        let line = |hints: &[(u8, String)]| {
            let mut hints: Vec<_> = hints.iter().collect();
            hints.sort_by_key(|h| h.0);
            let texts: Vec<&str> = hints.iter().map(|h| h.1.as_str()).collect();
            format!("  {tok_prefix}{}", texts.join(" · "))
        };
        while hints.len() > 2 && line(&hints).width() > area.width as usize {
            hints.pop();
        }
        line(&hints)
    };
    let dim = Style::default().fg(p.fg_dim).bg(bg);
    let legend_line = if app.connecting {
        Line::from(Span::styled("  Loading agy… · Ctrl+C quit", dim))
    } else if app.config.ui.vim_mode {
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
    if app.modal != ActiveModal::None || app.connecting {
        return;
    }
    let (title, max_w, rows): (String, u16, Vec<String>) = if app.composer.file_popup.active {
        let title = if let Some(sub) =
            AppState::is_conversation_mention_query(&app.composer.file_popup.query)
        {
            format!(" @conversation · {sub} ")
        } else {
            format!(" @file · {} ", app.composer.file_popup.query)
        };
        (
            title,
            72,
            app.filtered_popup_mentions()
                .into_iter()
                .map(|m| format!(" {}", m.label))
                .collect(),
        )
    } else if app.composer.cmd_popup.active {
        (
            format!(" /command · {} ", app.composer.cmd_popup.query),
            72,
            app.filtered_slash_commands()
                .iter()
                .map(|cmd| {
                    format!(
                        " /{:<12} {}",
                        cmd.name,
                        with_current_keys(&app.config.keys, &cmd.description)
                    )
                })
                .collect(),
        )
    } else {
        return;
    };
    if rows.is_empty() {
        return;
    }

    let total = rows.len();
    let h = (total.min(POPUP_ROWS) as u16 + 2).min(chunks[0].y);
    if h < 3 {
        return;
    }
    let popup_area = Rect {
        x: input_area.x,
        y: chunks[0].y - h,
        width: input_area.width.min(max_w),
        height: h,
    };
    app.kitty_placements
        .retain(|kp| !rects_intersect(kp.rect, popup_area));
    crate::ui::links::subtract_overlay(&mut app.link_rects, popup_area);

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

fn composer_visible_window(
    card_widths: &[u16],
    avail_w: u16,
    gap: u16,
    requested_offset: usize,
) -> (usize, usize, usize) {
    let total = card_widths.len();
    if total == 0 {
        return (0, 0, 0);
    }
    let mut used = 0u16;
    let mut tail_start = total;
    for i in (0..total).rev() {
        let add = card_widths[i] + if tail_start < total { gap } else { 0 };
        if tail_start < total && used + add > avail_w {
            break;
        }
        used = used.saturating_add(add);
        tail_start = i;
    }
    let max_offset = tail_start;
    let offset = requested_offset.min(max_offset);

    let mut used_fwd = 0u16;
    let mut visible_count = 0usize;
    for &w in &card_widths[offset..] {
        let add = w + if visible_count > 0 { gap } else { 0 };
        if visible_count > 0 && used_fwd + add > avail_w {
            break;
        }
        used_fwd = used_fwd.saturating_add(add);
        visible_count += 1;
    }
    (offset, visible_count.max(1), max_offset)
}

fn render_attachment_strip(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let total = app.composer.images.len();
    if total == 0 {
        return;
    }

    let p = app.palette.clone();
    let bg = p.bg_base;
    let avail_w = area.width.saturating_sub(4);
    let right_edge = area.x + area.width.saturating_sub(2);
    let use_kitty = app.kitty_graphics && app.modal == ActiveModal::None;
    let keys = |text| with_current_keys(&app.config.keys, text);

    let card_dims: Vec<(u16, u16)> = app
        .composer
        .images
        .iter()
        .map(|img| {
            let thumb_w = if use_kitty {
                16u16
            } else {
                img.thumb_rgb.first().map_or(8, Vec::len).clamp(4, 16) as u16
            };
            (thumb_w, 15u16)
        })
        .collect();
    let card_widths: Vec<u16> = card_dims.iter().map(|&(tw, iw)| tw + 1 + iw).collect();
    let (offset, visible_count, max_offset) =
        composer_visible_window(&card_widths, avail_w, 2, app.composer.image_offset);
    app.composer.image_offset = offset;
    let hidden_after = total.saturating_sub(offset + visible_count);

    let mut remove_rects = Vec::new();
    let mut preview_rects = Vec::new();
    let mut nav_rects = Vec::new();
    let mut kitty_out = Vec::new();

    {
        let buf = frame.buffer_mut();
        let hdr = format!(
            "Attachments ({total}) · {} add · {} zoom · {} remove",
            keys("Ctrl+V"),
            keys("Alt+P"),
            keys("Alt+X")
        );
        let muted = Style::default().fg(p.fg_muted).bg(bg);
        let accent_bold = Style::default()
            .fg(p.accent_primary)
            .bg(bg)
            .add_modifier(Modifier::BOLD);
        let dim = Style::default().fg(p.fg_dim).bg(bg);

        if visible_count < total && avail_w >= 7 {
            let count_lbl = format!("{}–{}/{} ", offset + 1, offset + visible_count, total);
            let nav_w = text_width(&count_lbl) + 7;
            let (show_count, nav_total_w) = if avail_w >= nav_w + 16 {
                (true, nav_w)
            } else {
                (false, 7)
            };
            let hdr_w = avail_w.saturating_sub(nav_total_w + 1);
            if hdr_w > 0 {
                put_str(buf, area.x + 2, area.y, &hdr, muted, hdr_w);
            }
            let nav_x = right_edge.saturating_sub(nav_total_w);
            let prev_x = if show_count {
                put_str(
                    buf,
                    nav_x,
                    area.y,
                    &count_lbl,
                    muted,
                    text_width(&count_lbl),
                );
                nav_x + text_width(&count_lbl)
            } else {
                nav_x
            };
            let next_x = prev_x + 4;
            let can_prev = offset > 0;
            let can_next = hidden_after > 0;
            put_str(
                buf,
                prev_x,
                area.y,
                "[‹]",
                if can_prev { accent_bold } else { dim },
                3,
            );
            put_str(
                buf,
                next_x,
                area.y,
                "[›]",
                if can_next { accent_bold } else { dim },
                3,
            );
            if app.modal == ActiveModal::None {
                if can_prev {
                    nav_rects.push((-1, max_offset, Rect::new(prev_x, area.y, 3, 1)));
                }
                if can_next {
                    nav_rects.push((1, max_offset, Rect::new(next_x, area.y, 3, 1)));
                }
            }
        } else {
            put_str(buf, area.x + 2, area.y, &hdr, muted, avail_w);
        }

        let card_y = area.y + 1;
        let mut cur_x = area.x + 2;

        for (slot_i, img_idx) in (offset..offset + visible_count).enumerate() {
            let avail_card = right_edge.saturating_sub(cur_x);
            if avail_card < 4 {
                break;
            }
            let img = &app.composer.images[img_idx];
            let (base_tw, base_iw) = card_dims[img_idx];
            let thumb_w = base_tw.min(avail_card);
            let info_w = avail_card.saturating_sub(thumb_w + 1).min(base_iw);
            let overflow_more = if slot_i + 1 == visible_count {
                hidden_after
            } else {
                0
            };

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
                let (png_base64, fit_rect) = if overflow_more > 0 {
                    (
                        cached_overflow_thumb_png(
                            &mut app.overflow_thumb_cache,
                            img.id,
                            &img.thumb_png_base64,
                            overflow_more,
                        ),
                        fit_kitty_cells(OVERFLOW_TILE_PX_W, OVERFLOW_TILE_PX_H, thumb_rect),
                    )
                } else {
                    (
                        img.thumb_png_base64.clone(),
                        fit_kitty_cells(img.width, img.height, thumb_rect),
                    )
                };
                kitty_out.push(KittyImagePlacement {
                    id: img.id as u32,
                    rect: fit_rect,
                    png_base64,
                    badge: overflow_more,
                });
            } else {
                render_halfblock_tile(buf, thumb_rect, &img.thumb_rgb, overflow_more, &p);
            }
            preview_rects.push((img_idx, thumb_rect));

            if info_w >= 4 {
                let info_x = cur_x + thumb_w + 1;
                let id_str = format!("Img #{}", img.id);
                let id_max = if info_w >= 8 {
                    info_w.saturating_sub(4)
                } else {
                    info_w
                };
                let id_shown = fit(&id_str, id_max as usize);
                let bold = Style::default().bg(bg).add_modifier(Modifier::BOLD);
                put_str(
                    buf,
                    info_x,
                    card_y,
                    &id_shown,
                    bold.fg(p.fg_primary),
                    info_w,
                );
                let x_btn_x = info_x + text_width(&id_shown) + 1;
                if x_btn_x + 3 <= info_x + info_w && x_btn_x + 3 <= right_edge {
                    put_str(buf, x_btn_x, card_y, "[×]", bold.fg(p.error), 3);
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

                let kb = (img.byte_len as f64 / 1024.0).max(0.1);
                put_str(
                    buf,
                    info_x,
                    card_y + 1,
                    &format!("{}×{}", img.width, img.height),
                    muted.fg(p.fg_secondary),
                    info_w,
                );
                put_str(
                    buf,
                    info_x,
                    card_y + 2,
                    &format!("{kb:.1} KB"),
                    muted,
                    info_w,
                );
                if overflow_more > 0 {
                    let more_lbl = format!("+{overflow_more} more · zoom");
                    put_str(buf, info_x, card_y + 3, &more_lbl, accent_bold, info_w);
                    preview_rects.push((
                        img_idx,
                        Rect {
                            x: info_x,
                            y: card_y + 3,
                            width: text_width(&more_lbl).min(info_w),
                            height: 1,
                        },
                    ));
                } else {
                    put_str(
                        buf,
                        info_x,
                        card_y + 3,
                        &format!("[{}] zoom", keys("Alt+P")),
                        muted.fg(p.accent_primary),
                        info_w,
                    );
                }
            }

            cur_x += thumb_w + 1 + info_w + 2;
        }
    }

    if app.modal == ActiveModal::None {
        app.image_remove_rects = remove_rects;
        app.image_preview_rects = preview_rects;
        app.composer_image_nav_rects = nav_rects;
    }
    app.kitty_placements.extend(kitty_out);
}

fn render_media_strip(frame: &mut Frame, area: Rect, app: &AppState) {
    if app.composer.media.is_empty() || area.width < 8 {
        return;
    }
    let p = &app.palette;
    let bg = p.bg_base;
    let mut x = area.x + 2;
    let right_edge = area.x + area.width.saturating_sub(2);
    let hint = format!("{} remove", with_current_keys(&app.config.keys, "Alt+X"));
    let hint_w = text_width(&hint);
    let chip_limit = right_edge.saturating_sub(hint_w + 2);
    let buf = frame.buffer_mut();

    for m in &app.composer.media {
        let label = format!("[{} {} {}]", m.kind.badge(), m.name, m.size_label());
        let w = text_width(&label);
        if x + 4 > chip_limit && x > area.x + 2 {
            break;
        }
        let max_w = chip_limit.saturating_sub(x).max(4);
        let shown = if w > max_w {
            fit(&label, max_w as usize)
        } else {
            label
        };
        let style = Style::default()
            .fg(p.accent_secondary)
            .bg(bg)
            .add_modifier(Modifier::BOLD);
        let used = text_width(&shown);
        put_str(buf, x, area.y, &shown, style, max_w);
        x = x.saturating_add(used + 2);
    }

    if x < right_edge && right_edge.saturating_sub(x) >= hint_w {
        put_str(
            buf,
            right_edge - hint_w,
            area.y,
            &hint,
            Style::default().fg(p.fg_muted).bg(bg),
            hint_w,
        );
    }
}

fn render_floating_popup(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    rows: Vec<(bool, String)>,
    p: &crate::theme::ThemePalette,
) {
    let scrim = p.bg_elevated;
    let dark = Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2);
    let chosen = Style::default().fg(dark).bg(p.accent_primary);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.border))
        .style(Style::default().bg(scrim));
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let buf = frame.buffer_mut();
    let top = Rect { height: 1, ..area };
    buf.set_style(top, Style::default().fg(p.accent_primary));
    let title_style = chosen.add_modifier(Modifier::BOLD);
    let title_w = area.width.saturating_sub(4);
    put_str(buf, area.x + 2, area.y, title, title_style, title_w);

    let width = area.width.saturating_sub(2);
    for (y, (selected, text)) in (area.y + 1..area.bottom() - 1).zip(rows) {
        let style = if selected {
            chosen
        } else {
            Style::default().fg(p.fg_secondary).bg(scrim)
        };
        let row = Rect::new(area.x + 1, y, width, 1);
        buf.set_style(row, style);
        put_str(buf, row.x, y, &text, style, width);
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
    fn wrap_composer_wraps_on_word_boundaries_instead_of_cutting_words() {
        let lines = vec!["one two three four".to_string()];
        // Width 10: "one two " (8) fits; "three" pushes to 13 so it wraps to the next line intact.
        let (visual, cur_row, cur_col) = wrap_composer(&lines, 0, 9, 10);
        assert_eq!(visual[0].text, "one two ");
        assert_eq!(visual[1].text, "three four");
        assert_eq!(visual[0].char_start, 0);
        assert_eq!(visual[1].char_start, 8);
        // Cursor at char 9 ('h' in "three") is row 1, col 1.
        assert_eq!((cur_row, cur_col), (1, 1));

        let lines = vec!["hello world from xagy".to_string()];
        let (visual, _, _) = wrap_composer(&lines, 0, 0, 10);
        assert_eq!(visual[0].text, "hello ");
        assert_eq!(visual[1].text, "world from");
        assert_eq!(visual[2].text, " xagy");
    }

    #[test]
    fn moves_by_rows_on_screen_and_whole_characters() {
        let mut c = ComposerState::default();
        c.insert_str("abcdefghij\tkl\r\nxy\rz");
        assert_eq!(c.lines, ["abcdefghij\tkl", "xy", "z"]);
        (c.row, c.col) = (1, 1);
        // Area 13 leaves 6 columns: abcdef / ghij / <tab>kl
        assert!(move_row(&mut c, 13, false));
        assert_eq!((c.row, c.col), (0, 10));
        assert!(move_row(&mut c, 13, false) && move_row(&mut c, 13, false));
        assert_eq!((c.row, c.col), (0, 0));
        assert!(!move_row(&mut c, 13, false));
        (c.row, c.col) = (2, 1);
        assert!(!move_row(&mut c, 13, true));

        c.set_text("a👍🏽e\u{301}");
        c.col = 5;
        c.move_left();
        assert_eq!(c.col, 3);
        c.backspace();
        assert_eq!(c.text(), "ae\u{301}");
        c.delete();
        assert_eq!(c.text(), "a");
    }

    #[test]
    fn slash_command_highlighter_distinguishes_valid_partial_typo_and_paths() {
        let mut app = AppState::new(crate::config::Config::default(), "/tmp".to_string());
        app.available_commands = vec![crate::acp::protocol::AvailableCommand {
            name: "goal".to_string(),
            description: String::new(),
        }];
        let valid = style_composer_line(&app, 0, "/goal fix bug");
        assert_eq!(&valid[0..5], &[SlashHighlight::Valid; 5]);
        assert_eq!(valid[5], SlashHighlight::Normal);

        let partial = style_composer_line(&app, 0, "/go");
        assert_eq!(partial, vec![SlashHighlight::Partial; 3]);

        let typo = style_composer_line(&app, 0, "/gola fix");
        assert_eq!(&typo[0..5], &[SlashHighlight::Typo; 5]);

        let path = style_composer_line(&app, 0, "/home/me/file");
        assert!(path.iter().all(|&k| k == SlashHighlight::Normal));
    }
}
