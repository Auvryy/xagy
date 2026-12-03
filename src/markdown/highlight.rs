use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;

use crate::theme::ThemePalette;
use crate::theme::contrast::ensure_contrast;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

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
    let ss = syntax_set();
    let ts = theme_set();
    let theme = ts
        .themes
        .get(theme_name)
        .or_else(|| ts.themes.get("base16-ocean.dark"))
        .or_else(|| ts.themes.values().next())
        .expect("syntect default themes non-empty");

    let syntax = ss
        .find_syntax_by_token(lang.trim())
        .or_else(|| ss.find_syntax_by_extension(lang.trim()))
        .unwrap_or_else(|| ss.find_syntax_plain_text());

    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut out = Vec::new();

    for raw_line in code.lines() {
        let mut with_nl = raw_line.to_string();
        with_nl.push('\n');
        let spans = match highlighter.highlight_line(&with_nl, ss) {
            Ok(ranges) => ranges
                .into_iter()
                .filter_map(|(style, text)| {
                    let clean = text.trim_end_matches('\n');
                    if clean.is_empty() {
                        return None;
                    }
                    let fg = if palette.is_ansi {
                        map_rgb_to_ansi(style.foreground.r, style.foreground.g, style.foreground.b)
                    } else {
                        let (r, g, b) = ensure_contrast(
                            (style.foreground.r, style.foreground.g, style.foreground.b),
                            palette.bg_panel_rgb,
                            5.2,
                        );
                        Color::Rgb(r, g, b)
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
