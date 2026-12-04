use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::theme::ThemePalette;
use crate::visualizer::engine::VisualizerEngine;

/// The X has escaped gravity: it floats one row above AGY and leaves a shadow on the ground.
const LOGO_X: [&str; 4] = ["▀█▄  ▄█▀", "  ▀██▀  ", "  ▄██▄  ", "▄█▀  ▀█▄"];
const LOGO_SHADOW: &str = "  ▄▄▄▄  ";
const LOGO_AGY: [&str; 4] = [
    "  ▄██▄    ▄█▀▀▀▀█▄  ██    ██",
    "▄█▀  ▀█▄  ██         ▀█▄▄█▀ ",
    "██▄▄▄▄██  ██  ▀▀██     ██   ",
    "██    ██  ▀█▄▄▄▄█▀     ██   ",
];
const LOGO_W: u16 = 38;
const LOGO_H: u16 = 5;
const TAGLINE: &str = "the lighter way to use agy";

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
        for (i, row) in LOGO_X.iter().enumerate() {
            let y = top + i as u16;
            put_str(x, y, row, palette.accent_primary, bg, false, 8, buf);
        }
        let ground = top + LOGO_H - 1;
        put_str(x, ground, LOGO_SHADOW, palette.divider, bg, false, 8, buf);
        for (i, row) in LOGO_AGY.iter().enumerate() {
            let y = top + 1 + i as u16;
            put_str(x + 10, y, row, palette.fg_primary, bg, false, 28, buf);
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
