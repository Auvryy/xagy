use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::markdown::highlight::highlight_code_lines;
use crate::theme::ThemePalette;

#[derive(Debug, Clone)]
pub struct CodeBlock {
    pub index: usize,
    pub language: String,
    pub code: String,
    pub line_offset: usize,
}

#[derive(Debug, Clone, Default)]
pub struct RenderedMarkdown {
    pub lines: Vec<Line<'static>>,
    pub code_blocks: Vec<CodeBlock>,
}

/// Close an unclosed fenced code block while streaming so `pulldown-cmark`
/// highlights it immediately instead of rendering raw backticks.
fn balance_streaming_fences(src: &str) -> String {
    let mut in_fence = false;
    let mut fence_len = 0usize;
    for line in src.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            let ticks = trimmed.chars().take_while(|&c| c == '`').count();
            if !in_fence {
                in_fence = true;
                fence_len = ticks;
            } else if ticks >= fence_len {
                in_fence = false;
                fence_len = 0;
            }
        }
    }
    if in_fence {
        let mut out = src.to_string();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&"`".repeat(fence_len.max(3)));
        out
    } else {
        src.to_string()
    }
}

pub fn render_markdown(
    raw: &str,
    max_width: usize,
    palette: &ThemePalette,
    show_line_numbers: bool,
    syntax_theme: &str,
    code_block_start_idx: usize,
) -> RenderedMarkdown {
    let width = max_width.max(24);
    let balanced = balance_streaming_fences(raw);

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(&balanced, opts);
    let mut out = RenderedMarkdown::default();

    let mut style_stack: Vec<Style> = vec![Style::default().fg(palette.fg_primary)];
    let mut current_spans: Vec<Span<'static>> = Vec::new();
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut item_style_pushed: Vec<bool> = Vec::new();
    let mut list_style_pushed: Vec<bool> = Vec::new();
    let mut in_blockquote = false;
    let mut heading_level: Option<HeadingLevel> = None;
    let mut next_code_idx = code_block_start_idx;
    let mut in_table = false;
    let mut in_table_head = false;
    let mut table_rows: Vec<(bool, Vec<String>)> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell = String::new();

    let flush_wrapped = |spans: &mut Vec<Span<'static>>,
                         lines: &mut Vec<Line<'static>>,
                         prefix: &str,
                         prefix_style: Style| {
        if spans.is_empty() {
            return;
        }
        let taken = std::mem::take(spans);
        let wrapped = wrap_spans(taken, width, prefix, prefix_style);
        lines.extend(wrapped);
    };

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { level, .. } => {
                    heading_level = Some(level);
                    let st = Style::default()
                        .fg(palette.accent_primary)
                        .add_modifier(Modifier::BOLD);
                    style_stack.push(st);
                }
                Tag::BlockQuote(_) => {
                    in_blockquote = true;
                    style_stack.push(
                        Style::default()
                            .fg(palette.fg_secondary)
                            .add_modifier(Modifier::ITALIC),
                    );
                }
                Tag::CodeBlock(kind) => {
                    flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
                    in_code_block = true;
                    code_buf.clear();
                    code_lang = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split_whitespace().next().unwrap_or("text").to_string()
                        }
                        CodeBlockKind::Indented => "text".to_string(),
                    };
                    if code_lang.is_empty() {
                        code_lang = "text".to_string();
                    }
                }
                Tag::List(start) => {
                    flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
                    if start.is_none() {
                        style_stack.push(Style::default().fg(palette.fg_primary));
                        list_style_pushed.push(true);
                    } else {
                        list_style_pushed.push(false);
                    }
                    list_stack.push(start);
                }
                Tag::Item => {
                    let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                    match list_stack.last_mut() {
                        Some(Some(n)) => {
                            if *n > 1
                                && out
                                    .lines
                                    .last()
                                    .is_some_and(|l| l.spans.iter().any(|s| !s.content.is_empty()))
                            {
                                out.lines.push(Line::default());
                            }
                            let bullet = format!("{indent}{n}. ");
                            *n += 1;
                            current_spans.push(Span::styled(
                                bullet,
                                Style::default()
                                    .fg(palette.warning)
                                    .add_modifier(Modifier::BOLD),
                            ));
                            style_stack.push(Style::default().fg(palette.warning));
                            item_style_pushed.push(true);
                        }
                        _ => {
                            let bullet = format!("{indent}• ");
                            current_spans.push(Span::styled(
                                bullet,
                                Style::default()
                                    .fg(palette.accent_secondary)
                                    .add_modifier(Modifier::BOLD),
                            ));
                            item_style_pushed.push(false);
                        }
                    }
                }
                Tag::Emphasis => {
                    let top = *style_stack.last().unwrap();
                    style_stack.push(top.add_modifier(Modifier::ITALIC));
                }
                Tag::Strong => {
                    let top = *style_stack.last().unwrap();
                    style_stack.push(top.add_modifier(Modifier::BOLD));
                }
                Tag::Strikethrough => {
                    let top = *style_stack.last().unwrap();
                    style_stack.push(top.add_modifier(Modifier::CROSSED_OUT));
                }
                Tag::Link { .. } => {
                    let top = *style_stack.last().unwrap();
                    style_stack.push(
                        top.fg(palette.accent_secondary)
                            .add_modifier(Modifier::UNDERLINED),
                    );
                }
                Tag::Table(_) => {
                    flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
                    in_table = true;
                    in_table_head = false;
                    table_rows.clear();
                }
                Tag::TableHead => {
                    in_table_head = true;
                    current_row.clear();
                }
                Tag::TableRow => {
                    current_row.clear();
                }
                Tag::TableCell => {
                    current_cell.clear();
                }
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Paragraph => {
                    let (pfx, pfx_st) = if in_blockquote {
                        ("▎ ", Style::default().fg(palette.accent_secondary))
                    } else {
                        ("", Style::default())
                    };
                    flush_wrapped(&mut current_spans, &mut out.lines, pfx, pfx_st);
                    out.lines.push(Line::default());
                }
                TagEnd::Heading(_) => {
                    let marker = match heading_level.take() {
                        Some(HeadingLevel::H1) => "▌ ",
                        Some(HeadingLevel::H2) => "▸ ",
                        _ => "· ",
                    };
                    let mut prefixed = vec![Span::styled(
                        marker.to_string(),
                        Style::default()
                            .fg(palette.accent_primary)
                            .add_modifier(Modifier::BOLD),
                    )];
                    prefixed.append(&mut current_spans);
                    current_spans = prefixed;
                    flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
                    style_stack.pop();
                    out.lines.push(Line::default());
                }
                TagEnd::BlockQuote(_) => {
                    flush_wrapped(
                        &mut current_spans,
                        &mut out.lines,
                        "▎ ",
                        Style::default().fg(palette.accent_secondary),
                    );
                    in_blockquote = false;
                    style_stack.pop();
                }
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    let trimmed_code = code_buf.trim_end_matches('\n').to_string();
                    let block_idx = next_code_idx;
                    next_code_idx += 1;
                    let line_offset = out.lines.len();
                    render_code_block_box(
                        &mut out.lines,
                        &trimmed_code,
                        &code_lang,
                        block_idx,
                        width,
                        palette,
                        show_line_numbers,
                        syntax_theme,
                    );
                    out.code_blocks.push(CodeBlock {
                        index: block_idx,
                        language: code_lang.clone(),
                        code: trimmed_code,
                        line_offset,
                    });
                    out.lines.push(Line::default());
                }
                TagEnd::List(_) => {
                    list_stack.pop();
                    if list_style_pushed.pop() == Some(true) {
                        style_stack.pop();
                    }
                    if list_stack.is_empty() {
                        out.lines.push(Line::default());
                    }
                }
                TagEnd::Item => {
                    flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
                    if item_style_pushed.pop() == Some(true) {
                        style_stack.pop();
                    }
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                    style_stack.pop();
                }
                TagEnd::TableCell => {
                    current_row.push(current_cell.trim().to_string());
                    current_cell.clear();
                }
                TagEnd::TableHead => {
                    if !current_row.is_empty() {
                        table_rows.push((true, std::mem::take(&mut current_row)));
                    }
                    in_table_head = false;
                }
                TagEnd::TableRow => {
                    if !current_row.is_empty() {
                        table_rows.push((in_table_head, std::mem::take(&mut current_row)));
                    }
                }
                TagEnd::Table => {
                    in_table = false;
                    render_table_box(&mut out.lines, &table_rows, width, palette);
                    table_rows.clear();
                    out.lines.push(Line::default());
                }
                _ => {}
            },
            Event::Text(text) => {
                if in_code_block {
                    code_buf.push_str(&text);
                } else if in_table {
                    current_cell.push_str(&text);
                } else {
                    let st = *style_stack.last().unwrap();
                    current_spans.push(Span::styled(text.to_string(), st));
                }
            }
            Event::Code(inline) => {
                if in_table {
                    current_cell.push_str(&inline);
                } else {
                    let st = Style::default()
                        .fg(palette.accent_primary)
                        .bg(palette.bg_code);
                    let content = if palette.bg_code == ratatui::style::Color::Reset {
                        inline.to_string()
                    } else {
                        format!(" {inline} ")
                    };
                    current_spans.push(Span::styled(content, st));
                }
            }
            Event::SoftBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    let st = *style_stack.last().unwrap();
                    current_spans.push(Span::styled(" ".to_string(), st));
                }
            }
            Event::HardBreak => {
                flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
            }
            Event::Rule => {
                flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
                let rule = "─".repeat(width.min(72));
                out.lines.push(Line::from(Span::styled(
                    rule,
                    Style::default().fg(palette.divider),
                )));
            }
            Event::TaskListMarker(checked) => {
                let sym = if checked { "[✓] " } else { "[ ] " };
                let col = if checked {
                    palette.success
                } else {
                    palette.fg_muted
                };
                current_spans.push(Span::styled(sym.to_string(), Style::default().fg(col)));
            }
            _ => {}
        }
    }

    flush_wrapped(&mut current_spans, &mut out.lines, "", Style::default());
    while out
        .lines
        .last()
        .is_some_and(|l| l.spans.iter().all(|s| s.content.is_empty()))
    {
        out.lines.pop();
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_code_block_box(
    out: &mut Vec<Line<'static>>,
    code: &str,
    lang: &str,
    block_idx: usize,
    max_width: usize,
    palette: &ThemePalette,
    show_line_numbers: bool,
    syntax_theme: &str,
) {
    let box_w = max_width.clamp(28, 98);
    let left_hdr = format!("── {lang} ");
    let right_hdr = format!(" #{block_idx} · [Ctrl+Y] copy ──");
    let fill_len = box_w
        .saturating_sub(left_hdr.width() + right_hdr.width())
        .max(2);
    out.push(Line::from(vec![
        Span::styled(
            left_hdr,
            Style::default()
                .fg(palette.accent_primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("─".repeat(fill_len), Style::default().fg(palette.divider)),
        Span::styled(right_hdr, Style::default().fg(palette.fg_dim)),
    ]));

    let highlighted = highlight_code_lines(code, lang, palette, syntax_theme);
    let total_lines = highlighted.len();
    let num_w = total_lines.to_string().len().max(2);

    for (idx, spans) in highlighted.into_iter().enumerate() {
        let mut line_spans = Vec::new();
        if show_line_numbers {
            line_spans.push(Span::styled(
                format!(" {:>num_w$} │ ", idx + 1),
                Style::default().fg(palette.fg_dim).bg(palette.bg_code),
            ));
        } else {
            line_spans.push(Span::styled(
                " │ ".to_string(),
                Style::default().fg(palette.divider).bg(palette.bg_code),
            ));
        }
        let prefix_w = if show_line_numbers { num_w + 4 } else { 3 };
        let avail = box_w.saturating_sub(prefix_w);
        let mut used = 0usize;
        for sp in spans {
            let sw = sp.content.width();
            if used + sw <= avail {
                let mut st = sp.style;
                if !palette.is_ansi {
                    st = st.bg(palette.bg_code);
                }
                line_spans.push(Span::styled(sp.content.to_string(), st));
                used += sw;
            } else {
                let rem = avail.saturating_sub(used);
                if rem > 1 {
                    let truncated: String = sp.content.chars().take(rem - 1).collect();
                    let mut st = sp.style;
                    if !palette.is_ansi {
                        st = st.bg(palette.bg_code);
                    }
                    line_spans.push(Span::styled(format!("{truncated}…"), st));
                }
                break;
            }
        }
        out.push(Line::from(line_spans));
    }

    out.push(Line::from(Span::styled(
        "─".repeat(box_w),
        Style::default().fg(palette.divider),
    )));
}

fn wrap_spans(
    spans: Vec<Span<'static>>,
    max_width: usize,
    prefix: &str,
    prefix_style: Style,
) -> Vec<Line<'static>> {
    let pfx_w = prefix.width();
    let content_w = max_width.saturating_sub(pfx_w).max(16);

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut cur: Vec<Span<'static>> = Vec::new();
    let mut cur_w = 0usize;

    let push_prefix = |target: &mut Vec<Span<'static>>| {
        if !prefix.is_empty() {
            target.push(Span::styled(prefix.to_string(), prefix_style));
        }
    };
    push_prefix(&mut cur);

    for sp in spans {
        let st = sp.style;
        for token in split_words_preserve_spaces(&sp.content) {
            let tw = token.width();
            if cur_w > 0 && cur_w + tw > content_w {
                lines.push(Line::from(std::mem::take(&mut cur)));
                push_prefix(&mut cur);
                cur_w = 0;
                if token.trim().is_empty() {
                    continue;
                }
            }
            if tw > content_w {
                // Hard-break a very long unbroken token (URL / path)
                let mut chunk = String::new();
                let mut cw = 0usize;
                for ch in token.chars() {
                    let ch_w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
                    if cw + ch_w > content_w && !chunk.is_empty() {
                        cur.push(Span::styled(std::mem::take(&mut chunk), st));
                        lines.push(Line::from(std::mem::take(&mut cur)));
                        push_prefix(&mut cur);
                        cur_w = 0;
                        cw = 0;
                    }
                    chunk.push(ch);
                    cw += ch_w;
                }
                if !chunk.is_empty() {
                    cur_w += cw;
                    cur.push(Span::styled(chunk, st));
                }
            } else {
                cur_w += tw;
                cur.push(Span::styled(token, st));
            }
        }
    }

    if !cur.is_empty() && !(cur.len() == 1 && !prefix.is_empty() && cur_w == 0) {
        lines.push(Line::from(cur));
    }
    if lines.is_empty() {
        lines.push(Line::default());
    }
    lines
}

fn split_words_preserve_spaces(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut prev_ws = None;
    for ch in s.chars() {
        let is_ws = ch.is_whitespace();
        if let Some(pw) = prev_ws
            && pw != is_ws
            && !buf.is_empty()
        {
            out.push(std::mem::take(&mut buf));
        }
        buf.push(ch);
        prev_ws = Some(is_ws);
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

fn render_table_box(
    out: &mut Vec<Line<'static>>,
    rows: &[(bool, Vec<String>)],
    max_width: usize,
    palette: &ThemePalette,
) {
    if rows.is_empty() {
        return;
    }
    let cols = rows.iter().map(|(_, r)| r.len()).max().unwrap_or(0);
    if cols == 0 {
        return;
    }

    let mut widths = vec![3usize; cols];
    for (_, row) in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.width());
        }
    }

    let overhead = cols * 3 + 1;
    let avail = max_width.saturating_sub(overhead).max(cols * 3);
    let total_col_w: usize = widths.iter().sum();
    if total_col_w > avail {
        let cap = (avail / cols).max(4);
        for w in &mut widths {
            *w = (*w).min(cap);
        }
    }

    let make_rule = |left: char, mid: char, right: char| -> Line<'static> {
        let mut s = String::new();
        s.push(left);
        for (i, &w) in widths.iter().enumerate() {
            s.push_str(&"─".repeat(w + 2));
            s.push(if i + 1 == cols { right } else { mid });
        }
        Line::from(Span::styled(s, Style::default().fg(palette.border)))
    };

    out.push(make_rule('┌', '┬', '┐'));
    for (idx, (is_head, row)) in rows.iter().enumerate() {
        let mut spans = vec![Span::styled(
            "│".to_string(),
            Style::default().fg(palette.border),
        )];
        for (c, &w) in widths.iter().enumerate() {
            let raw = row.get(c).map_or("", String::as_str);
            let cell_w = raw.width();
            let text = if cell_w > w && w > 1 {
                let mut t: String = raw.chars().take(w - 1).collect();
                t.push('…');
                t
            } else {
                raw.to_string()
            };
            let pad = w.saturating_sub(text.width());
            let cell_style = if *is_head {
                Style::default()
                    .fg(palette.accent_primary)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(palette.fg_primary)
            };
            spans.push(Span::styled(
                format!(" {text}{} ", " ".repeat(pad)),
                cell_style,
            ));
            spans.push(Span::styled(
                "│".to_string(),
                Style::default().fg(palette.border),
            ));
        }
        out.push(Line::from(spans));
        if *is_head && idx + 1 < rows.len() {
            out.push(make_rule('├', '┼', '┤'));
        }
    }
    out.push(make_rule('└', '┴', '┘'));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_code_blocks_and_unclosed_streaming_fence() {
        let pal = ThemePalette::dark(true);
        let md = "Hello **world**\n\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```";
        let rendered = render_markdown(md, 80, &pal, true, "base16-ocean.dark", 1);
        assert_eq!(rendered.code_blocks.len(), 1);
        assert_eq!(rendered.code_blocks[0].language, "rust");
        assert!(
            rendered
                .lines
                .iter()
                .any(|l| { l.spans.iter().any(|s| s.content.contains("[Ctrl+Y] copy")) })
        );

        // Streaming unclosed fence
        let streaming = "```python\ndef f():\n    return 42";
        let r2 = render_markdown(streaming, 80, &pal, true, "base16-ocean.dark", 1);
        assert_eq!(r2.code_blocks.len(), 1);
        assert_eq!(r2.code_blocks[0].language, "python");
    }

    #[test]
    fn renders_markdown_tables_with_borders_and_headers() {
        let pal = ThemePalette::dark(true);
        let md =
            "| Key | Action |\n| --- | --- |\n| Tab | Toggle sidebar |\n| Ctrl+Y | Copy code |";
        let rendered = render_markdown(md, 80, &pal, true, "base16-ocean.dark", 1);
        let text: Vec<String> = rendered
            .lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect();
        assert!(text.iter().any(|l| l.starts_with('┌') && l.contains('┬')));
        assert!(text.iter().any(|l| l.starts_with('├') && l.contains('┼')));
        assert!(
            text.iter()
                .any(|l| l.contains("│ Key") && l.contains("Action"))
        );
        assert!(text.iter().any(|l| l.contains("Toggle sidebar")));
        assert!(text.iter().any(|l| l.starts_with('└') && l.contains('┴')));
    }

    #[test]
    fn renders_ordered_list_items_in_distinct_warning_color_without_coloring_nested_bullets() {
        let pal = ThemePalette::dark(true);
        let md = "1. **First Point**\n   - Nested bullet detail\n2. **Second Point**\n";
        let rendered = render_markdown(md, 80, &pal, true, "base16-ocean.dark", 1);

        let find_fg = |needle: &str| {
            rendered.lines.iter().find_map(|l| {
                l.spans
                    .iter()
                    .find(|s| s.content.contains(needle))
                    .and_then(|s| s.style.fg)
            })
        };

        assert_eq!(find_fg("1."), Some(pal.warning));
        assert_eq!(find_fg("First"), Some(pal.warning));
        assert_eq!(find_fg("Nested"), Some(pal.fg_primary));
        assert_eq!(find_fg("2."), Some(pal.warning));
        assert_eq!(find_fg("Second"), Some(pal.warning));
    }
}
