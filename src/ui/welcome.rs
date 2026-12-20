use chrono::Local;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::app::activity::Days;
use crate::app::keymap::{Keys, with_current_keys};
use crate::theme::ThemePalette;
use crate::theme::contrast::lerp_rgb;
use crate::ui::activity;
use crate::ui::modals::{put_str, text_width};

// Block letters, two shaded pixels per cell. The A keeps its flat top and crossbar on purpose:
// it must not resemble the arch of Google's Antigravity logo.
const LOGO_X: [&str; 5] = ["██   ██", " ██ ██ ", "  ███  ", " ██ ██ ", "██   ██"];
const LOGO_AGY: [&str; 5] = [
    " █████    ██████   ██    ██",
    "██   ██  ██         ██  ██ ",
    "███████  ██   ███    ████  ",
    "██   ██  ██    ██     ██   ",
    "██   ██   ██████      ██   ",
];
const LOGO_X_W: u16 = 7;
const LOGO_GAP: u16 = 2;
const LOGO_W: u16 = 36;
const LOGO_H: u16 = 5;
const LOGO_LAST_PY: f32 = 9.0;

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

const TAGLINE: &str = "an alternative TUI for agy";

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

/// Fixed grain in 0..1, so the texture never flickers between frames.
fn grain(px: usize, py: usize) -> f32 {
    let mut h = (px as u32).wrapping_mul(0x9E37_79B1) ^ (py as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    (h & 0xFF) as f32 / 255.0
}

fn shade((r, g, b): (u8, u8, u8), k: f32) -> Color {
    let [r, g, b] = [r, g, b].map(|c| (f32::from(c) * k) as u8);
    Color::Rgb(r, g, b)
}

fn x_pixel(palette: &ThemePalette, px: usize, py: usize) -> Color {
    if palette.is_ansi {
        return X_ANSI[py / 2];
    }
    let pos = py as f32 / LOGO_LAST_PY * (X_LEFT.len() - 1) as f32;
    let (i, t) = (pos as usize, pos.fract());
    let next = (i + 1).min(X_LEFT.len() - 1);
    let left = lerp_rgb(X_LEFT[i], X_LEFT[next], t);
    let right = lerp_rgb(X_RIGHT[i], X_RIGHT[next], t);
    let across = px as f32 / (LOGO_X_W - 1) as f32;
    shade(
        vivid(lerp_rgb(left, right, across)),
        1.0 - 0.2 * grain(px, py),
    )
}

fn agy_pixel(palette: &ThemePalette, px: usize, py: usize) -> Color {
    match palette.fg_primary {
        Color::Rgb(r, g, b) => {
            let fade = 0.2 * py as f32 / LOGO_LAST_PY;
            shade((r, g, b), 1.0 - fade - 0.18 * grain(px + 31, py))
        }
        other => other,
    }
}

/// Draw one logo cell, which holds an upper and a lower pixel.
fn put_pixels(
    x: u16,
    y: u16,
    ch: char,
    row: usize,
    color: impl Fn(usize) -> Color,
    bg: Color,
    buf: &mut Buffer,
) {
    let (upper, lower) = (color(row * 2), color(row * 2 + 1));
    let (ch, fg, bg) = match ch {
        '█' if upper == lower => ('█', upper, bg),
        '█' => ('▀', upper, lower),
        '▀' => ('▀', upper, bg),
        '▄' => ('▄', lower, bg),
        _ => return,
    };
    if let Some(c) = buf.cell_mut((x, y)) {
        c.set_char(ch).set_style(Style::default().fg(fg).bg(bg));
    }
}

/// Opening screen: logo, tagline and a few shortcuts, centred over transparent glass.
pub fn render_welcome(
    area: Rect,
    buf: &mut Buffer,
    keys: &Keys,
    days: &Days,
    palette: &ThemePalette,
    connecting: bool,
    spinner_tick: usize,
) {
    if area.width < 28 || area.height < 10 {
        return;
    }

    let bg = palette.bg_base;
    let centered = |w: u16| area.x + area.width.saturating_sub(w) / 2;

    // The graph and a gap. If there is no room for it, one line has to do.
    const FULL: u16 = activity::HEIGHT + 1;
    let today = Local::now().date_naive();
    let room = |h: u16| area.height >= LOGO_H + 8 + h;
    let graph_h = match () {
        () if connecting || days.is_empty() => 0,
        () if room(FULL) && area.width >= 60 => FULL,
        () if room(2) => 2,
        () => 0,
    };

    let sub_y = if area.width >= LOGO_W + 4 && area.height >= LOGO_H + 8 {
        // Logo, gap, tagline, gap, three shortcut lines
        let top = area.y + (area.height - (LOGO_H + 6 + graph_h)) / 2;
        let x = centered(LOGO_W);
        for (i, (x_row, agy_row)) in LOGO_X.iter().zip(LOGO_AGY).enumerate() {
            let y = top + i as u16;
            for (col, ch) in x_row.chars().enumerate() {
                let color = |py| x_pixel(palette, col, py);
                put_pixels(x + col as u16, y, ch, i, color, bg, buf);
            }
            let agy_x = x + LOGO_X_W + LOGO_GAP;
            for (col, ch) in agy_row.chars().enumerate() {
                let color = |py| agy_pixel(palette, col, py);
                put_pixels(agy_x + col as u16, y, ch, i, color, bg, buf);
            }
        }
        top + LOGO_H + 1
    } else {
        let y = (area.y + area.height / 2).saturating_sub(3).max(area.y + 1);
        let style = Style::default().fg(palette.fg_primary).bg(bg);
        let style = style.add_modifier(Modifier::BOLD);
        put_str(buf, centered(7), y, "x a g y", style, 7);
        y + 1
    };

    let tag_x = centered(TAGLINE.len() as u16);
    let style = Style::default().bg(bg);
    let tag_style = style.fg(palette.accent_primary);
    put_str(buf, tag_x, sub_y, TAGLINE, tag_style, 28);

    let graph = Rect {
        y: sub_y + 2,
        height: graph_h,
        ..area
    };
    if graph_h == FULL {
        activity::render(graph, buf, days, today, palette);
    } else if graph_h > 0 {
        let line = activity::summary(days, today);
        let w = text_width(&line).min(area.width);
        put_str(
            buf,
            centered(w),
            graph.y,
            &line,
            style.fg(palette.fg_muted),
            w,
        );
    }

    if connecting {
        const SPIN: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];
        let spin = SPIN[spinner_tick % SPIN.len()];
        let status = format!("{spin} Loading agy…");
        let note = "Please wait… · Ctrl+C to quit";
        let y = sub_y + 2;
        if y < area.bottom().saturating_sub(1) {
            let w = text_width(&status).min(area.width);
            put_str(
                buf,
                centered(w),
                y,
                &status,
                style.fg(palette.warning).add_modifier(Modifier::BOLD),
                w,
            );
        }
        if y + 1 < area.bottom().saturating_sub(1) {
            let w = text_width(note);
            if w <= area.width {
                put_str(buf, centered(w), y + 1, note, style.fg(palette.fg_muted), w);
            }
        }
        return;
    }

    let lines = [
        "@  add a file   ·   /  commands   ·   !  run a command",
        "Ctrl+P  past conversations   ·   Alt+M  model",
        "Ctrl+V  attach an image   ·   /help  all keys",
    ];
    for (y, line) in (sub_y + 2 + graph_h..area.bottom().saturating_sub(1)).zip(lines) {
        let line = with_current_keys(keys, line);
        let width = text_width(&line);
        if width <= area.width {
            let style = style.fg(palette.fg_muted);
            put_str(buf, centered(width), y, &line, style, width);
        }
    }
}
