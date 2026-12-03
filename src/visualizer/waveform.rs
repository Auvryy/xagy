use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::theme::ThemePalette;
use crate::visualizer::engine::VisualizerEngine;

/// Minimalist centered welcome canvas over transparent glass:
/// spaced `x a g y` wordmark and clean quick shortcuts (zero heavy waves or blocks).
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
    let mid_y = area.y + area.height / 2;

    let wordmark = "x a g y";
    let subtitle = "structured acp client";
    let title_y = mid_y.saturating_sub(3).max(area.y + 1);
    let sub_y = title_y + 1;

    let wx = area.x + area.width.saturating_sub(wordmark.len() as u16) / 2;
    put_str(wx, title_y, wordmark, palette.fg_primary, bg, true, 16, buf);

    let sx = area.x + area.width.saturating_sub(subtitle.len() as u16) / 2;
    put_str(
        sx,
        sub_y,
        subtitle,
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
