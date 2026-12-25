//! OSC 8 terminal hyperlinks and hit-rect helpers for clickable links in the conversation.

use std::io::{self, Write};
use std::path::Path;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use unicode_width::UnicodeWidthStr;

use crate::app::tools::uri_of_path;

/// Whether the current terminal safely accepts OSC 8 hyperlinks.
pub fn osc8_enabled() -> bool {
    let term = std::env::var("TERM").unwrap_or_default();
    !matches!(term.as_str(), "dumb" | "linux")
}

/// Remove or split any 1-row link rects covered by an overlay such as a popup or badge.
pub fn subtract_overlay(links: &mut Vec<(String, Rect)>, overlay: Rect) {
    if overlay.width == 0 || overlay.height == 0 || links.is_empty() {
        return;
    }
    let mut updated = Vec::with_capacity(links.len());
    for (url, r) in std::mem::take(links) {
        if r.height == 0
            || r.width == 0
            || r.y < overlay.y
            || r.y >= overlay.bottom()
            || r.right() <= overlay.x
            || r.x >= overlay.right()
        {
            updated.push((url, r));
            continue;
        }
        if overlay.x > r.x {
            updated.push((url.clone(), Rect::new(r.x, r.y, overlay.x - r.x, r.height)));
        }
        if r.right() > overlay.right() {
            updated.push((
                url,
                Rect::new(overlay.right(), r.y, r.right() - overlay.right(), r.height),
            ));
        }
    }
    *links = updated;
}

/// Convert a markdown link URL into a safe OSC 8 URI, or `None` if unsupported/unsafe.
pub fn osc8_uri(raw: &str, cwd: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("mailto:")
    {
        return Some(trimmed.to_string());
    }
    // Skip custom/in-app schemes such as `conversation://` or anchors like `#section`.
    if trimmed.contains("://") || trimmed.starts_with('#') {
        return None;
    }
    let (path_part, fragment) = match trimmed.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (trimmed, None),
    };
    if path_part.is_empty() {
        return None;
    }
    let candidate = Path::new(cwd).join(path_part);
    if candidate.exists() {
        let mut uri = uri_of_path(&candidate.to_string_lossy());
        if let Some(frag) = fragment
            && !frag.is_empty()
        {
            uri.push('#');
            uri.push_str(frag);
        }
        return Some(uri);
    }
    None
}

/// Write OSC 8 hyperlinks for all visible links and clear any rects that were previously linked
/// so stale hyperlinks never linger after scrolling or opening modals.
pub fn sync_osc8_links<W: Write>(
    w: &mut W,
    buf: &Buffer,
    cwd: &str,
    current: &[(String, Rect)],
    previous: &mut Vec<(String, Rect)>,
) -> io::Result<()> {
    let resolved: Vec<(String, Rect)> = current
        .iter()
        .filter_map(|(url, rect)| {
            if rect.width == 0 || rect.height != 1 {
                return None;
            }
            Some((osc8_uri(url, cwd)?, *rect))
        })
        .collect();

    let stale: Vec<Rect> = previous
        .iter()
        .filter(|prev| !resolved.contains(prev))
        .map(|(_, r)| *r)
        .collect();

    if stale.is_empty() && resolved.is_empty() {
        previous.clear();
        return Ok(());
    }

    // Save cursor position & SGR attributes (DECSC).
    w.write_all(b"\x1b7")?;

    for rect in stale {
        write_rect_cells(w, buf, rect, None)?;
    }
    for (uri, rect) in &resolved {
        write_rect_cells(w, buf, *rect, Some(uri))?;
    }

    // Restore cursor position & SGR attributes (DECRC).
    w.write_all(b"\x1b[0m\x1b8")?;
    *previous = resolved;
    Ok(())
}

fn write_rect_cells<W: Write>(
    w: &mut W,
    buf: &Buffer,
    rect: Rect,
    osc8_url: Option<&str>,
) -> io::Result<()> {
    let area = buf.area;
    if rect.height == 0 || rect.width == 0 || rect.y < area.y || rect.y >= area.bottom() {
        return Ok(());
    }
    let start_x = rect.x.max(area.x);
    let end_x = rect.right().min(area.right());
    if start_x >= end_x {
        return Ok(());
    }

    write!(w, "\x1b[{};{}H", rect.y + 1, start_x + 1)?;
    if let Some(url) = osc8_url {
        write!(w, "\x1b]8;;{url}\x1b\\")?;
    }

    let mut last_style: Option<(Color, Color, Modifier)> = None;
    let mut x = start_x;
    while x < end_x {
        let cell = &buf[(x, rect.y)];
        let sym = cell.symbol();
        if sym.is_empty() {
            x += 1;
            continue;
        }
        let style = (cell.fg, cell.bg, cell.modifier);
        if last_style != Some(style) {
            write_sgr(w, cell.fg, cell.bg, cell.modifier)?;
            last_style = Some(style);
        }
        w.write_all(sym.as_bytes())?;
        let step = sym.width().max(1) as u16;
        x = x.saturating_add(step);
    }

    if osc8_url.is_some() {
        w.write_all(b"\x1b]8;;\x1b\\")?;
    }
    w.write_all(b"\x1b[0m")
}

fn write_sgr<W: Write>(w: &mut W, fg: Color, bg: Color, modifier: Modifier) -> io::Result<()> {
    w.write_all(b"\x1b[0")?;
    if modifier.contains(Modifier::BOLD) {
        w.write_all(b";1")?;
    }
    if modifier.contains(Modifier::DIM) {
        w.write_all(b";2")?;
    }
    if modifier.contains(Modifier::ITALIC) {
        w.write_all(b";3")?;
    }
    if modifier.contains(Modifier::UNDERLINED) {
        w.write_all(b";4")?;
    }
    if modifier.contains(Modifier::SLOW_BLINK) {
        w.write_all(b";5")?;
    }
    if modifier.contains(Modifier::RAPID_BLINK) {
        w.write_all(b";6")?;
    }
    if modifier.contains(Modifier::REVERSED) {
        w.write_all(b";7")?;
    }
    if modifier.contains(Modifier::HIDDEN) {
        w.write_all(b";8")?;
    }
    if modifier.contains(Modifier::CROSSED_OUT) {
        w.write_all(b";9")?;
    }
    write_color_sgr(w, fg, true)?;
    write_color_sgr(w, bg, false)?;
    w.write_all(b"m")
}

fn write_color_sgr<W: Write>(w: &mut W, color: Color, is_fg: bool) -> io::Result<()> {
    match color {
        Color::Reset => Ok(()),
        Color::Black => w.write_all(if is_fg { b";30" } else { b";40" }),
        Color::Red => w.write_all(if is_fg { b";31" } else { b";41" }),
        Color::Green => w.write_all(if is_fg { b";32" } else { b";42" }),
        Color::Yellow => w.write_all(if is_fg { b";33" } else { b";43" }),
        Color::Blue => w.write_all(if is_fg { b";34" } else { b";44" }),
        Color::Magenta => w.write_all(if is_fg { b";35" } else { b";45" }),
        Color::Cyan => w.write_all(if is_fg { b";36" } else { b";46" }),
        Color::Gray => w.write_all(if is_fg { b";37" } else { b";47" }),
        Color::DarkGray => w.write_all(if is_fg { b";90" } else { b";100" }),
        Color::LightRed => w.write_all(if is_fg { b";91" } else { b";101" }),
        Color::LightGreen => w.write_all(if is_fg { b";92" } else { b";102" }),
        Color::LightYellow => w.write_all(if is_fg { b";93" } else { b";103" }),
        Color::LightBlue => w.write_all(if is_fg { b";94" } else { b";104" }),
        Color::LightMagenta => w.write_all(if is_fg { b";95" } else { b";105" }),
        Color::LightCyan => w.write_all(if is_fg { b";96" } else { b";106" }),
        Color::White => w.write_all(if is_fg { b";97" } else { b";107" }),
        Color::Indexed(i) => write!(w, ";{};5;{i}", if is_fg { 38 } else { 48 }),
        Color::Rgb(r, g, b) => write!(w, ";{};2;{r};{g};{b}", if is_fg { 38 } else { 48 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;

    #[test]
    fn subtract_overlay_splits_and_removes_rects() {
        let mut links = vec![
            ("a".to_string(), Rect::new(2, 10, 20, 1)),
            ("b".to_string(), Rect::new(2, 5, 10, 1)),
        ];
        subtract_overlay(&mut links, Rect::new(8, 10, 6, 1));
        assert_eq!(
            links,
            vec![
                ("a".to_string(), Rect::new(2, 10, 6, 1)),
                ("a".to_string(), Rect::new(14, 10, 8, 1)),
                ("b".to_string(), Rect::new(2, 5, 10, 1)),
            ]
        );
    }

    #[test]
    fn osc8_uri_rejects_control_chars_and_custom_schemes() {
        assert_eq!(
            osc8_uri("https://example.com/a", "/tmp").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            osc8_uri("file:///tmp/a.rs#L10", "/tmp").as_deref(),
            Some("file:///tmp/a.rs#L10")
        );
        assert_eq!(osc8_uri("https://bad\x1b]0;x", "/tmp"), None);
        assert_eq!(osc8_uri("conversation://abc-123", "/tmp"), None);
        assert_eq!(osc8_uri("#heading", "/tmp"), None);
    }

    #[test]
    fn sync_osc8_links_writes_and_clears_hyperlinks() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 3));
        buf.set_string(
            2,
            1,
            "auth.ts",
            Style::default()
                .fg(Color::Rgb(100, 180, 255))
                .add_modifier(Modifier::UNDERLINED),
        );
        let mut prev = Vec::new();
        let mut out = Vec::new();
        let links = vec![("file:///tmp/auth.ts".to_string(), Rect::new(2, 1, 7, 1))];
        sync_osc8_links(&mut out, &buf, "/tmp", &links, &mut prev).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("\x1b]8;;file:///tmp/auth.ts\x1b\\"), "{s:?}");
        assert!(s.contains("auth.ts"), "{s:?}");
        assert!(s.contains("\x1b]8;;\x1b\\"), "{s:?}");
        assert_eq!(prev.len(), 1);

        // When link disappears, cells are rewritten without OSC 8.
        let mut clear_out = Vec::new();
        sync_osc8_links(&mut clear_out, &buf, "/tmp", &[], &mut prev).unwrap();
        let cs = String::from_utf8(clear_out).unwrap();
        assert!(!cs.contains("\x1b]8;;"), "{cs:?}");
        assert!(cs.contains("auth.ts"), "{cs:?}");
        assert!(prev.is_empty());
    }
}
