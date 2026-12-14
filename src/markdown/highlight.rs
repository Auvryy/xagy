use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, OnceLock};

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;

use crate::theme::ThemePalette;
use crate::theme::contrast::ensure_contrast;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();
static HIGHLIGHT_CACHE: OnceLock<Mutex<VecDeque<CachedHighlight>>> = OnceLock::new();

const MAX_HIGHLIGHT_CACHE_ENTRIES: usize = 64;

#[derive(PartialEq, Eq)]
struct HighlightCacheKey {
    code_hash: u64,
    code_len: usize,
    lang: String,
    theme_name: String,
    is_ansi: bool,
    bg_panel_rgb: (u8, u8, u8),
    fg_primary: Color,
}

struct CachedHighlight {
    key: HighlightCacheKey,
    code: String,
    lines: Vec<Vec<Span<'static>>>,
}

pub fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

pub fn theme_set() -> &'static ThemeSet {
    THEME_SET.get_or_init(ThemeSet::load_defaults)
}

pub fn highlight_code_lines(
    code: &str,
    lang: &str,
    palette: &ThemePalette,
    theme_name: &str,
) -> Vec<Vec<Span<'static>>> {
    let mut hasher = DefaultHasher::new();
    code.hash(&mut hasher);
    let key = HighlightCacheKey {
        code_hash: hasher.finish(),
        code_len: code.len(),
        lang: lang.trim().to_string(),
        theme_name: theme_name.to_string(),
        is_ansi: palette.is_ansi,
        bg_panel_rgb: palette.bg_panel_rgb,
        fg_primary: palette.fg_primary,
    };

    let cache = HIGHLIGHT_CACHE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.iter().rev().find(|e| e.key == key && e.code == code)
    {
        return hit.lines.clone();
    }

    let ss = syntax_set();
    let ts = theme_set();
    let theme = ts
        .themes
        .get(theme_name)
        .or_else(|| ts.themes.get("base16-ocean.dark"))
        .or_else(|| ts.themes.values().next())
        .expect("syntect default themes non-empty");

    let syntax = ss
        .find_syntax_by_token(key.lang.as_str())
        .or_else(|| ss.find_syntax_by_extension(key.lang.as_str()))
        .unwrap_or_else(|| ss.find_syntax_plain_text());

    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut contrast_memo: HashMap<(u8, u8, u8), Color> = HashMap::new();
    let mut out = Vec::new();

    for raw_line in code.lines() {
        let mut with_nl = String::with_capacity(raw_line.len() + 1);
        with_nl.push_str(raw_line);
        with_nl.push('\n');
        let spans = match highlighter.highlight_line(&with_nl, ss) {
            Ok(ranges) => ranges
                .into_iter()
                .filter_map(|(style, text)| {
                    let clean = text.trim_end_matches('\n');
                    if clean.is_empty() {
                        return None;
                    }
                    let rgb = (style.foreground.r, style.foreground.g, style.foreground.b);
                    let fg = if palette.is_ansi {
                        map_rgb_to_ansi(rgb.0, rgb.1, rgb.2)
                    } else {
                        *contrast_memo.entry(rgb).or_insert_with(|| {
                            let (r, g, b) = ensure_contrast(rgb, palette.bg_panel_rgb, 5.2);
                            Color::Rgb(r, g, b)
                        })
                    };
                    let mut st = Style::default().fg(fg);
                    if style.font_style.contains(FontStyle::BOLD) {
                        st = st.add_modifier(Modifier::BOLD);
                    }
                    if style.font_style.contains(FontStyle::ITALIC) {
                        st = st.add_modifier(Modifier::ITALIC);
                    }
                    Some(Span::styled(clean.to_string(), st))
                })
                .collect(),
            Err(_) => vec![Span::styled(
                raw_line.to_string(),
                Style::default().fg(palette.fg_primary),
            )],
        };
        out.push(spans);
    }

    if out.is_empty() {
        out.push(Vec::new());
    }

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_HIGHLIGHT_CACHE_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(CachedHighlight {
            key,
            code: code.to_string(),
            lines: out.clone(),
        });
    }
    out
}

fn map_rgb_to_ansi(r: u8, g: u8, b: u8) -> Color {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max.saturating_sub(min) < 28 {
        if max < 95 {
            return Color::DarkGray;
        } else if max < 185 {
            return Color::Gray;
        }
        return Color::White;
    }
    if r >= g && r >= b {
        if g > 140 {
            Color::Yellow
        } else if b > 140 {
            Color::Magenta
        } else {
            Color::Red
        }
    } else if g >= r && g >= b {
        if b > 140 { Color::Cyan } else { Color::Green }
    } else if g > 140 {
        Color::Cyan
    } else {
        Color::Blue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_cache_preserves_spans_and_separates_palettes() {
        let dark = ThemePalette::dark(true);
        let nord = ThemePalette::from_preset(crate::config::ThemePreset::Nord, false);
        let code = "fn main() {\n    let x = 42;\n}";

        let first = highlight_code_lines(code, "rs", &dark, "base16-ocean.dark");
        let second = highlight_code_lines(code, "rs", &dark, "base16-ocean.dark");
        assert_eq!(first, second);

        let nord_lines = highlight_code_lines(code, "rs", &nord, "base16-ocean.dark");
        assert_eq!(nord_lines.len(), first.len());
    }
}
