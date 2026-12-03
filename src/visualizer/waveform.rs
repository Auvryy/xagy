use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::theme::ThemePalette;
use crate::theme::contrast::rgb;
use crate::visualizer::engine::VisualizerEngine;

#[inline]
fn braille_bit(dx: usize, dy: usize) -> u8 {
    match (dx, dy) {
        (0, 0) => 0x01,
        (0, 1) => 0x02,
        (0, 2) => 0x04,
        (1, 0) => 0x08,
        (1, 1) => 0x10,
        (1, 2) => 0x20,
        (0, 3) => 0x40,
        (1, 3) => 0x80,
        _ => 0,
    }
}

#[inline]
fn braille_char(mask: u8) -> char {
    char::from_u32(0x2800 + mask as u32).unwrap_or(' ')
}

/// Minimalist centered welcome canvas over transparent glass:
/// spaced `x a g y` wordmark, silky Braille Harmonic Pulse Ribbon, and quiet quick hints.
pub fn render_welcome_canvas(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
) {
    if area.width < 28 || area.height < 10 {
        return;
    }

    let bg = palette.bg_base;
    let mid_y = area.y + area.height / 2;

    // 1. Minimalist spaced wordmark above the ribbon
    let wordmark = "x a g y";
    let subtitle = "structured acp client";
    let title_y = mid_y.saturating_sub(5).max(area.y + 1);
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

    // 2. Graceful 7-row Braille Harmonic Pulse Ribbon centered in glass
    let wave_h = 7u16.min(area.height.saturating_sub(6));
    let wave_w = area.width.saturating_sub(10).min(78);
    if wave_h >= 3 && wave_w >= 20 {
        let wave_area = Rect {
            x: area.x + (area.width - wave_w) / 2,
            y: mid_y.saturating_sub(wave_h / 2),
            width: wave_w,
            height: wave_h,
        };
        render_harmonic_ribbon(wave_area, buf, engine, palette, 3);
    }

    // 3. Quiet, readable quick hints underneath with generous breathing room
    let hints = "@file  attach    ·    /plan  plan first    ·    Ctrl+P  sessions";
    let hint_y = (mid_y + wave_h / 2 + 2).min(area.y + area.height.saturating_sub(2));
    let hw = hints
        .chars()
        .count()
        .min(area.width.saturating_sub(4) as usize);
    let hx = area.x + area.width.saturating_sub(hw as u16) / 2;
    put_str(hx, hint_y, hints, palette.fg_muted, bg, false, hw, buf);
}

/// Sleek 5-6 row Braille Harmonic Pulse Ribbon for the right sidebar slot (zero solid blocks).
pub fn render_pulse_mini(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
) {
    if area.width < 12 || area.height < 3 {
        return;
    }
    render_harmonic_ribbon(area, buf, engine, palette, 2);
}

/// Full-screen minimalist Braille Aurora Wave (`[v]` mode).
pub fn render_pulse_full(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
) {
    let bg = palette.bg_base;
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(' ').set_style(Style::default().bg(bg));
            }
        }
    }

    let wave_area = Rect {
        x: area.x.saturating_add(2),
        y: area.y.saturating_add(2),
        width: area.width.saturating_sub(4),
        height: area.height.saturating_sub(4),
    };
    render_harmonic_ribbon(wave_area, buf, engine, palette, 5);

    if area.width >= 40 && area.height >= 8 {
        put_str(
            area.x + 2,
            area.y + 1,
            "xagy · pulse",
            palette.fg_primary,
            bg,
            true,
            24,
            buf,
        );
        let footer = format!(
            "{:.1} t/s · peak {:.1} · [v] cycle · [g] glass · [Esc] return",
            engine.tok_per_sec, engine.peak_tok_per_sec
        );
        put_str(
            area.x + 2,
            area.y + area.height - 2,
            &footer,
            palette.fg_muted,
            bg,
            false,
            area.width.saturating_sub(4) as usize,
            buf,
        );
    }
}

/// Sub-pixel 2x4 Braille multi-strand harmonic sine ribbon with Gaussian taper,
/// smooth amplitude modulation, and traveling pulse crests — zero solid blocks.
fn render_harmonic_ribbon(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
    strands: usize,
) {
    if area.width < 8 || area.height < 2 {
        return;
    }

    let w = area.width as usize;
    let h = area.height as usize;
    let bx_max = w * 2;
    let by_max = h * 4;
    let mid_y = (by_max as f32 - 1.0) * 0.5;
    let half_span = mid_y.max(1.0);

    let t = engine.time_sec as f32;
    let phase = engine.disk_phase as f32;
    let energy = engine.energy.clamp(0.12, 1.2);
    let flare = engine.flare.clamp(0.0, 1.0);
    let amp_boost = (0.38 + energy * 0.50 + flare * 0.18).clamp(0.35, 0.94);

    let mut masks = vec![0u8; w * h];
    let mut grad_sum = vec![0.0_f32; w * h];
    let mut grad_cnt = vec![0u16; w * h];
    let mut bold = vec![false; w * h];

    for strand in 0..strands {
        let s_f = strand as f32;
        let freq = 2.1 + s_f * 0.85;
        let speed = 1.4 + s_f * 0.55;
        let phase_off = s_f * 1.15;
        let strand_scale = 1.0 - s_f * 0.14;
        let strand_grad = if strands <= 1 {
            0.7
        } else {
            1.0 - (s_f / (strands as f32 - 1.0)) * 0.85
        };

        for bx in 0..bx_max {
            let u = (bx as f32 / (bx_max.saturating_sub(1).max(1)) as f32) * 2.0 - 1.0;
            // Smooth Gaussian envelope so ends feather cleanly into empty space
            let env = (-u * u * 2.35).exp();

            // Traveling ripple boost from tool calls
            let mut ripple_boost = 0.0_f32;
            for rip in &engine.ripples {
                let d = ((u.abs() * 2.5) - (rip.radius - 1.05)).abs();
                if d < 0.35 {
                    ripple_boost += (1.0 - d / 0.35) * rip.intensity * 0.35;
                }
            }

            let wave = (u * std::f32::consts::PI * freq - phase * speed + phase_off).sin() * 0.68
                + (u * std::f32::consts::PI * (freq * 1.9) + t * 0.9 + phase_off).cos() * 0.32;

            let y_f =
                mid_y + wave * half_span * amp_boost * strand_scale * env * (1.0 + ripple_boost);
            let by = y_f.round().clamp(0.0, (by_max - 1) as f32) as usize;

            let cell_x = bx / 2;
            let cell_y = by / 4;
            let idx = cell_y * w + cell_x;
            masks[idx] |= braille_bit(bx % 2, by % 4);

            let crest = (env * (0.45 + 0.55 * wave.abs()) * strand_grad + ripple_boost * 0.4)
                .clamp(0.0, 1.0);
            grad_sum[idx] += crest;
            grad_cnt[idx] += 1;
            if strand == 0 && env > 0.72 && wave.abs() > 0.55 {
                bold[idx] = true;
            }
        }
    }

    let bg = palette.bg_base;
    for cy in 0..h {
        for cx in 0..w {
            let idx = cy * w + cx;
            if let Some(c) = buf.cell_mut((area.x + cx as u16, area.y + cy as u16)) {
                if masks[idx] != 0 {
                    let t_grad = grad_sum[idx] / grad_cnt[idx].max(1) as f32;
                    let fg = if palette.is_ansi {
                        if bold[idx] {
                            palette.accent_primary
                        } else {
                            palette.accent_secondary
                        }
                    } else {
                        rgb(palette.wave_gradient(t_grad))
                    };
                    let mut st = Style::default().fg(fg).bg(bg);
                    if bold[idx] {
                        st = st.add_modifier(Modifier::BOLD);
                    }
                    c.set_char(braille_char(masks[idx])).set_style(st);
                } else {
                    c.set_char(' ').set_bg(bg);
                }
            }
        }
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
