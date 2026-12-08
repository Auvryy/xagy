use ratatui::style::Color;

#[inline]
pub const fn rgb(c: (u8, u8, u8)) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

#[inline]
pub fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    (
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t).round() as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t).round() as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t).round() as u8,
    )
}

pub fn parse_hex_rgb(input: &str) -> Option<(u8, u8, u8)> {
    let hex = input.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((r, g, b))
}

#[inline]
fn srgb_to_linear(channel: u8) -> f32 {
    let c = channel as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
pub fn relative_luminance(rgb_val: (u8, u8, u8)) -> f32 {
    let r = srgb_to_linear(rgb_val.0);
    let g = srgb_to_linear(rgb_val.1);
    let b = srgb_to_linear(rgb_val.2);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG 2.1 contrast ratio in `[1.0, 21.0]`.
pub fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Adjust `fg` toward white (on dark backgrounds) or black (on light backgrounds)
/// until `contrast_ratio(result, bg) >= min_ratio`, preserving hue as much as possible.
pub fn ensure_contrast(fg: (u8, u8, u8), bg: (u8, u8, u8), min_ratio: f32) -> (u8, u8, u8) {
    if contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let target = if relative_luminance(bg) < 0.179 {
        (255, 255, 255)
    } else {
        (0, 0, 0)
    };
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut best = target;
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        let cand = lerp_rgb(fg, target, mid);
        if contrast_ratio(cand, bg) >= min_ratio {
            best = cand;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_that_is_no_color_is_refused() {
        assert_eq!(parse_hex_rgb(" #0aFf10 "), Some((10, 255, 16)));
        for bad in ["", "#12", "#aébcd", "+1+2+3", "zzzzzz"] {
            assert_eq!(parse_hex_rgb(bad), None, "{bad}");
        }
    }

    #[test]
    fn parse_hex_works_with_and_without_hash() {
        assert_eq!(parse_hex_rgb("#00ffda"), Some((0, 255, 218)));
        assert_eq!(parse_hex_rgb("c0fcf5"), Some((192, 252, 245)));
        assert_eq!(parse_hex_rgb("bad"), None);
    }

    #[test]
    fn ensure_contrast_lifts_dark_accent_on_dark_bg() {
        let bg = (12, 14, 20);
        let dark_blue = (20, 35, 90);
        assert!(contrast_ratio(dark_blue, bg) < 4.5);
        let lifted = ensure_contrast(dark_blue, bg, 5.0);
        assert!(contrast_ratio(lifted, bg) >= 4.95);
    }

    #[test]
    fn ensure_contrast_adapts_for_dark_medium_gray_and_light_surfaces() {
        let accent = (108, 178, 255);
        for bg in [(20, 24, 34), (128, 128, 128), (246, 244, 239)] {
            let adapted = ensure_contrast(accent, bg, 4.5);
            assert!(
                contrast_ratio(adapted, bg) >= 4.5,
                "expected >= 4.5 contrast on {:?}, got {}",
                bg,
                contrast_ratio(adapted, bg)
            );
        }
    }
}
