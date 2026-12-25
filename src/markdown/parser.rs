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

/// A clickable hyperlink range on a rendered row, in display-cell columns `[col_start, col_end)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub col_start: u16,
    pub col_end: u16,
    pub url: String,
}

/// A line on screen.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub line: Line<'static>,
    /// Columns at the start that are not part of the text, such as line numbers.
    pub gutter: u16,
    pub join: Join,
    /// Hyperlinks present on this row, with cell column ranges `[col_start, col_end)`.
    pub links: Vec<LinkSpan>,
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
    let mut current_spans: Vec<StyledSpan> = Vec::new();
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut item_style_pushed: Vec<bool> = Vec::new();
    let mut list_style_pushed: Vec<bool> = Vec::new();
    let mut quotes = 0usize;
    let mut links: Vec<ActiveLink> = Vec::new();
    let mut heading_level: Option<HeadingLevel> = None;
    let mut next_code_idx = first_code;
    let mut in_table = false;
    let mut in_table_head = false;
    let mut table_rows: Vec<(bool, Vec<TableCell>)> = Vec::new();
    let mut current_row: Vec<TableCell> = Vec::new();
    let mut current_cell: TableCell = Vec::new();

    let quote = Style::default().fg(palette.accent_secondary);
    let flush = |spans: &mut Vec<StyledSpan>, lines: &mut Vec<Row>, quotes: usize| {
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
                            current_spans.push((
                                Span::styled(
                                    bullet,
                                    Style::default()
                                        .fg(palette.warning)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                None,
                            ));
                            style_stack.push(Style::default().fg(palette.warning));
                            item_style_pushed.push(true);
                        }
                        _ => {
                            let bullet = format!("{indent}• ");
                            current_spans.push((
                                Span::styled(
                                    bullet,
                                    Style::default()
                                        .fg(palette.accent_secondary)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                None,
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
                    links.push(ActiveLink {
                        url: dest_url.to_string(),
                        has_text: false,
                    });
                    let top = *style_stack.last().unwrap();
                    style_stack.push(
                        top.fg(palette.accent_secondary)
                            .add_modifier(Modifier::UNDERLINED),
                    );
                }
                Tag::Link { dest_url, .. } => {
                    links.push(ActiveLink {
                        url: dest_url.to_string(),
                        has_text: false,
                    });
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
                    let mut prefixed: Vec<StyledSpan> = vec![(
                        Span::styled(
                            marker.to_string(),
                            Style::default()
                                .fg(palette.accent_primary)
                                .add_modifier(Modifier::BOLD),
                        ),
                        None,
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
                    let link_style = style_stack.pop().unwrap_or_default();
                    if let Some(active) = links.pop()
                        && !active.has_text
                        && !active.url.is_empty()
                        && links.is_empty()
                    {
                        let fallback = fallback_link_label(&active.url);
                        if in_table {
                            current_cell.push((fallback, Some(active.url)));
                        } else {
                            current_spans
                                .push((Span::styled(fallback, link_style), Some(active.url)));
                        }
                    }
                }
                TagEnd::TableCell => {
                    current_row.push(trim_cell(std::mem::take(&mut current_cell)));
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
                    if let Some(url) = active_link_url(&links) {
                        if !text.is_empty() {
                            mark_links_have_text(&mut links);
                        }
                        current_cell.push((text.to_string(), Some(url)));
                    } else {
                        push_cell_text_with_autolinks(&text, &mut current_cell);
                    }
                } else {
                    let st = *style_stack.last().unwrap();
                    if let Some(url) = active_link_url(&links) {
                        if !text.is_empty() {
                            mark_links_have_text(&mut links);
                        }
                        current_spans.push((Span::styled(text.to_string(), st), Some(url)));
                    } else {
                        let link_st = st
                            .fg(palette.accent_secondary)
                            .add_modifier(Modifier::UNDERLINED);
                        push_text_with_autolinks(&text, st, link_st, &mut current_spans);
                    }
                }
            }
            Event::Code(inline) => {
                let link_url = active_link_url(&links);
                if link_url.is_some() && !inline.is_empty() {
                    mark_links_have_text(&mut links);
                }
                if in_table {
                    current_cell.push((inline.to_string(), link_url));
                } else {
                    let mut st = Style::default()
                        .fg(palette.accent_primary)
                        .bg(palette.bg_code);
                    if link_url.is_some() {
                        st = st.add_modifier(Modifier::UNDERLINED);
                    }
                    let content = if palette.bg_code == ratatui::style::Color::Reset {
                        inline.to_string()
                    } else {
                        format!(" {inline} ")
                    };
                    current_spans.push((Span::styled(content, st), link_url));
                }
            }
            Event::SoftBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else if in_table {
                    current_cell.push((" ".to_string(), active_link_url(&links)));
                } else {
                    let st = *style_stack.last().unwrap();
                    current_spans
                        .push((Span::styled(" ".to_string(), st), active_link_url(&links)));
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
                current_spans.push((
                    Span::styled(sym.to_string(), Style::default().fg(col)),
                    None,
                ));
            }
            // Not a web page, so tags are text. `Vec<String>` outside of code is one too.
            Event::Html(html) | Event::InlineHtml(html) => {
                let is_break = matches!(html.trim(), "<br>" | "<br/>" | "<br />");
                let link_url = active_link_url(&links);
                if in_table {
                    current_cell.push((
                        if is_break {
                            " ".to_string()
                        } else {
                            html.to_string()
                        },
                        link_url,
                    ));
                } else if is_break {
                    flush(&mut current_spans, &mut out.lines, quotes);
                } else {
                    let style = *style_stack.last().unwrap();
                    if link_url.is_some() && !html.is_empty() {
                        mark_links_have_text(&mut links);
                    }
                    for (i, line) in html.trim_end_matches('\n').split('\n').enumerate() {
                        if i > 0 {
                            flush(&mut current_spans, &mut out.lines, quotes);
                        }
                        current_spans
                            .push((Span::styled(line.to_string(), style), link_url.clone()));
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
                        links: Vec::new(),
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
            links: Vec::new(),
        });
    }
    out.push(Line::from(Span::styled("─".repeat(box_w), divider)).into());
}

type StyledSpan = (Span<'static>, Option<String>);
type CellPart = (String, Option<String>);
type TableCell = Vec<CellPart>;

struct ActiveLink {
    url: String,
    has_text: bool,
}

fn active_link_url(links: &[ActiveLink]) -> Option<String> {
    links.first().map(|l| l.url.clone())
}

fn mark_links_have_text(links: &mut [ActiveLink]) {
    for l in links {
        l.has_text = true;
    }
}

fn fallback_link_label(url: &str) -> String {
    if url.starts_with("file://") {
        let base = url.split(['#', '?']).next().unwrap_or(url);
        let name = base.rsplit('/').next().unwrap_or(url);
        if !name.is_empty() {
            return name.to_string();
        }
    }
    url.to_string()
}

fn push_link_span(links: &mut Vec<LinkSpan>, col_start: usize, col_end: usize, url: &str) {
    if col_end <= col_start || url.is_empty() {
        return;
    }
    let (s, e) = (col_start as u16, col_end as u16);
    if let Some(last) = links.last_mut()
        && last.url == url
        && last.col_end == s
    {
        last.col_end = e;
    } else {
        links.push(LinkSpan {
            col_start: s,
            col_end: e,
            url: url.to_string(),
        });
    }
}

/// Split plain text into `(chunk, is_url)` segments for bare `http://`, `https://`, and `file://` URLs.
fn split_bare_urls(text: &str) -> Vec<(&str, bool)> {
    const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];
    let mut out = Vec::new();
    let mut pos = 0usize;
    let bytes = text.as_bytes();

    while pos < text.len() {
        let next = SCHEMES
            .iter()
            .filter_map(|scheme| text[pos..].find(scheme).map(|idx| (pos + idx, *scheme)))
            .min_by_key(|(idx, _)| *idx);

        let Some((start, scheme)) = next else {
            out.push((&text[pos..], false));
            break;
        };

        let boundary_ok = start == 0 || {
            let prev = text[..start].chars().next_back().unwrap_or(' ');
            !prev.is_alphanumeric() && prev != '_'
        };

        if !boundary_ok {
            let step = start + scheme.len();
            out.push((&text[pos..step], false));
            pos = step;
            continue;
        }

        let mut end = start + scheme.len();
        while end < text.len() {
            let ch = text[end..].chars().next().unwrap();
            if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'') {
                break;
            }
            end += ch.len_utf8();
        }

        // Trim trailing sentence punctuation and unmatched closing brackets.
        while end > start + scheme.len() {
            let candidate = &text[start..end];
            let last = candidate.chars().next_back().unwrap();
            let trim = match last {
                '.' | ',' | ';' | ':' | '!' | '?' => true,
                ')' => {
                    candidate.chars().filter(|&c| c == ')').count()
                        > candidate.chars().filter(|&c| c == '(').count()
                }
                ']' => {
                    candidate.chars().filter(|&c| c == ']').count()
                        > candidate.chars().filter(|&c| c == '[').count()
                }
                '}' => {
                    candidate.chars().filter(|&c| c == '}').count()
                        > candidate.chars().filter(|&c| c == '{').count()
                }
                _ => false,
            };
            if trim {
                end -= last.len_utf8();
            } else {
                break;
            }
        }

        let has_body = end > start + scheme.len() && bytes[start + scheme.len()] != b'/';
        let valid = if scheme == "file://" {
            end > start + scheme.len() + 1 && bytes[start + scheme.len()] == b'/'
        } else {
            has_body
        };

        if valid {
            if start > pos {
                out.push((&text[pos..start], false));
            }
            out.push((&text[start..end], true));
            pos = end;
        } else {
            let step = start + scheme.len();
            out.push((&text[pos..step], false));
            pos = step;
        }
    }

    out
}

fn push_text_with_autolinks(
    text: &str,
    base_style: Style,
    link_style: Style,
    out: &mut Vec<StyledSpan>,
) {
    for (seg, is_url) in split_bare_urls(text) {
        if seg.is_empty() {
            continue;
        }
        if is_url {
            out.push((
                Span::styled(seg.to_string(), link_style),
                Some(seg.to_string()),
            ));
        } else {
            out.push((Span::styled(seg.to_string(), base_style), None));
        }
    }
}

fn push_cell_text_with_autolinks(text: &str, cell: &mut TableCell) {
    for (seg, is_url) in split_bare_urls(text) {
        if seg.is_empty() {
            continue;
        }
        if is_url {
            cell.push((seg.to_string(), Some(seg.to_string())));
        } else {
            cell.push((seg.to_string(), None));
        }
    }
}

fn trim_cell(mut cell: TableCell) -> TableCell {
    while let Some((first, _)) = cell.first_mut() {
        let trimmed = first.trim_start();
        if trimmed.is_empty() {
            cell.remove(0);
        } else {
            if trimmed.len() != first.len() {
                *first = trimmed.to_string();
            }
            break;
        }
    }
    while let Some((last, _)) = cell.last_mut() {
        let trimmed = last.trim_end();
        if trimmed.is_empty() {
            cell.pop();
        } else {
            if trimmed.len() != last.len() {
                *last = trimmed.to_string();
            }
            break;
        }
    }
    cell
}

fn wrap_spans(
    spans: Vec<StyledSpan>,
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
            links: Vec::new(),
        }
    };

    let mut rows = vec![new_row(Join::Newline)];
    let mut used = 0usize;
    let mut after_space = false;
    for (span, link_url) in spans {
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
                    if let Some(url) = &link_url {
                        push_link_span(&mut row.links, gutter + used, gutter + used + part_w, url);
                    }
                    rows.push(new_row(Join::Nothing));
                    (used, part_w) = (0, 0);
                }
                part.push_str(g);
                part_w += g.width();
            }
            let row = rows.last_mut().unwrap();
            row.line.push_span(Span::styled(part, span.style));
            if let Some(url) = &link_url {
                push_link_span(&mut row.links, gutter + used, gutter + used + part_w, url);
            }
            used += part_w;
            after_space = is_space;
        }
    }
    if rows.len() > 1 && used == 0 {
        rows.pop();
    }
    rows
}

fn cell_width(cell: &[CellPart]) -> usize {
    cell.iter().map(|(s, _)| s.width()).sum()
}

/// Break the text of a table cell, at spaces where possible, preserving link ranges.
fn wrap_cell_parts(parts: &[CellPart], width: usize) -> Vec<Vec<CellPart>> {
    let mut lines: Vec<Vec<CellPart>> = vec![Vec::new()];
    let mut line_w = 0usize;
    let mut pending_space: Option<Option<String>> = None;

    let push_part = |line: &mut Vec<CellPart>, text: &str, url: &Option<String>| {
        if text.is_empty() {
            return;
        }
        if let Some((last_text, last_url)) = line.last_mut()
            && last_url == url
        {
            last_text.push_str(text);
        } else {
            line.push((text.to_string(), url.clone()));
        }
    };

    for (raw, url) in parts {
        let expanded = expand_tabs(raw);
        for token in split_words_preserve_spaces(&expanded) {
            if token.trim().is_empty() {
                if line_w > 0 && pending_space.is_none() {
                    pending_space = Some(url.clone());
                }
                continue;
            }
            let w = token.width();
            let sep = usize::from(pending_space.is_some());
            if line_w > 0 && line_w + sep + w > width {
                lines.push(Vec::new());
                line_w = 0;
                pending_space = None;
            } else if let Some(sp_url) = pending_space.take() {
                let space_url = if sp_url == *url { url } else { &None };
                push_part(lines.last_mut().unwrap(), " ", space_url);
                line_w += 1;
            }
            for g in token.graphemes(true) {
                let gw = g.width();
                if line_w + gw > width && line_w > 0 {
                    lines.push(Vec::new());
                    line_w = 0;
                }
                push_part(lines.last_mut().unwrap(), g, url);
                line_w += gw;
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
    rows: &[(bool, Vec<TableCell>)],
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
            widths[i] = widths[i].max(cell_width(cell));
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
        let link_style = style
            .fg(palette.accent_secondary)
            .add_modifier(Modifier::UNDERLINED);
        let empty_cell: &[CellPart] = &[];
        let cells: Vec<Vec<Vec<CellPart>>> = widths
            .iter()
            .enumerate()
            .map(|(c, &w)| wrap_cell_parts(row.get(c).map_or(empty_cell, Vec::as_slice), w))
            .collect();
        for i in 0..cells.iter().map(Vec::len).max().unwrap_or(1) {
            let mut spans = vec![border()];
            let mut row_links = Vec::new();
            let mut col = 1usize;
            for (cell, &w) in cells.iter().zip(&widths) {
                let parts = cell.get(i).map_or(empty_cell, Vec::as_slice);
                let text_w = cell_width(parts);
                let pad = w.saturating_sub(text_w);
                spans.push(Span::styled(" ".to_string(), style));
                col += 1;
                for (chunk, url) in parts {
                    let cw = chunk.width();
                    if let Some(u) = url {
                        spans.push(Span::styled(chunk.clone(), link_style));
                        push_link_span(&mut row_links, col, col + cw, u);
                    } else {
                        spans.push(Span::styled(chunk.clone(), style));
                    }
                    col += cw;
                }
                spans.push(Span::styled(format!("{} ", " ".repeat(pad)), style));
                col += pad + 1;
                spans.push(border());
                col += 1;
            }
            out.push(Row {
                line: Line::from(spans),
                gutter: 0,
                join: Join::Newline,
                links: row_links,
            });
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
        let rendered = render_markdown(
            "[the docs](https://example.com/p) and <https://a.b/c>",
            80,
            &look(&ThemePalette::dark(true)),
            1,
        );
        let all: String = rendered
            .lines
            .iter()
            .map(|l| l.line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(all, "the docs and https://a.b/c");
        assert_eq!(
            rendered.lines[0].links,
            vec![
                LinkSpan {
                    col_start: 0,
                    col_end: 8,
                    url: "https://example.com/p".to_string(),
                },
                LinkSpan {
                    col_start: 13,
                    col_end: 26,
                    url: "https://a.b/c".to_string(),
                },
            ]
        );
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

    #[test]
    fn links_hide_raw_urls_and_track_exact_cell_ranges_including_tables_and_wrapping() {
        let pal = ThemePalette::dark(true);
        let md = "- Files: [0001_initial.sql](file:///home/andy/0001_initial.sql), [`auth.ts`](file:///home/andy/auth.ts#L10-L20)\n\nSee https://example.com/docs.\n\n| File | Note |\n| --- | --- |\n| [api.ts](file:///home/andy/api.ts) | client |\n";
        let rendered = render_markdown(md, 80, &look(&pal), 1);
        let all = rendered
            .lines
            .iter()
            .map(|r| r.line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !all.contains("(file://"),
            "should not print raw file:// URL:\n{all}"
        );
        assert!(all.contains("0001_initial.sql"), "{all}");
        assert!(all.contains("auth.ts"), "{all}");
        assert!(all.contains("api.ts"), "{all}");

        let list_row = rendered
            .lines
            .iter()
            .find(|r| r.line.to_string().contains("0001_initial.sql"))
            .unwrap();
        assert_eq!(list_row.links.len(), 2);
        assert_eq!(list_row.links[0].url, "file:///home/andy/0001_initial.sql");
        let list_text = list_row.line.to_string();
        let slice_cells = |s: &str, start: u16, end: u16| -> String {
            s.chars()
                .skip(start as usize)
                .take((end - start) as usize)
                .collect()
        };
        assert_eq!(
            slice_cells(
                &list_text,
                list_row.links[0].col_start,
                list_row.links[0].col_end
            ),
            "0001_initial.sql"
        );
        assert_eq!(list_row.links[1].url, "file:///home/andy/auth.ts#L10-L20");

        // Bare URL auto-link trims trailing period.
        let bare_row = rendered
            .lines
            .iter()
            .find(|r| r.line.to_string().contains("https://example.com/docs"))
            .unwrap();
        assert_eq!(bare_row.links.len(), 1);
        assert_eq!(bare_row.links[0].url, "https://example.com/docs");

        // Table cell link preserves exact cell columns.
        let table_row = rendered
            .lines
            .iter()
            .find(|r| r.line.to_string().contains("api.ts"))
            .unwrap();
        assert_eq!(table_row.links.len(), 1);
        assert_eq!(table_row.links[0].url, "file:///home/andy/api.ts");
        let row_str = table_row.line.to_string();
        let before: String = row_str
            .chars()
            .take(table_row.links[0].col_start as usize)
            .collect();
        assert!(before.ends_with("│ "), "{row_str:?}");

        // Wrapped link spans multiple rows cleanly.
        let wrapped = render_markdown(
            "[a very long link label that wraps](https://example.com/wrap)",
            20,
            &look(&pal),
            1,
        );
        assert!(wrapped.lines.len() >= 2);
        assert!(
            wrapped
                .lines
                .iter()
                .all(|r| r.links.len() == 1 && r.links[0].url == "https://example.com/wrap")
        );
    }
}
