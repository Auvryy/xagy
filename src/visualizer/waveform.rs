use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::theme::ThemePalette;
use crate::theme::contrast::lerp_rgb;
use crate::visualizer::engine::VisualizerEngine;

const LOGO_X: [&str; 6] = [
    "██╗  ██╗",
    "╚██╗██╔╝",
    " ╚███╔╝ ",
    " ██╔██╗ ",
    "██╔╝ ██╗",
    "╚═╝  ╚═╝",
];
const LOGO_AGY: [&str; 6] = [
    " █████╗  ██████╗ ██╗   ██╗",
    "██╔══██╗██╔════╝ ╚██╗ ██╔╝",
    "███████║██║  ███╗ ╚████╔╝ ",
    "██╔══██║██║   ██║  ╚██╔╝  ",
    "██║  ██║╚██████╔╝   ██║   ",
    "╚═╝  ╚═╝ ╚═════╝    ╚═╝   ",
];
const LOGO_X_W: u16 = 8;
const LOGO_W: u16 = 34;
const LOGO_H: u16 = 6;

/// Colours down the left and right edge of the X; cells in between are blended.
const X_LEFT: [(u8, u8, u8); 6] = [
    (252, 176, 44),
    (190, 196, 58),
    (112, 196, 82),
    (70, 186, 140),
    (74, 178, 214),
    (104, 184, 252),
];
const X_RIGHT: [(u8, u8, u8); 6] = [
    (246, 92, 56),
    (232, 84, 88),
    (192, 88, 140),
    (140, 100, 196),
    (92, 118, 238),
    (62, 132, 255),
];
/// Same sweep for terminal palettes, one colour per row.
const X_ANSI: [Color; 6] = [
    Color::LightRed,
    Color::Yellow,
    Color::Green,
    Color::Cyan,
    Color::LightBlue,
    Color::Blue,
];

const TAGLINE: &str = "the lighter way to use agy";

/// Blending opposite hues gives grey; restore brightness and saturation, keeping the hue.
fn vivid((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    const MIN_VALUE: f32 = 235.0;
    const MIN_SATURATION: f32 = 0.62;
    let c = [r, g, b].map(f32::from);
    let max = c.iter().copied().fold(1.0, f32::max);
    let min = c.iter().copied().fold(255.0, f32::min);
    let sat = (max - min) / max;
    if sat < 0.02 {
        return (r, g, b);
    }
    let stretch = (MIN_SATURATION / sat).max(1.0);
    let value = max.max(MIN_VALUE);
    let [r, g, b] = c.map(|x| ((1.0 - (max - x) / max * stretch) * value).round() as u8);
    (r, g, b)
}

/// Opening screen: logo, tagline and a few shortcuts, centred over transparent glass.
pub fn render_welcome_canvas(
    area: Rect,
    buf: &mut Buffer,
    _engine: &VisualizerEngine,
    palette: &ThemePalette,
) {
    if area.width < 28 || area.height < 10 {
        return;
    }

    let bg = palette.bg_base;
    let centered = |w: u16| area.x + area.width.saturating_sub(w) / 2;

    let sub_y = if area.width >= LOGO_W + 4 && area.height >= LOGO_H + 8 {
        // Logo, gap, tagline, gap, three shortcut lines
        let top = area.y + (area.height - (LOGO_H + 6)) / 2;
        let x = centered(LOGO_W);
        for (i, (x_row, agy_row)) in LOGO_X.iter().zip(LOGO_AGY).enumerate() {
            let y = top + i as u16;
            for (col, ch) in x_row.chars().enumerate() {
                let fg = if palette.is_ansi {
                    X_ANSI[i]
                } else {
                    let t = col as f32 / (LOGO_X_W - 1) as f32;
                    let (r, g, b) = vivid(lerp_rgb(X_LEFT[i], X_RIGHT[i], t));
                    Color::Rgb(r, g, b)
                };
                if let Some(c) = buf.cell_mut((x + col as u16, y)) {
                    c.set_char(ch).set_style(Style::default().fg(fg).bg(bg));
                }
            }
            let agy_x = x + LOGO_X_W;
            put_str(agy_x, y, agy_row, palette.fg_primary, bg, false, 26, buf);
        }
        top + LOGO_H + 1
    } else {
        let y = (area.y + area.height / 2).saturating_sub(3).max(area.y + 1);
        put_str(
            centered(7),
            y,
            "x a g y",
            palette.fg_primary,
            bg,
            true,
            7,
            buf,
        );
        y + 1
    };

    let tag_x = centered(TAGLINE.len() as u16);
    put_str(
        tag_x,
        sub_y,
        TAGLINE,
        palette.accent_primary,
        bg,
        false,
        28,
        buf,
    );

    let lines = [
        "@file  attach context   ·   /model  switch model & effort",
        "Ctrl+V  attach image    ·   Ctrl+Shift+V  paste text",
        "/usage  tokens & quota  ·   /settings  agy prefs  ·  Ctrl+P  sessions",
    ];
    for (i, line) in lines.iter().enumerate() {
        let y = (sub_y + 2 + i as u16).min(area.y + area.height.saturating_sub(2));
        let lw = line
            .chars()
            .count()
            .min(area.width.saturating_sub(4) as usize);
        let lx = area.x + area.width.saturating_sub(lw as u16) / 2;
        put_str(lx, y, line, palette.fg_muted, bg, false, lw, buf);
    }
}

#[allow(clippy::too_many_arguments)]
fn put_str(
    x: u16,
    y: u16,
    s: &str,
    fg: Color,
    bg: Color,
    is_bold: bool,
    max_w: usize,
    buf: &mut Buffer,
) {
    for (i, ch) in s.chars().take(max_w).enumerate() {
        if let Some(c) = buf.cell_mut((x + i as u16, y)) {
            let mut st = Style::default().fg(fg).bg(bg);
            if is_bold {
                st = st.add_modifier(Modifier::BOLD);
            }
            c.set_char(ch).set_style(st);
        }
    }
}
