//! The chat as lines for the screen. Each message is kept until it or the look changes, so a long
//! chat does not slow down while agy writes.

use std::hash::{DefaultHasher, Hash, Hasher};

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::app::keymap;
use crate::app::state::{AppState, ConvImageSlot, Turn, display_path, expand_tabs, wrap_line};
use crate::app::tools::tasks::duration;
use crate::markdown::{CodeBlock, Join, MarkdownLook, Row, render_markdown};
use crate::theme::ThemePalette;

/// Longer lines of command output are cut on screen.
const LONGEST_LINE: usize = 2000;

#[derive(Debug, Default)]
struct Part {
    key: u64,
    lines: Vec<Row>,
    /// Their lines count from the start of the part.
    code: Vec<CodeBlock>,
    images: Vec<ConvImageSlot>,
    is_prompt: bool,
    /// The line where it starts in the chat.
    start: usize,
    /// How many of its lines are shown.
    shown: usize,
}

#[derive(Debug, Default)]
pub struct Transcript {
    parts: Vec<Part>,
    look: u64,
    width: usize,
    total: usize,
}

impl Transcript {
    pub fn len(&self) -> usize {
        self.total
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// The width the text was wrapped to.
    pub fn width(&self) -> usize {
        self.width
    }

    pub fn visible(&self, from: usize, height: usize) -> Vec<Row> {
        let mut out = Vec::with_capacity(height);
        let first = self.parts.partition_point(|p| p.start + p.shown <= from);
        for part in &self.parts[first..] {
            let skip = from.saturating_sub(part.start);
            for line in part.lines[..part.shown].iter().skip(skip) {
                if out.len() == height {
                    return out;
                }
                out.push(line.clone());
            }
        }
        out
    }

    /// The lines where the user's messages start.
    pub fn prompts(&self) -> impl DoubleEndedIterator<Item = usize> {
        let prompts = self.parts.iter().filter(|p| p.is_prompt);
        prompts.map(|p| p.start)
    }

    /// Images in the chat, with the line where each starts.
    pub fn images(&self) -> impl Iterator<Item = (usize, &ConvImageSlot)> {
        let parts = self.parts.iter();
        parts.flat_map(|p| p.images.iter().map(|i| (p.start + i.line_start, i)))
    }

    /// The last code block that starts above this line, or else the first one.
    pub fn code_above(&self, line: usize) -> Option<&CodeBlock> {
        let all = || {
            let parts = self.parts.iter();
            parts.flat_map(|p| p.code.iter().map(|c| (p.start + c.line_offset, c)))
        };
        let above = all().take_while(|(start, _)| *start < line).last();
        above.or_else(|| all().next()).map(|(_, c)| c)
    }

    /// The message at a line, and how far into it the line is.
    fn place(&self, line: usize) -> Option<(usize, f64)> {
        let i = self.parts.partition_point(|p| p.start + p.shown <= line);
        let part = self.parts.get(i)?;
        let into = line.saturating_sub(part.start) as f64 / part.shown.max(1) as f64;
        Some((i, into))
    }

    fn update(&mut self, app: &AppState, width: usize) {
        let commands = app.known_slash_command_names();
        let copy_key = keymap::with_current_keys(&app.config.keys, "Ctrl+Y");
        let look = hash(&(
            format!("{:?}", app.palette),
            app.config.ui.show_line_numbers,
            &app.config.ui.syntax_theme,
            &commands,
            &copy_key,
        ));
        if look != self.look || width != self.width {
            self.parts.clear();
            self.look = look;
            self.width = width;
        }
        let writer = Writer {
            app,
            palette: &app.palette,
            commands: &commands,
            copy_key: &copy_key,
            width,
            last_thinking: app.turns.iter().rposition(
                |t| matches!(t, Turn::Assistant { thinking, .. } if !thinking.trim().is_empty()),
            ),
        };
        self.parts.truncate(app.turns.len());
        let mut next_code = 1;
        self.total = 0;
        for (i, turn) in app.turns.iter().enumerate() {
            let key = writer.key(i, turn, next_code);
            if self.parts.get(i).is_none_or(|p| p.key != key) {
                let mut part = writer.part(i, turn, next_code);
                part.key = key;
                if i < self.parts.len() {
                    self.parts[i] = part;
                } else {
                    self.parts.push(part);
                }
            }
            let part = &mut self.parts[i];
            next_code += part.code.len();
            part.start = self.total;
            part.shown = part.lines.len();
            // The note sits right under the message that was stopped
            let close = matches!(app.turns.get(i + 1), Some(Turn::Interrupted));
            if close && part.lines.last().is_some_and(|r| r.line.width() == 0) {
                part.shown -= 1;
            }
            self.total += part.shown;
        }
    }
}

impl AppState {
    pub fn update_transcript(&mut self, width: usize) {
        if !self.render_dirty && self.transcript.width == width {
            return;
        }
        self.render_dirty = false;
        let mut transcript = std::mem::take(&mut self.transcript);
        // Stay at the same message when the width changes
        let place = (transcript.width != width && !self.conv_follow_tail)
            .then(|| transcript.place(self.conv_scroll))
            .flatten();
        transcript.update(self, width);
        if let Some((i, into)) = place
            && let Some(part) = transcript.parts.get(i)
        {
            self.conv_scroll = part.start + (into * part.shown as f64) as usize;
        }
        self.transcript = transcript;
    }
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

struct Writer<'a> {
    app: &'a AppState,
    palette: &'a ThemePalette,
    commands: &'a [String],
    copy_key: &'a str,
    width: usize,
    /// The message whose thinking a key opens.
    last_thinking: Option<usize>,
}

impl Writer<'_> {
    /// Changes when the message has to be written again.
    fn key(&self, i: usize, turn: &Turn, next_code: usize) -> u64 {
        match turn {
            Turn::User {
                prompt_index,
                text,
                images,
            } => {
                let images: Vec<usize> = images.iter().map(|i| i.id).collect();
                hash(&(0, prompt_index, text, images))
            }
            Turn::Interrupted => 1,
            Turn::Notice(text) => hash(&(2, text)),
            Turn::Shell {
                id,
                command,
                cwd,
                moved_to,
                output,
                ok,
            } => {
                let live = self.app.shells.iter().find(|t| t.id == *id);
                let live = live
                    .filter(|_| output.is_none())
                    .map(|t| (t.output.len(), t.started.elapsed().as_secs()));
                hash(&(3, id, command, cwd, moved_to, output, ok, live))
            }
            Turn::Assistant {
                thinking,
                thinking_expanded,
                thinking_duration_ms,
                text,
                streaming,
                ..
            } => hash(&(
                (4, next_code, self.last_thinking == Some(i)),
                (thinking, thinking_expanded, thinking_duration_ms),
                (text, streaming),
            )),
        }
    }

    fn part(&self, i: usize, turn: &Turn, next_code: usize) -> Part {
        let mut part = Part::default();
        let p = self.palette;
        let accent = Style::default().fg(p.accent_primary);
        let lines = &mut part.lines;
        match turn {
            Turn::User {
                prompt_index,
                text,
                images,
            } => {
                part.is_prompt = true;
                lines.push(
                    Line::from(vec![
                        Span::styled("┃ ", accent),
                        Span::styled(
                            format!("YOU #{prompt_index}"),
                            accent.add_modifier(Modifier::BOLD),
                        ),
                    ])
                    .into(),
                );
                for (img_idx, img) in images.iter().enumerate() {
                    let name = format!("🖼 Img #{} ({}×{})", img.id, img.width, img.height);
                    let style = Style::default()
                        .fg(p.accent_secondary)
                        .add_modifier(Modifier::BOLD);
                    lines.push(
                        Line::from(vec![Span::styled("┃ ", accent), Span::styled(name, style)])
                            .into(),
                    );
                    part.images.push(ConvImageSlot {
                        turn_idx: i,
                        img_idx,
                        line_start: lines.len(),
                        line_height: 6,
                        image_id: img.id,
                        width: img.width,
                        height: img.height,
                        thumb_rgb: img.thumb_rgb.clone(),
                        png_base64: img.thumb_png_base64.clone(),
                    });
                    lines.extend((0..6).map(|_| Row::from(Line::from(Span::styled("┃ ", accent)))));
                }
                for (line, join) in wrap_text(text, self.width - 6) {
                    let mut spans = vec![Span::styled("┃ ", accent)];
                    spans.extend(highlight_commands(
                        &line,
                        self.commands,
                        p.fg_primary,
                        p.success,
                    ));
                    lines.push(row(spans, 2, join));
                }
            }
            Turn::Interrupted => {
                let style = Style::default()
                    .fg(p.fg_dim)
                    .add_modifier(Modifier::ITALIC | Modifier::DIM);
                lines.push(Line::from(Span::styled("  ⎿ Interrupted", style)).into());
            }
            Turn::Notice(text) => self.indented(lines, text, p.warning),
            Turn::Shell { .. } => self.shell(lines, turn),
            Turn::Assistant {
                thinking,
                text,
                streaming,
                ..
            } => {
                if !thinking.trim().is_empty() {
                    self.thinking(lines, turn, self.last_thinking == Some(i));
                }
                if text.trim().is_empty() && !streaming {
                    return part;
                }
                let name = if *streaming {
                    "◆ AGY · streaming…"
                } else {
                    "◆ AGY"
                };
                let style = Style::default()
                    .fg(p.accent_secondary)
                    .add_modifier(Modifier::BOLD);
                lines.push(Line::from(Span::styled(name, style)).into());
                let look = MarkdownLook {
                    palette: p,
                    line_numbers: self.app.config.ui.show_line_numbers,
                    syntax_theme: &self.app.config.ui.syntax_theme,
                    copy_key: self.copy_key,
                };
                let text = render_markdown(text, self.width - 4, &look, next_code);
                part.code = text.code_blocks;
                for block in &mut part.code {
                    block.line_offset += lines.len();
                }
                lines.extend(text.lines);
            }
        }
        lines.push(Row::default());
        part
    }

    fn indented(&self, lines: &mut Vec<Row>, text: &str, color: ratatui::style::Color) {
        let style = Style::default().fg(color);
        for (line, join) in wrap_text(text, self.width - 4) {
            lines.push(row(
                vec![Span::raw("  "), Span::styled(line, style)],
                2,
                join,
            ));
        }
    }

    fn shell(&self, lines: &mut Vec<Row>, turn: &Turn) {
        let Turn::Shell {
            id,
            command,
            cwd,
            moved_to,
            output,
            ok,
        } = turn
        else {
            return;
        };
        let p = self.palette;
        let accent = Style::default().fg(p.accent_primary);
        let typed = Style::default().fg(p.warning);
        lines.push(
            Line::from(vec![
                Span::styled("┃ ", accent),
                Span::styled("YOU", accent.add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!("  {}", display_path(cwd, self.width - 8)),
                    Style::default().fg(p.fg_muted),
                ),
            ])
            .into(),
        );
        let parts = wrap_text(command, self.width - 5);
        for (i, (part, join)) in parts.into_iter().enumerate() {
            let mark = if i == 0 { "! " } else { "  " };
            let spans = vec![
                Span::styled("┃ ", accent),
                Span::styled(mark, typed.add_modifier(Modifier::BOLD)),
                Span::styled(part, typed),
            ];
            lines.push(row(spans, 4, join));
        }

        let running = self.app.shells.iter().find(|t| t.id == *id);
        let text = match (output, running) {
            (None, Some(task)) => {
                let text = task.output.text();
                let skip = text.lines().count().saturating_sub(8);
                let time = duration(task.started.elapsed());
                let mut live: Vec<&str> = text.lines().skip(skip).collect();
                let state = format!("running for {time} · /tasks can stop it");
                live.push(&state);
                live.join("\n")
            }
            (None, None) => String::new(),
            (Some(text), _) if !text.is_empty() => text.clone(),
            _ => match moved_to {
                Some(to) => format!("→ {}", display_path(to, self.width - 6)),
                None if *ok => "(no output)".to_string(),
                None => "(failed without output)".to_string(),
            },
        };
        let skip = text.lines().count().saturating_sub(40);
        let mut shown = String::new();
        for line in text.lines().skip(skip) {
            match line.char_indices().nth(LONGEST_LINE) {
                Some((at, _)) => shown.push_str(&format!("{}…", &line[..at])),
                None => shown.push_str(line),
            }
            shown.push('\n');
        }
        self.indented(lines, &shown, if *ok { p.fg_muted } else { p.error });
    }

    fn thinking(&self, lines: &mut Vec<Row>, turn: &Turn, is_last: bool) {
        let Turn::Assistant {
            thinking,
            thinking_expanded,
            thinking_duration_ms,
            ..
        } = turn
        else {
            return;
        };
        let p = self.palette;
        let secs = *thinking_duration_ms as f32 / 1000.0;
        let key = keymap::with_current_keys(&self.app.config.keys, "Ctrl+T");
        let hint = match (is_last, thinking_expanded) {
            (false, _) => String::new(),
            (true, true) => format!("[{key}] collapse"),
            (true, false) => format!("[{key}] expand"),
        };
        let preview = thinking.split_whitespace().collect::<Vec<_>>().join(" ");
        let room = self.width.saturating_sub(36).max(8);
        let preview = wrap_line(&preview, room).swap_remove(0);
        let muted = Style::default().fg(p.fg_muted);
        lines.push(
            Line::from(vec![
                Span::styled(
                    "◈ Thinking ",
                    Style::default()
                        .fg(p.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("({secs:.1}s) "), muted),
                Span::styled(format!("{preview} "), Style::default().fg(p.thinking_fg)),
                Span::styled(hint, Style::default().fg(p.fg_dim)),
            ])
            .into(),
        );
        if *thinking_expanded {
            let border = Style::default().fg(p.thinking_border);
            for (part, join) in wrap_text(thinking, self.width - 8) {
                let spans = vec![
                    Span::styled("  ┊ ", border),
                    Span::styled(part, Style::default().fg(p.thinking_fg)),
                ];
                lines.push(row(spans, 4, join));
            }
        }
        lines.push(Row::default());
    }
}

fn row(spans: Vec<Span<'static>>, gutter: u16, join: Join) -> Row {
    Row {
        line: Line::from(spans),
        gutter,
        join,
    }
}

/// The text in rows that fit the width.
fn wrap_text(text: &str, width: usize) -> Vec<(String, Join)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let (mut rest, mut join) = (&*expand_tabs(line), Join::Newline);
        for part in wrap_line(line, width) {
            if join == Join::Nothing && rest.starts_with(' ') && !part.starts_with(' ') {
                rest = &rest[1..];
                join = Join::Space;
            }
            rest = &rest[part.len()..];
            out.push((part, join));
            join = Join::Nothing;
        }
    }
    out
}

/// Known `/commands` in another color.
fn highlight_commands(
    line: &str,
    valid_cmds: &[String],
    fg_normal: ratatui::style::Color,
    fg_valid: ratatui::style::Color,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::Span;

    let mut spans = Vec::new();
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < chars.len() {
        let (byte_pos, ch) = chars[i];
        let at_word_start = i == 0 || chars[i - 1].1.is_whitespace();
        if ch == '/' && at_word_start {
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].1.is_ascii_alphanumeric() || matches!(chars[j].1, '-' | '_'))
            {
                j += 1;
            }
            let followed_by_slash = j < chars.len() && chars[j].1 == '/';
            if j > i + 1 && !followed_by_slash {
                let end_byte = if j < chars.len() {
                    chars[j].0
                } else {
                    line.len()
                };
                let cmd_name = &line[byte_pos + 1..end_byte];
                if valid_cmds.iter().any(|c| c.eq_ignore_ascii_case(cmd_name)) {
                    if plain_start < byte_pos {
                        spans.push(Span::styled(
                            line[plain_start..byte_pos].to_string(),
                            Style::default().fg(fg_normal),
                        ));
                    }
                    spans.push(Span::styled(
                        line[byte_pos..end_byte].to_string(),
                        Style::default().fg(fg_valid).add_modifier(Modifier::BOLD),
                    ));
                    plain_start = end_byte;
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }

    if plain_start < line.len() {
        spans.push(Span::styled(
            line[plain_start..].to_string(),
            Style::default().fg(fg_normal),
        ));
    }
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), Style::default().fg(fg_normal)));
    }
    spans
}
