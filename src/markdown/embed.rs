//! Expand local `<agent-embed ... />` HTML artifacts into Markdown before rendering.

use std::borrow::Cow;
use std::path::{Component, PathBuf};

use crate::app::tools::{path_of_uri, uri_of_path};

pub const MAX_EMBED_BYTES: u64 = 512 * 1024;

/// Expand `<agent-embed>` tags outside code fences and inline backtick spans.
pub fn expand_agent_embeds(raw: &str) -> Cow<'_, str> {
    if !raw
        .as_bytes()
        .windows(12)
        .any(|w| w.eq_ignore_ascii_case(b"<agent-embed"))
    {
        return Cow::Borrowed(raw);
    }

    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut changed = false;
    let mut i = 0usize;
    let mut at_line_start = true;
    let mut fence: Option<(u8, usize)> = None;
    let mut inline_ticks: Option<usize> = None;

    while i < bytes.len() {
        // Track fenced code blocks at the start of lines (up to 3 leading spaces).
        if at_line_start {
            let line_end = raw[i..].find('\n').map_or(bytes.len(), |off| i + off + 1);
            let line = &raw[i..line_end];
            let trimmed = line.trim_start_matches(' ');
            let lead = line.len() - trimmed.len();
            if lead <= 3 {
                let tb = trimmed.as_bytes();
                if let Some((fc, flen)) = fence {
                    let count = tb.iter().take_while(|&&b| b == fc).count();
                    if count >= flen && trimmed[count..].trim().is_empty() {
                        fence = None;
                        out.push_str(line);
                        i = line_end;
                        continue;
                    }
                } else if tb.starts_with(b"```") || tb.starts_with(b"~~~") {
                    let fc = tb[0];
                    let count = tb.iter().take_while(|&&b| b == fc).count();
                    if count >= 3 {
                        fence = Some((fc, count));
                        inline_ticks = None;
                        out.push_str(line);
                        i = line_end;
                        continue;
                    }
                }
            }
            if fence.is_some() {
                out.push_str(line);
                i = line_end;
                continue;
            }
            at_line_start = false;
        }

        if bytes[i] == b'\n' {
            out.push('\n');
            i += 1;
            at_line_start = true;
            continue;
        }

        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            match inline_ticks {
                Some(open) if open == run => inline_ticks = None,
                None => inline_ticks = Some(run),
                Some(_) => {}
            }
            out.push_str(&raw[i..i + run]);
            i += run;
            continue;
        }

        if inline_ticks.is_none()
            && bytes[i] == b'<'
            && bytes
                .get(i..i + 12)
                .is_some_and(|w| w.eq_ignore_ascii_case(b"<agent-embed"))
            && bytes
                .get(i + 12)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
            && let Some((end, replacement)) = try_parse_embed(&raw[i..])
        {
            changed = true;
            if !out.is_empty() && !out.ends_with("\n\n") {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push_str(&replacement);
            out.push_str("\n\n");
            i += end;
            at_line_start = i > 0 && bytes[i - 1] == b'\n';
            continue;
        }

        let ch = raw[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(raw)
    }
}

fn try_parse_embed(slice: &str) -> Option<(usize, String)> {
    let tag_end = find_tag_end(slice)?;
    let open_tag = &slice[..=tag_end];
    let inner = open_tag
        .strip_prefix('<')
        .unwrap_or(open_tag)
        .strip_suffix('>')
        .unwrap_or(open_tag);
    let self_closing = inner.trim_end().ends_with('/');
    let attr_str = inner
        .get(11..)
        .unwrap_or("")
        .trim_end()
        .trim_end_matches('/');

    let mut total_end = tag_end + 1;
    if !self_closing && let Some(close_off) = find_close_tag(&slice[total_end..], "agent-embed") {
        total_end += close_off;
    }

    let attrs = parse_attrs(attr_str);
    let src = attr_value(&attrs, &["src", "path", "href"]).unwrap_or("");
    let title = attr_value(&attrs, &["title"]).unwrap_or("");
    let rendered = render_embed(src, title);
    Some((total_end, rendered))
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
        i += 1;
    }
    None
}

fn find_close_tag(s: &str, name: &str) -> Option<usize> {
    let needle = format!("</{name}");
    let nb = needle.as_bytes();
    let sb = s.as_bytes();
    let mut i = 0usize;
    while i + nb.len() <= sb.len() {
        if sb[i..i + nb.len()].eq_ignore_ascii_case(nb)
            && sb
                .get(i + nb.len())
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
            && let Some(end) = find_tag_end(&s[i..])
        {
            return Some(i + end + 1);
        }
        i += 1;
    }
    None
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if name_start == i {
            i += 1;
            continue;
        }
        let name = s[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let val = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let vs = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let v = &s[vs..i];
                if i < bytes.len() {
                    i += 1;
                }
                decode_entities(v)
            } else {
                let vs = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                decode_entities(&s[vs..i])
            }
        } else {
            String::new()
        };
        attrs.push((name, val));
    }
    attrs
}

fn attr_value<'a>(attrs: &'a [(String, String)], keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        attrs
            .iter()
            .find(|(ak, av)| ak == k && !av.trim().is_empty())
            .map(|(_, av)| av.trim())
    })
}

enum EmbedPathError {
    Blocked,
    Missing(String),
}

fn resolve_local_html_path(src: &str) -> Result<PathBuf, EmbedPathError> {
    let trimmed = src.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(EmbedPathError::Blocked);
    }
    let lower = trimmed.to_ascii_lowercase();
    for bad in [
        "http://",
        "https://",
        "data:",
        "javascript:",
        "mailto:",
        "ftp://",
    ] {
        if lower.starts_with(bad) {
            return Err(EmbedPathError::Blocked);
        }
    }
    let path = if lower.starts_with("file://") {
        let rest = &trimmed[7..];
        let auth = rest.split('/').next().unwrap_or("");
        if !auth.is_empty() && !auth.eq_ignore_ascii_case("localhost") {
            return Err(EmbedPathError::Blocked);
        }
        let without_auth = if auth.eq_ignore_ascii_case("localhost") {
            format!("file://{}", &rest[auth.len()..])
        } else {
            trimmed.to_string()
        };
        path_of_uri(&without_auth)
    } else {
        PathBuf::from(trimmed)
    };
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(EmbedPathError::Blocked);
    }
    let is_html = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    if !is_html {
        return Err(EmbedPathError::Blocked);
    }
    if !path.is_file() {
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(trimmed)
            .to_string();
        return Err(EmbedPathError::Missing(label));
    }
    Ok(path)
}

fn render_embed(src: &str, title_attr: &str) -> String {
    let path = match resolve_local_html_path(src) {
        Ok(p) => p,
        Err(EmbedPathError::Blocked) => {
            return "> **Embedded widget blocked**: only local HTML files are supported"
                .to_string();
        }
        Err(EmbedPathError::Missing(label)) => {
            return format!("> **Embedded widget unavailable**: {label}");
        }
    };
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("widget.html");
    let file_uri = uri_of_path(&path.to_string_lossy());

    // Matches agy 1.6.2+: prefer a sibling `.md` file saved next to the `.html` widget.
    let sibling_md = path.with_extension("md");
    if let Ok(md_meta) = std::fs::metadata(&sibling_md)
        && md_meta.is_file()
        && md_meta.len() <= MAX_EMBED_BYTES
        && let Ok(md_bytes) = std::fs::read(&sibling_md)
        && md_bytes.len() as u64 <= MAX_EMBED_BYTES
    {
        let md_body = String::from_utf8_lossy(&md_bytes).trim().to_string();
        let mut parts = Vec::new();
        if !title_attr.is_empty() {
            parts.push(format!("> **{title_attr}**"));
        }
        if !md_body.is_empty() {
            parts.push(md_body);
        }
        parts.push(format!("> Source: [{filename}]({file_uri})"));
        return parts.join("\n\n");
    }

    let meta = match std::fs::metadata(&path) {
        Ok(m) if m.is_file() => m,
        _ => return format!("> **Embedded widget unavailable**: {filename}"),
    };
    if meta.len() > MAX_EMBED_BYTES {
        return format!("> **Embedded widget too large**: {filename} exceeds 512 KB");
    }
    let raw_bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => return format!("> **Embedded widget unavailable**: {filename}"),
    };
    if raw_bytes.len() as u64 > MAX_EMBED_BYTES {
        return format!("> **Embedded widget too large**: {filename} exceeds 512 KB");
    }
    let html = String::from_utf8_lossy(&raw_bytes);

    if is_interactive_html(&html) {
        let html_title = extract_html_title(&html);
        let label = if !title_attr.is_empty() {
            title_attr
        } else if !html_title.is_empty() {
            html_title.as_str()
        } else {
            filename
        };
        return format!(
            "> **Interactive widget**: {label}\n> Open in browser: [{filename}]({file_uri})"
        );
    }

    let body = html_to_markdown(&html);
    let mut parts = Vec::new();
    if !title_attr.is_empty() {
        parts.push(format!("> **{title_attr}**"));
    }
    if !body.is_empty() {
        parts.push(body);
    }
    parts.push(format!("> Source: [{filename}]({file_uri})"));
    parts.join("\n\n")
}

/// Detect scripts, canvases, forms, embedded frames, media, or inline event handlers.
pub fn is_interactive_html(html: &str) -> bool {
    let stripped = strip_html_comments(html);
    let bytes = stripped.as_bytes();
    let interactive_tags: &[&[u8]] = &[
        b"script",
        b"canvas",
        b"form",
        b"input",
        b"button",
        b"select",
        b"textarea",
        b"iframe",
        b"audio",
        b"video",
    ];
    let event_attrs: &[&str] = &[
        "onclick",
        "onchange",
        "oninput",
        "onsubmit",
        "onkeydown",
        "onmousedown",
    ];
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end) = find_tag_end(&stripped[i..])
        {
            let tag = &stripped[i + 1..i + end];
            let trimmed = tag.trim_start();
            if !trimmed.starts_with('/') && !trimmed.starts_with('!') {
                let tb = trimmed.as_bytes();
                let name_end = tb
                    .iter()
                    .position(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>')
                    .unwrap_or(tb.len());
                let name = &tb[..name_end];
                if interactive_tags
                    .iter()
                    .any(|t| name.eq_ignore_ascii_case(t))
                {
                    return true;
                }
                let lower = trimmed.to_ascii_lowercase();
                for ev in event_attrs {
                    if has_event_attr(&lower, ev) {
                        return true;
                    }
                }
            }
            i += end + 1;
            continue;
        }
        i += 1;
    }
    false
}

fn has_event_attr(lower_tag: &str, attr: &str) -> bool {
    let bytes = lower_tag.as_bytes();
    let ab = attr.as_bytes();
    let mut i = 0usize;
    while i + ab.len() <= bytes.len() {
        if &bytes[i..i + ab.len()] == ab
            && i > 0
            && bytes[i - 1].is_ascii_whitespace()
            && lower_tag[i + ab.len()..].trim_start().starts_with('=')
        {
            return true;
        }
        i += 1;
    }
    false
}

fn strip_html_comments(html: &str) -> Cow<'_, str> {
    if !html.contains("<!--") {
        return Cow::Borrowed(html);
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start + 4..].find("-->") {
            Some(end) => rest = &rest[start + 4 + end + 3..],
            None => return Cow::Owned(out),
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn extract_html_title(html: &str) -> String {
    let stripped = strip_html_comments(html);
    let lower = stripped.to_ascii_lowercase();
    let Some(start) = lower.find("<title") else {
        return String::new();
    };
    let Some(gt) = find_tag_end(&stripped[start..]) else {
        return String::new();
    };
    let body_start = start + gt + 1;
    let Some(close) = find_close_tag(&stripped[body_start..], "title") else {
        return String::new();
    };
    let close_start = stripped[body_start..body_start + close]
        .to_ascii_lowercase()
        .rfind("</title")
        .unwrap_or(close);
    decode_entities(stripped[body_start..body_start + close_start].trim())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Convert static HTML into readable Markdown (headings, lists, links, code, and GFM tables).
pub fn html_to_markdown(html: &str) -> String {
    let stripped = strip_html_comments(html);
    let s = stripped.as_ref();
    let mut out = String::new();
    let mut skip_until: Option<&'static str> = None;
    let mut in_pre = false;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut link_stack: Vec<Option<String>> = Vec::new();
    let mut blockquote_depth = 0usize;
    let mut in_table = false;
    let mut table_rows: Vec<(bool, Vec<String>)> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_row_head = false;
    let mut in_cell = false;
    let mut current_cell = String::new();

    let push_text = |out: &mut String,
                     current_cell: &mut String,
                     in_cell: bool,
                     in_pre: bool,
                     blockquote_depth: usize,
                     text: &str| {
        if text.is_empty() {
            return;
        }
        if in_cell {
            current_cell.push_str(text);
        } else if in_pre {
            out.push_str(text);
        } else {
            let collapsed = collapse_inline_ws(text);
            if collapsed.trim().is_empty()
                && (out.is_empty() || out.ends_with('\n') || out.ends_with(' '))
            {
                return;
            }
            if out.ends_with('\n') && blockquote_depth > 0 {
                for _ in 0..blockquote_depth {
                    out.push_str("> ");
                }
            }
            if out.ends_with('\n') {
                out.push_str(collapsed.trim_start());
            } else {
                out.push_str(&collapsed);
            }
        }
    };

    let mut i = 0usize;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if let Some(close_name) = skip_until {
            if let Some(off) = find_close_tag(&s[i..], close_name) {
                i += off;
                skip_until = None;
                continue;
            } else {
                break;
            }
        }
        if bytes[i] == b'<'
            && let Some(end) = find_tag_end(&s[i..])
        {
            let tag = &s[i + 1..i + end];
            let trimmed = tag.trim();
            i += end + 1;
            if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
                continue;
            }
            let is_close = trimmed.starts_with('/');
            let body = if is_close {
                trimmed[1..].trim_start()
            } else {
                trimmed.trim_end_matches('/').trim()
            };
            let name_end = body
                .bytes()
                .position(|b| b.is_ascii_whitespace() || b == b'/')
                .unwrap_or(body.len());
            let name = body[..name_end].to_ascii_lowercase();
            let attr_part = &body[name_end..];

            if !is_close && matches!(name.as_str(), "head" | "style" | "script" | "noscript") {
                skip_until = Some(match name.as_str() {
                    "head" => "head",
                    "style" => "style",
                    "script" => "script",
                    _ => "noscript",
                });
                continue;
            }

            match (is_close, name.as_str()) {
                (false, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                    let level = name[1..].parse::<usize>().unwrap_or(1);
                    ensure_blank_line(&mut out);
                    out.push_str(&"#".repeat(level));
                    out.push(' ');
                }
                (true, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                    ensure_blank_line(&mut out);
                }
                (false, "p" | "div" | "section" | "article") if !in_cell => {
                    ensure_blank_line(&mut out);
                }
                (true, "p" | "div" | "section" | "article") if !in_cell => {
                    ensure_blank_line(&mut out);
                }
                (false, "br") => {
                    if in_cell {
                        current_cell.push(' ');
                    } else {
                        out.push('\n');
                    }
                }
                (false, "hr") => {
                    ensure_blank_line(&mut out);
                    out.push_str("---\n\n");
                }
                (false, "blockquote") => {
                    ensure_blank_line(&mut out);
                    blockquote_depth += 1;
                }
                (true, "blockquote") => {
                    blockquote_depth = blockquote_depth.saturating_sub(1);
                    ensure_blank_line(&mut out);
                }
                (false | true, "strong" | "b") => {
                    push_text(
                        &mut out,
                        &mut current_cell,
                        in_cell,
                        in_pre,
                        blockquote_depth,
                        "**",
                    );
                }
                (false | true, "em" | "i") => {
                    push_text(
                        &mut out,
                        &mut current_cell,
                        in_cell,
                        in_pre,
                        blockquote_depth,
                        "*",
                    );
                }
                (false, "pre") => {
                    ensure_blank_line(&mut out);
                    out.push_str("```\n");
                    in_pre = true;
                }
                (true, "pre") => {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("```\n\n");
                    in_pre = false;
                }
                (false | true, "code") if !in_pre => {
                    push_text(
                        &mut out,
                        &mut current_cell,
                        in_cell,
                        in_pre,
                        blockquote_depth,
                        "`",
                    );
                }
                (false, "a") => {
                    let attrs = parse_attrs(attr_part);
                    let href = attr_value(&attrs, &["href"]).map(str::to_string);
                    link_stack.push(href);
                    push_text(
                        &mut out,
                        &mut current_cell,
                        in_cell,
                        in_pre,
                        blockquote_depth,
                        "[",
                    );
                }
                (true, "a") => {
                    if let Some(href) = link_stack.pop().flatten() {
                        push_text(
                            &mut out,
                            &mut current_cell,
                            in_cell,
                            in_pre,
                            blockquote_depth,
                            &format!("]({href})"),
                        );
                    } else {
                        push_text(
                            &mut out,
                            &mut current_cell,
                            in_cell,
                            in_pre,
                            blockquote_depth,
                            "]",
                        );
                    }
                }
                (false, "ul") => {
                    ensure_newline(&mut out);
                    list_stack.push(None);
                }
                (false, "ol") => {
                    ensure_newline(&mut out);
                    list_stack.push(Some(1));
                }
                (true, "ul" | "ol") => {
                    list_stack.pop();
                    ensure_blank_line(&mut out);
                }
                (false, "li") => {
                    ensure_newline(&mut out);
                    let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                    match list_stack.last_mut() {
                        Some(Some(n)) => {
                            out.push_str(&format!("{indent}{n}. "));
                            *n += 1;
                        }
                        _ => out.push_str(&format!("{indent}- ")),
                    }
                }
                (true, "li") => {
                    ensure_newline(&mut out);
                }
                (false, "table") => {
                    ensure_blank_line(&mut out);
                    in_table = true;
                    table_rows.clear();
                    current_row.clear();
                    current_row_head = false;
                }
                (true, "table") => {
                    if in_cell {
                        current_row.push(clean_cell(&current_cell));
                        current_cell.clear();
                        in_cell = false;
                    }
                    if !current_row.is_empty() {
                        table_rows.push((current_row_head, std::mem::take(&mut current_row)));
                    }
                    if !table_rows.is_empty() {
                        out.push_str(&format_gfm_table(&table_rows));
                        out.push_str("\n\n");
                    }
                    in_table = false;
                    table_rows.clear();
                }
                (false, "tr") if in_table => {
                    current_row.clear();
                    current_row_head = false;
                }
                (true, "tr") if in_table => {
                    if in_cell {
                        current_row.push(clean_cell(&current_cell));
                        current_cell.clear();
                        in_cell = false;
                    }
                    if !current_row.is_empty() {
                        table_rows.push((current_row_head, std::mem::take(&mut current_row)));
                    }
                }
                (false, "th" | "td") if in_table => {
                    if name == "th" {
                        current_row_head = true;
                    }
                    in_cell = true;
                    current_cell.clear();
                }
                (true, "th" | "td") if in_table && in_cell => {
                    current_row.push(clean_cell(&current_cell));
                    current_cell.clear();
                    in_cell = false;
                }
                _ => {}
            }
            continue;
        }

        let next_lt = s[i..].find('<').map_or(s.len(), |off| i + off);
        let text = decode_entities(&s[i..next_lt]);
        push_text(
            &mut out,
            &mut current_cell,
            in_cell,
            in_pre,
            blockquote_depth,
            &text,
        );
        i = next_lt.max(i + 1);
    }

    collapse_blank_lines(&out).trim().to_string()
}

fn ensure_newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn ensure_blank_line(out: &mut String) {
    if out.is_empty() {
        return;
    }
    if out.ends_with("\n\n") {
        return;
    }
    if out.ends_with('\n') {
        out.push('\n');
    } else {
        out.push_str("\n\n");
    }
}

fn collapse_inline_ws(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_ws = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn clean_cell(raw: &str) -> String {
    collapse_inline_ws(raw).trim().replace('|', "\\|")
}

fn format_gfm_table(rows: &[(bool, Vec<String>)]) -> String {
    let cols = rows.iter().map(|(_, r)| r.len()).max().unwrap_or(0);
    if cols == 0 {
        return String::new();
    }
    let mut out = Vec::new();
    let pad_row = |r: &[String]| {
        let mut cells: Vec<&str> = r.iter().map(String::as_str).collect();
        cells.resize(cols, "");
        format!("| {} |", cells.join(" | "))
    };
    let sep = format!("| {} |", vec!["---"; cols].join(" | "));
    out.push(pad_row(&rows[0].1));
    out.push(sep);
    for (_, r) in &rows[1..] {
        out.push(pad_row(r));
    }
    out.join("\n")
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blanks = 0usize;
    for line in s.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            blanks += 1;
            if blanks <= 1 {
                out.push('\n');
            }
        } else {
            blanks = 0;
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push_str(&rest[amp..]);
            return out;
        };
        if semi > 10 {
            out.push('&');
            rest = after;
            continue;
        }
        let ent = &after[..semi];
        let decoded = match ent {
            "amp" => Some('&'.to_string()),
            "lt" => Some('<'.to_string()),
            "gt" => Some('>'.to_string()),
            "quot" => Some('"'.to_string()),
            "apos" => Some('\''.to_string()),
            "nbsp" => Some(' '.to_string()),
            "mdash" => Some('—'.to_string()),
            "ndash" => Some('–'.to_string()),
            "hellip" => Some('…'.to_string()),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            }
            _ if ent.starts_with('#') => ent[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
            _ => None,
        };
        match decoded {
            Some(ch) => {
                out.push_str(&ch);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xagy_embed_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn expands_static_html_table_and_preserves_code_blocks() {
        let dir = temp_dir("static");
        let html_path = dir.join("summary.html");
        std::fs::write(
            &html_path,
            "<html><head><title>Ignored</title><style>body{color:red}</style></head>\
             <body><h1>Metrics &amp; Status</h1>\
             <p>All <strong>checks</strong> passed.</p>\
             <ul><li>Unit &lt;ok&gt;</li><li>Lint</li></ul>\
             <table><tr><th>Name</th><th>Value</th></tr>\
             <tr><td>Latency</td><td>12ms</td></tr></table></body></html>",
        )
        .unwrap();
        let uri = uri_of_path(&html_path.to_string_lossy());
        let raw = format!(
            "Before\n\n<agent-embed src=\"{uri}\" title=\"Summary\" />\n\n\
             ```html\n<agent-embed src=\"{uri}\" />\n```\n\n\
             Inline `<agent-embed src=\"{uri}\" />` stays literal."
        );
        let expanded = expand_agent_embeds(&raw);
        assert!(expanded.contains("# Metrics & Status"));
        assert!(expanded.contains("All **checks** passed."));
        assert!(expanded.contains("- Unit <ok>"));
        assert!(expanded.contains("| Name | Value |"));
        assert!(expanded.contains("| --- | --- |"));
        assert!(expanded.contains("| Latency | 12ms |"));
        assert!(expanded.contains(&format!("Source: [summary.html]({uri})")));
        assert!(expanded.contains(&format!("```html\n<agent-embed src=\"{uri}\" />\n```")));
        assert!(expanded.contains(&format!(
            "Inline `<agent-embed src=\"{uri}\" />` stays literal."
        )));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_interactive_html_as_widget_notice_and_blocks_unsafe_sources() {
        let dir = temp_dir("interactive");
        let script_path = dir.join("chart.html");
        std::fs::write(
            &script_path,
            "<html><head><title>Perf Chart</title></head><body><canvas id=\"c\"></canvas><script>draw()</script></body></html>",
        )
        .unwrap();
        let txt_path = dir.join("note.txt");
        std::fs::write(&txt_path, "plain text").unwrap();
        let big_path = dir.join("big.html");
        let f = std::fs::File::create(&big_path).unwrap();
        f.set_len(MAX_EMBED_BYTES + 1).unwrap();

        let script_uri = uri_of_path(&script_path.to_string_lossy());
        let interactive_src = format!("<agent-embed src=\"{script_uri}\"></agent-embed>");
        let interactive = expand_agent_embeds(&interactive_src);
        assert!(interactive.contains("**Interactive widget**: Perf Chart"));
        assert!(interactive.contains(&format!("[chart.html]({script_uri})")));

        let remote = expand_agent_embeds("<agent-embed src=\"https://example.com/a.html\" />");
        assert!(remote.contains("blocked"));
        let traversal = expand_agent_embeds("<agent-embed src=\"/tmp/../etc/a.html\" />");
        assert!(traversal.contains("blocked"));
        let non_html_src = format!("<agent-embed src=\"{}\" />", txt_path.display());
        let non_html = expand_agent_embeds(&non_html_src);
        assert!(non_html.contains("blocked"));
        let missing_src = format!(
            "<agent-embed src=\"{}\" />",
            dir.join("missing.html").display()
        );
        let missing = expand_agent_embeds(&missing_src);
        assert!(missing.contains("unavailable"));
        let too_big_src = format!("<agent-embed src=\"{}\" />", big_path.display());
        let too_big = expand_agent_embeds(&too_big_src);
        assert!(too_big.contains("too large"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefers_sibling_markdown_file_for_agent_embed() {
        let dir = temp_dir("sibling-md");
        let html_path = dir.join("report.html");
        let md_path = dir.join("report.md");
        std::fs::write(
            &html_path,
            "<html><body><canvas></canvas><script>render()</script></body></html>",
        )
        .unwrap();
        std::fs::write(&md_path, "## Benchmark\n\n- Throughput: **980 req/s**").unwrap();

        let uri = uri_of_path(&html_path.to_string_lossy());
        let raw = format!("<agent-embed src=\"{uri}\" title=\"Bench\" />");
        let expanded = expand_agent_embeds(&raw);
        assert!(expanded.contains("> **Bench**"));
        assert!(expanded.contains("## Benchmark"));
        assert!(expanded.contains("- Throughput: **980 req/s**"));
        assert!(expanded.contains(&format!("Source: [report.html]({uri})")));
        assert!(!expanded.contains("Interactive widget"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
