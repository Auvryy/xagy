use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::state::expand_tabs;

use crate::markdown::highlight::highlight_code_lines;
use crate::theme::ThemePalette;

#[derive(Debug, Clone)]
pub struct CodeBlock {
    pub index: usize,
    pub language: String,
    pub code: String,
    pub line_offset: usize,
}

/// What stands between a row and the one above when the text is copied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Newline,
    Space,
    Nothing,
}

/// A line on screen.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub line: Line<'static>,
    /// Columns at the start that are not part of the text, such as line numbers.
    pub gutter: u16,
    pub join: Join,
}

impl From<Line<'static>> for Row {
    fn from(line: Line<'static>) -> Self {
        Row {
            line,
            ..Row::default()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RenderedMarkdown {
    pub lines: Vec<Row>,
    pub code_blocks: Vec<CodeBlock>,
}

/// How to draw text from agy.
#[derive(Debug, Clone, Copy)]
pub struct MarkdownLook<'a> {
    pub palette: &'a ThemePalette,
    pub line_numbers: bool,
    pub syntax_theme: &'a str,
    /// Name of the key that copies a code block.
    pub copy_key: &'a str,
}

/// `first_code` is the number of the first code block.
pub fn render_markdown(
    raw: &str,
    max_width: usize,
    look: &MarkdownLook,
    first_code: usize,
) -> RenderedMarkdown {
    let palette = look.palette;
    let width = max_width.max(12);

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    // Expand local `<agent-embed>` HTML artifacts before parsing Markdown.
    let expanded = crate::markdown::embed::expand_agent_embeds(raw);
    // A code block that is still being written counts as one
    let parser = Parser::new_ext(expanded.as_ref(), opts);
    let mut out = RenderedMarkdown::default();

    let mut style_stack: Vec<Style> = vec![Style::default().fg(palette.fg_primary)];
    let mut current_spans: Vec<Span<'static>> = Vec::new();
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut item_style_pushed: Vec<bool> = Vec::new();
    let mut list_style_pushed: Vec<bool> = Vec::new();
    let mut quotes = 0usize;
    let mut links: Vec<String> = Vec::new();
    let mut heading_level: Option<HeadingLevel> = None;
    let mut next_code_idx = first_code;
    let mut in_table = false;
    let mut in_table_head = false;
    let mut table_rows: Vec<(bool, Vec<String>)> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell = String::new();

    let quote = Style::default().fg(palette.accent_secondary);
    let flush = |spans: &mut Vec<Span<'static>>, lines: &mut Vec<Row>, quotes: usize| {
        if !spans.is_empty() {
            let prefix = "▎ ".repeat(quotes);
            lines.extend(wrap_spans(std::mem::take(spans), width, &prefix, quote));
        }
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
                    flush(&mut current_spans, &mut out.lines, quotes);
                    quotes += 1;
                    style_stack.push(
                        Style::default()
                            .fg(palette.fg_secondary)
                            .add_modifier(Modifier::ITALIC),
                    );
                }
                Tag::CodeBlock(kind) => {
                    flush(&mut current_spans, &mut out.lines, quotes);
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
                    flush(&mut current_spans, &mut out.lines, quotes);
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
                                && out.lines.last().is_some_and(|l| {
                                    l.line.spans.iter().any(|s| !s.content.is_empty())
                                })
                            {
                                out.lines.push(Row::default());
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
                Tag::Image { dest_url, .. } => {
                    links.push(dest_url.to_string());
                    let top = *style_stack.last().unwrap();
                    style_stack.push(top.fg(palette.accent_secondary));
                }
                Tag::Link { dest_url, .. } => {
                    links.push(dest_url.to_string());
                    let top = *style_stack.last().unwrap();
                    style_stack.push(
                        top.fg(palette.accent_secondary)
                            .add_modifier(Modifier::UNDERLINED),
                    );
                }
                Tag::Table(_) => {
                    flush(&mut current_spans, &mut out.lines, quotes);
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
                    flush(&mut current_spans, &mut out.lines, quotes);
                    out.lines.push(Row::default());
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
                    flush(&mut current_spans, &mut out.lines, quotes);
                    style_stack.pop();
                    out.lines.push(Row::default());
                }
                TagEnd::BlockQuote(_) => {
                    flush(&mut current_spans, &mut out.lines, quotes);
                    quotes = quotes.saturating_sub(1);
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
                        look,
                    );
                    out.code_blocks.push(CodeBlock {
                        index: block_idx,
                        language: code_lang.clone(),
                        code: trimmed_code,
                        line_offset,
                    });
                    out.lines.push(Row::default());
                }
                TagEnd::List(_) => {
                    list_stack.pop();
                    if list_style_pushed.pop() == Some(true) {
                        style_stack.pop();
                    }
                    if list_stack.is_empty() {
                        out.lines.push(Row::default());
                    }
                }
                TagEnd::Item => {
                    flush(&mut current_spans, &mut out.lines, quotes);
                    if item_style_pushed.pop() == Some(true) {
                        style_stack.pop();
                    }
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                    style_stack.pop();
                }
                TagEnd::Link | TagEnd::Image => {
                    style_stack.pop();
                    // Otherwise nobody could see or open the address
                    if let Some(url) = links
                        .pop()
                        .filter(|u| u.starts_with("http") || u.starts_with("file://"))
                    {
                        let shown = if in_table {
                            current_cell.ends_with(&url)
                        } else {
                            current_spans.last().is_some_and(|s| s.content == url)
                        };
                        if in_table && !shown {
                            current_cell.push_str(&format!(" ({url})"));
                        } else if !shown {
                            let style = Style::default().fg(palette.fg_muted);
                            current_spans.push(Span::styled(format!(" ({url})"), style));
                        }
                    }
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
                    out.lines.push(Row::default());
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
                flush(&mut current_spans, &mut out.lines, quotes);
            }
            Event::Rule => {
                flush(&mut current_spans, &mut out.lines, quotes);
                let rule = "─".repeat(width.min(72));
                out.lines.push(
                    Line::from(Span::styled(rule, Style::default().fg(palette.divider))).into(),
                );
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
            // Not a web page, so tags are text. `Vec<String>` outside of code is one too.
            Event::Html(html) | Event::InlineHtml(html) => {
                let is_break = matches!(html.trim(), "<br>" | "<br/>" | "<br />");
                if in_table {
                    current_cell.push_str(if is_break { " " } else { &html });
                } else if is_break {
                    flush(&mut current_spans, &mut out.lines, quotes);
                } else {
                    let style = *style_stack.last().unwrap();
                    for (i, line) in html.trim_end_matches('\n').split('\n').enumerate() {
                        if i > 0 {
                            flush(&mut current_spans, &mut out.lines, quotes);
                        }
                        current_spans.push(Span::styled(line.to_string(), style));
                    }
                    if html.ends_with('\n') {
                        flush(&mut current_spans, &mut out.lines, quotes);
                    }
                }
            }
            _ => {}
        }
    }

    flush(&mut current_spans, &mut out.lines, quotes);
    while out
        .lines
        .last()
        .is_some_and(|l| l.line.spans.iter().all(|s| s.content.is_empty()))
    {
        out.lines.pop();
    }
    out
}

fn render_code_block_box(
    out: &mut Vec<Row>,
    code: &str,
    lang: &str,
    block_idx: usize,
    max_width: usize,
    look: &MarkdownLook,
) {
    let palette = look.palette;
    let box_w = max_width.min(98);
    let left = format!("── {lang} ");
    let mut right = format!(" #{block_idx} · [{}] copy ──", look.copy_key);
    if left.width() + right.width() + 2 > box_w {
        right = format!(" #{block_idx} ──");
    }
    let fill = box_w.saturating_sub(left.width() + right.width()).max(2);
    let divider = Style::default().fg(palette.divider);
    out.push(
        Line::from(vec![
            Span::styled(
                left,
                Style::default()
                    .fg(palette.accent_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("─".repeat(fill), divider),
            Span::styled(right, Style::default().fg(palette.fg_dim)),
        ])
        .into(),
    );

    let code = expand_tabs(code);
    let highlighted = highlight_code_lines(&code, lang, palette, look.syntax_theme);
    let num_w = highlighted.len().to_string().len().max(2);
    let gutter = |line: Option<usize>| match (look.line_numbers, line) {
        (true, Some(n)) => Span::styled(
            format!(" {n:>num_w$} │ "),
            Style::default().fg(palette.fg_dim).bg(palette.bg_code),
        ),
        (true, None) => Span::styled(
            format!(" {:>num_w$} │ ", ""),
            Style::default().fg(palette.fg_dim).bg(palette.bg_code),
        ),
        (false, _) => Span::styled(" │ ", divider.bg(palette.bg_code)),
    };
    let gutter_w = gutter(None).width();
    let room = box_w.saturating_sub(gutter_w).max(8);
    for (i, spans) in highlighted.into_iter().enumerate() {
        let mut line = vec![gutter(Some(i + 1))];
        let mut used = 0;
        let mut join = Join::Newline;
        for span in spans {
            let mut style = span.style;
            if !palette.is_ansi {
                style = style.bg(palette.bg_code);
            }
            // Long lines go on below
            let mut part = String::new();
            for g in span.content.graphemes(true) {
                if used + g.width() > room {
                    line.push(Span::styled(std::mem::take(&mut part), style));
                    out.push(Row {
                        line: Line::from(std::mem::replace(&mut line, vec![gutter(None)])),
                        gutter: gutter_w as u16,
                        join,
                    });
                    join = Join::Nothing;
                    used = 0;
                }
                part.push_str(g);
                used += g.width();
            }
            line.push(Span::styled(part, style));
        }
        out.push(Row {
            line: Line::from(line),
            gutter: gutter_w as u16,
            join,
        });
    }
    out.push(Line::from(Span::styled("─".repeat(box_w), divider)).into());
}

fn wrap_spans(
    spans: Vec<Span<'static>>,
    max_width: usize,
    prefix: &str,
    prefix_style: Style,
) -> Vec<Row> {
    let gutter = prefix.width();
    let content_w = max_width.saturating_sub(gutter).max(8);
    let new_row = |join| {
        let mut line = Line::default();
        if !prefix.is_empty() {
            line.push_span(Span::styled(prefix.to_string(), prefix_style));
        }
        Row {
            line,
            gutter: gutter as u16,
            join,
        }
    };

    let mut rows = vec![new_row(Join::Newline)];
    let mut used = 0usize;
    let mut after_space = false;
    for span in spans {
        for token in split_words_preserve_spaces(&expand_tabs(&span.content)) {
            let is_space = token.trim().is_empty();
            let width = token.width();
            if used > 0 && used + width > content_w {
                rows.push(new_row(if is_space || after_space {
                    Join::Space
                } else {
                    Join::Nothing
                }));
                used = 0;
                if is_space {
                    continue;
                }
            }
            // Only a word that is longer than a whole row, such as an address, is cut
            let mut part = String::new();
            let mut part_w = 0;
            for g in token.graphemes(true) {
                if used + part_w + g.width() > content_w && !part.is_empty() {
                    let row = rows.last_mut().unwrap();
                    let part = std::mem::take(&mut part);
                    row.line.push_span(Span::styled(part, span.style));
                    rows.push(new_row(Join::Nothing));
                    (used, part_w) = (0, 0);
                }
                part.push_str(g);
                part_w += g.width();
            }
            let row = rows.last_mut().unwrap();
            row.line.push_span(Span::styled(part, span.style));
            used += part_w;
            after_space = is_space;
        }
    }
    if rows.len() > 1 && used == 0 {
        rows.pop();
    }
    rows
}

/// Break the text of a table cell, at spaces where possible.
fn wrap_cell(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in expand_tabs(text).split_whitespace() {
        let line = lines.last_mut().unwrap();
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            lines.push(String::new());
        } else if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            let line = lines.last_mut().unwrap();
            if line.width() + g.width() > width && !line.is_empty() {
                lines.push(g.to_string());
            } else {
                line.push_str(g);
            }
        }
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
    out: &mut Vec<Row>,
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

    let avail = max_width.saturating_sub(cols * 3 + 1).max(cols * 3);
    // Narrow columns keep their width, the wide ones share the rest
    let mut open: Vec<usize> = (0..cols).collect();
    let mut left = avail;
    while !open.is_empty() && open.iter().map(|&i| widths[i]).sum::<usize>() > left {
        let share = left / open.len();
        let narrow: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&i| widths[i] <= share)
            .collect();
        if narrow.is_empty() {
            for &i in &open {
                widths[i] = share.max(3);
            }
            break;
        }
        left -= narrow.iter().map(|&i| widths[i]).sum::<usize>();
        open.retain(|i| !narrow.contains(i));
    }

    let make_rule = |left: char, mid: char, right: char| -> Row {
        let mut s = String::new();
        s.push(left);
        for (i, &w) in widths.iter().enumerate() {
            s.push_str(&"─".repeat(w + 2));
            s.push(if i + 1 == cols { right } else { mid });
        }
        Line::from(Span::styled(s, Style::default().fg(palette.border))).into()
    };

    out.push(make_rule('┌', '┬', '┐'));
    for (idx, (is_head, row)) in rows.iter().enumerate() {
        let border = || Span::styled("│", Style::default().fg(palette.border));
        let style = if *is_head {
            Style::default()
                .fg(palette.accent_primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.fg_primary)
        };
        let cells: Vec<Vec<String>> = widths
            .iter()
            .enumerate()
            .map(|(c, &w)| wrap_cell(row.get(c).map_or("", String::as_str), w))
            .collect();
        for i in 0..cells.iter().map(Vec::len).max().unwrap_or(1) {
            let mut spans = vec![border()];
            for (cell, &w) in cells.iter().zip(&widths) {
                let text = cell.get(i).map_or("", String::as_str);
                let pad = w.saturating_sub(text.width());
                spans.push(Span::styled(format!(" {text}{} ", " ".repeat(pad)), style));
                spans.push(border());
            }
            out.push(Line::from(spans).into());
        }
        if *is_head && idx + 1 < rows.len() {
            out.push(make_rule('├', '┼', '┤'));
        }
    }
    out.push(make_rule('└', '┴', '┘'));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(palette: &ThemePalette) -> MarkdownLook<'_> {
        MarkdownLook {
            palette,
            line_numbers: true,
            syntax_theme: "base16-ocean.dark",
            copy_key: "Ctrl+Y",
        }
    }

    fn text(md: &str, width: usize) -> Vec<String> {
        let pal = ThemePalette::dark(true);
        let lines = render_markdown(md, width, &look(&pal), 1).lines;
        lines.iter().map(|l| l.line.to_string()).collect()
    }

    #[test]
    fn nothing_agy_writes_is_left_out() {
        let all = text(
            "Use Vec<String> here\n\n<details>\nhidden\n</details>\n",
            60,
        )
        .join("\n");
        assert!(
            all.contains("Vec<String>") && all.contains("hidden"),
            "{all}"
        );
        let all = text("[the docs](https://example.com/p) and <https://a.b/c>", 80).join("\n");
        assert_eq!(all, "the docs (https://example.com/p) and https://a.b/c");
        let go = text("```go\nif x {\n\tfoo()\n}\n```", 60);
        assert!(go.iter().any(|l| l.ends_with("│     foo()")), "{go:?}");
        let long = format!("```\n{}END\n```", "x".repeat(200));
        assert!(text(&long, 60).iter().any(|l| l.contains("END")));
        let table =
            "| A | B |\n|---|---|\n| 1 | This is a long explanation that has many words |\n";
        let rows = text(table, 40);
        assert!(rows.iter().all(|l| l.width() <= 40), "{rows:?}");
        let words: String = rows.join(" ");
        assert!(
            words.contains("explanation") && words.contains("words"),
            "{rows:?}"
        );
        let quote = text("> one\n> - two\n", 60);
        assert!(quote.iter().any(|l| l.starts_with("▎ • two")), "{quote:?}");
    }

    #[test]
    fn backticks_in_a_paragraph_make_no_code_block() {
        let pal = ThemePalette::dark(true);
        let md = "```code``` is inline\n\n```rust\nlet a = 1;\n```\n";
        let blocks = render_markdown(md, 60, &look(&pal), 1).code_blocks;
        let code: Vec<&str> = blocks.iter().map(|b| b.code.as_str()).collect();
        assert_eq!(code, ["let a = 1;"]);
    }

    #[test]
    fn renders_code_blocks_and_unclosed_streaming_fence() {
        let pal = ThemePalette::dark(true);
        let md = "Hello **world**\n\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```";
        let rendered = render_markdown(md, 80, &look(&pal), 1);
        assert_eq!(rendered.code_blocks.len(), 1);
        assert_eq!(rendered.code_blocks[0].language, "rust");
        assert!(rendered.lines.iter().any(|l| {
            l.line
                .spans
                .iter()
                .any(|s| s.content.contains("[Ctrl+Y] copy"))
        }));

        // Streaming unclosed fence
        let streaming = "```python\ndef f():\n    return 42";
        let r2 = render_markdown(streaming, 80, &look(&pal), 1);
        assert_eq!(r2.code_blocks.len(), 1);
        assert_eq!(r2.code_blocks[0].language, "python");
    }

    #[test]
    fn renders_markdown_tables_with_borders_and_headers() {
        let pal = ThemePalette::dark(true);
        let md =
            "| Key | Action |\n| --- | --- |\n| Tab | Toggle sidebar |\n| Ctrl+Y | Copy code |";
        let rendered = render_markdown(md, 80, &look(&pal), 1);
        let text: Vec<String> = rendered
            .lines
            .iter()
            .map(|l| {
                l.line
                    .spans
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
        let rendered = render_markdown(md, 80, &look(&pal), 1);

        let find_fg = |needle: &str| {
            rendered.lines.iter().find_map(|l| {
                l.line
                    .spans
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
