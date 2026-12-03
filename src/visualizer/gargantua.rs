use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::theme::ThemePalette;
use crate::theme::contrast::rgb;
use crate::visualizer::engine::VisualizerEngine;

const BAYER4: [[f32; 4]; 4] = [
    [0.5 / 16.0, 8.5 / 16.0, 2.5 / 16.0, 10.5 / 16.0],
    [12.5 / 16.0, 4.5 / 16.0, 14.5 / 16.0, 6.5 / 16.0],
    [3.5 / 16.0, 11.5 / 16.0, 1.5 / 16.0, 9.5 / 16.0],
    [15.5 / 16.0, 7.5 / 16.0, 13.5 / 16.0, 5.5 / 16.0],
];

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

/// Empty-session Gargantua centerpiece rendered over transparent glass with floating FUI captions.
pub fn render_gargantua_hero(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
    agent_name: &str,
    model_label: &str,
    mode_label: &str,
) {
    render_shader(area, buf, engine, palette, ShaderMode::Hero);
    if area.width < 40 || area.height < 12 {
        return;
    }

    // Subtle corner crosshairs (+) just like agy-pulse
    let bg = palette.bg_base;
    put_str(
        area.x + 2,
        area.y + 1,
        "+",
        palette.border,
        bg,
        false,
        1,
        buf,
    );
    put_str(
        area.x + area.width - 3,
        area.y + 1,
        "+",
        palette.border,
        bg,
        false,
        1,
        buf,
    );
    put_str(
        area.x + 2,
        area.y + area.height - 2,
        "+",
        palette.border,
        bg,
        false,
        1,
        buf,
    );
    put_str(
        area.x + area.width - 3,
        area.y + area.height - 2,
        "+",
        palette.border,
        bg,
        false,
        1,
        buf,
    );

    // Upper-left floating telemetry
    put_str(
        area.x + 4,
        area.y + 1,
        "HORIZON   1.000 Rs · PHOTON 1.50 Rs",
        palette.fg_dim,
        bg,
        false,
        36,
        buf,
    );
    put_str(
        area.x + 4,
        area.y + 2,
        &format!("ACP // {}", agent_name.to_uppercase()),
        palette.accent_primary,
        bg,
        true,
        36,
        buf,
    );

    // Upper-right model/mode tag
    let right_tag = format!("{model_label} · {mode_label}");
    let rw = right_tag.chars().count();
    if area.width as usize > rw + 46 {
        put_str(
            area.x + area.width - rw as u16 - 4,
            area.y + 1,
            &right_tag,
            palette.fg_muted,
            bg,
            false,
            rw,
            buf,
        );
    }

    // Bottom floating quick-start hints (no clipping!)
    let hint = "Type a prompt · @file attach · / commands · Ctrl+P sessions · [g] glass";
    let hw = hint
        .chars()
        .count()
        .min(area.width.saturating_sub(8) as usize);
    let hx = area.x + (area.width.saturating_sub(hw as u16)) / 2;
    put_str(
        hx,
        area.y + area.height - 2,
        hint,
        palette.fg_muted,
        bg,
        false,
        hw,
        buf,
    );
}

/// Compact Gargantua Braille canvas for the right sidebar slot.
pub fn render_gargantua_mini(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
) {
    render_shader(area, buf, engine, palette, ShaderMode::Mini);
}

/// Full-screen Gargantua overlay (`[v]` mode).
pub fn render_gargantua_full(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
) {
    render_shader(area, buf, engine, palette, ShaderMode::Full);
    if area.width >= 48 && area.height >= 12 {
        let bg = palette.bg_base;
        put_str(
            area.x + 1,
            area.y + 1,
            "+",
            palette.border,
            bg,
            false,
            1,
            buf,
        );
        put_str(
            area.x + area.width - 2,
            area.y + 1,
            "+",
            palette.border,
            bg,
            false,
            1,
            buf,
        );
        put_str(
            area.x + 1,
            area.y + area.height - 2,
            "+",
            palette.border,
            bg,
            false,
            1,
            buf,
        );
        put_str(
            area.x + area.width - 2,
            area.y + area.height - 2,
            "+",
            palette.border,
            bg,
            false,
            1,
            buf,
        );

        let hdr = format!(
            "GARGANTUA // XAGY  ·  VEL {:>5.1} t/s (PEAK {:>5.1})  ·  ENERGY {:>3.0}%",
            engine.tok_per_sec,
            engine.peak_tok_per_sec,
            engine.energy * 100.0
        );
        put_str(
            area.x + 3,
            area.y,
            &hdr,
            palette.accent_primary,
            bg,
            true,
            area.width.saturating_sub(6) as usize,
            buf,
        );
        let footer = "[v] cycle visualizer  ·  [g] toggle glass  ·  [Esc] return to chat";
        put_str(
            area.x + 3,
            area.y + area.height - 1,
            footer,
            palette.fg_dim,
            bg,
            false,
            area.width.saturating_sub(6) as usize,
            buf,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShaderMode {
    Mini,
    Hero,
    Full,
}

fn render_shader(
    area: Rect,
    buf: &mut Buffer,
    engine: &VisualizerEngine,
    palette: &ThemePalette,
    mode: ShaderMode,
) {
    if area.width < 12 || area.height < 5 {
        return;
    }

    let w = area.width as usize;
    let h = area.height as usize;
    let bx_max = (w * 2) as f32;
    let by_max = (h * 4) as f32;

    let cx = bx_max * 0.50;
    let cy = by_max * 0.49;
    let scale = match mode {
        ShaderMode::Full => (bx_max * 0.145).min(by_max * 0.255).max(8.0),
        ShaderMode::Hero => (bx_max * 0.155).min(by_max * 0.275).max(8.0),
        ShaderMode::Mini => (bx_max * 0.165).min(by_max * 0.285).max(6.5),
    };

    let tilt = -0.11_f32;
    let sin_t = tilt.sin();
    let cos_t = tilt.cos();
    let energy = engine.energy.clamp(0.0, 1.4);
    let flare = engine.flare.clamp(0.0, 1.0);
    let phase = engine.disk_phase as f32;
    let t_sec = engine.time_sec as f32;

    let mut masks = vec![0u8; w * h];
    let mut r_acc = vec![0.0_f32; w * h];
    let mut g_acc = vec![0.0_f32; w * h];
    let mut b_acc = vec![0.0_f32; w * h];
    let mut w_acc = vec![0.0_f32; w * h];
    let mut bold = vec![false; w * h];
    let mut in_shadow = vec![false; w * h];

    for cy_c in 0..h {
        let by_mid = (cy_c * 4 + 2) as f32;
        let dy = (by_mid - cy) / scale;
        for cx_c in 0..w {
            let bx_mid = (cx_c * 2 + 1) as f32;
            let dx = (bx_mid - cx) / scale;
            in_shadow[cy_c * w + cx_c] = (dx * dx + dy * dy).sqrt() < 0.92;
        }
    }

    for by in 0..(h * 4) {
        let dy = (by as f32 + 0.5 - cy) / scale;
        let cell_y = by / 4;
        let sub_y = by % 4;
        let bayer_row = &BAYER4[by & 3];

        for bx in 0..(w * 2) {
            let dx = (bx as f32 + 0.5 - cx) / scale;
            let ux = dx * cos_t + dy * sin_t;
            let uy = -dx * sin_t + dy * cos_t;
            let r = (ux * ux + uy * uy).sqrt();

            // Front equatorial accretion disk
            let y_front = uy - 0.02;
            let mut i_front = 0.0_f32;
            let mut doppler_front = 0.0_f32;
            if (-0.04..=0.64).contains(&y_front) {
                let y_disk = y_front / 0.155;
                let r_disk = (ux * ux + y_disk * y_disk).sqrt();
                if r_disk > 1.03 && r_disk < 3.65 {
                    let inner_fade = ((r_disk - 1.03) / 0.16).clamp(0.0, 1.0);
                    let outer_fade = ((3.65 - r_disk) / 2.30).clamp(0.0, 1.0).powf(1.65);
                    let front_seam = ((y_front + 0.04) / 0.08).clamp(0.0, 1.0);
                    let phi = y_disk.atan2(ux);
                    let omega = 2.4 / r_disk.max(1.0).powf(1.15);
                    let swirl = (r_disk * 14.0 - (phi - phase * omega) * 2.0).sin() * 0.5 + 0.5;
                    let filament = 0.62 + 0.38 * swirl;
                    let dir_x = (ux / r_disk.max(0.5)).clamp(-1.0, 1.0);
                    let doppler = (1.0 - 0.38 * dir_x).clamp(0.48, 1.55);
                    doppler_front = (-0.14 * dir_x).clamp(-0.14, 0.18);
                    i_front = inner_fade
                        * outer_fade
                        * front_seam
                        * filament
                        * doppler
                        * (1.12 + energy * 0.42 + engine.thinking_heat * 0.20);
                }
            }

            // Lensed upper & lower halo arches
            let mut i_halo = 0.0_f32;
            let mut doppler_halo = 0.0_f32;
            if r >= 0.99 {
                let sin_th = uy / r.max(0.001);
                let pole_mix = (1.0 - sin_th.abs()).powf(2.0);
                let max_r_halo = if sin_th < 0.0 {
                    1.86 + 1.52 * pole_mix
                } else {
                    1.48 + 1.88 * pole_mix
                };
                if r <= max_r_halo {
                    let u_halo = ((r - 0.99) / (max_r_halo - 0.99)).clamp(0.0, 1.0);
                    let inner_edge = ((r - 0.99) / 0.06).clamp(0.0, 1.0);
                    let radial = (1.0 - u_halo).powf(2.1)
                        * (0.45 + 0.55 * (-((u_halo - 0.12) / 0.18).powi(2)).exp());
                    let dir_x = (ux / r.max(0.5)).clamp(-1.0, 1.0);
                    let doppler = (1.0 - 0.34 * dir_x).clamp(0.52, 1.48);
                    doppler_halo = (-0.12 * dir_x).clamp(-0.12, 0.16);
                    let hemi_gain = if sin_th < 0.0 { 1.05 } else { 0.86 };
                    i_halo = inner_edge * radial * doppler * hemi_gain * (0.95 + energy * 0.38);
                }
            }

            // Blinding razor-thin photon ring
            let i_photon = if r >= 0.985 {
                let d_ring = (r - 1.025) / 0.036;
                let dir_x = (ux / r.max(0.5)).clamp(-1.0, 1.0);
                let doppler_p = (1.0 - 0.22 * dir_x).clamp(0.75, 1.30);
                (1.65 + energy * 0.55 + flare * 0.40) * (-d_ring * d_ring).exp() * doppler_p
            } else {
                0.0
            };

            // Ripples
            let mut i_ripple = 0.0_f32;
            let mut ripple_err = false;
            if r >= 0.99 || i_front > 0.12 {
                for rip in &engine.ripples {
                    let y_rip = uy / 0.22;
                    let r_rip = (ux * ux + y_rip * y_rip).sqrt();
                    let dr = (r_rip - rip.radius).abs();
                    if dr < 0.11 {
                        let w_rip = (1.0 - dr / 0.11) * rip.intensity * 1.15;
                        if w_rip > i_ripple {
                            i_ripple = w_rip;
                            ripple_err = rip.is_error;
                        }
                    }
                }
            }

            let mut radiance = if r < 0.99 {
                i_front.max(i_ripple * if i_front > 0.08 { 1.0 } else { 0.0 })
            } else {
                (i_front + i_halo * 0.85).max(i_photon).max(i_ripple)
            };

            let mut is_star = false;
            if mode != ShaderMode::Mini && r > 2.05 && radiance < 0.04 {
                let h_star = ((bx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (by as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
                .rotate_left(17);
                if h_star.is_multiple_of(317) {
                    let twinkle =
                        ((t_sec * 1.6 + (h_star % 97) as f32).sin() * 0.5 + 0.5) * 0.35 + 0.45;
                    radiance = twinkle * 0.42;
                    is_star = true;
                }
            }

            if radiance <= 0.015 {
                continue;
            }

            let threshold = bayer_row[bx & 3];
            if is_star || radiance > threshold {
                let cell_x = bx / 2;
                let sub_x = bx % 2;
                let idx = cell_y * w + cell_x;
                masks[idx] |= braille_bit(sub_x, sub_y);

                let (cr, cg, cb_col) = if is_star {
                    (195, 205, 224)
                } else if ripple_err && i_ripple >= i_front && i_ripple >= i_photon {
                    palette.error_rgb
                } else {
                    let dom_doppler = if i_front >= i_halo {
                        doppler_front
                    } else {
                        doppler_halo
                    };
                    let temp = (radiance * 0.78 + dom_doppler + flare * 0.14).clamp(0.05, 1.0);
                    palette.blackbody(temp)
                };

                let weight = radiance.clamp(0.1, 2.5);
                r_acc[idx] += cr as f32 * weight;
                g_acc[idx] += cg as f32 * weight;
                b_acc[idx] += cb_col as f32 * weight;
                w_acc[idx] += weight;
                if i_photon > 0.72 || radiance > 1.15 {
                    bold[idx] = true;
                }
            }
        }
    }

    let space_bg = palette.bg_base;
    let shadow_bg = if palette.is_ansi {
        Color::Black
    } else {
        rgb(palette.shadow_rgb)
    };

    for cy_c in 0..h {
        for cx_c in 0..w {
            let idx = cy_c * w + cx_c;
            let cell_bg = if in_shadow[idx] { shadow_bg } else { space_bg };
            if let Some(c) = buf.cell_mut((area.x + cx_c as u16, area.y + cy_c as u16)) {
                if masks[idx] != 0 {
                    let fg = if palette.is_ansi {
                        if bold[idx] {
                            palette.accent_primary
                        } else {
                            palette.accent_secondary
                        }
                    } else {
                        let wt = w_acc[idx].max(0.001);
                        rgb((
                            (r_acc[idx] / wt).clamp(0.0, 255.0) as u8,
                            (g_acc[idx] / wt).clamp(0.0, 255.0) as u8,
                            (b_acc[idx] / wt).clamp(0.0, 255.0) as u8,
                        ))
                    };
                    let mut st = Style::default().fg(fg).bg(cell_bg);
                    if bold[idx] {
                        st = st.add_modifier(Modifier::BOLD);
                    }
                    c.set_char(braille_char(masks[idx])).set_style(st);
                } else {
                    c.set_char(' ').set_bg(cell_bg);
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
