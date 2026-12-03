use std::fs;
use std::path::Path;

use ratatui::style::Color;
use serde_json::Value;

use crate::config::{ThemeConfig, ThemeMode, WatcherSource};
use crate::theme::contrast::{ensure_contrast, lerp_rgb, parse_hex_rgb, rgb};

#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub is_ansi: bool,
    pub scrim: bool,

    // Surfaces
    pub bg_base: Color,
    pub bg_panel: Color,
    pub bg_elevated: Color,
    pub bg_code: Color,
    pub bg_user_card: Color,
    pub bg_base_rgb: (u8, u8, u8),
    pub bg_panel_rgb: (u8, u8, u8),

    // Borders & chrome
    pub border: Color,
    pub border_focus: Color,
    pub divider: Color,

    // Typography (kept high-contrast regardless of accent watcher)
    pub fg_primary: Color,
    pub fg_secondary: Color,
    pub fg_muted: Color,
    pub fg_dim: Color,

    // Accents
    pub accent_primary: Color,
    pub accent_secondary: Color,
    pub accent_primary_rgb: (u8, u8, u8),
    pub accent_secondary_rgb: (u8, u8, u8),

    // Semantic status
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,
    pub error_rgb: (u8, u8, u8),

    // Diffs
    pub diff_add_fg: Color,
    pub diff_add_bg: Color,
    pub diff_del_fg: Color,
    pub diff_del_bg: Color,
    pub diff_hunk_fg: Color,

    // Thinking
    pub thinking_fg: Color,
    pub thinking_border: Color,
}

impl ThemePalette {
    pub fn from_config(cfg: &ThemeConfig) -> Self {
        match cfg.mode {
            ThemeMode::Dark => Self::dark(cfg.scrim),
            ThemeMode::Ansi => Self::ansi(),
            ThemeMode::Watcher => {
                let path = cfg.resolved_watcher_path();
                Self::from_watcher_file(cfg.scrim, cfg.watcher_source, &path)
            }
        }
    }

    /// Tier 1: Built-in high-contrast dark theme (with optional scrim for transparent terminals).
    pub fn dark(scrim: bool) -> Self {
        let bg_base_rgb = (10, 12, 18);
        let bg_panel_rgb = (16, 19, 27);
        let accent_primary_rgb = (245, 176, 65);
        let accent_secondary_rgb = (106, 211, 255);
        let error_rgb = (240, 98, 98);

        Self {
            mode: ThemeMode::Dark,
            is_ansi: false,
            scrim,
            bg_base: if scrim {
                rgb(bg_base_rgb)
            } else {
                Color::Reset
            },
            bg_panel: if scrim {
                rgb(bg_panel_rgb)
            } else {
                Color::Reset
            },
            bg_elevated: rgb((24, 28, 39)),
            bg_code: rgb((18, 22, 31)),
            bg_user_card: rgb((22, 27, 40)),
            bg_base_rgb,
            bg_panel_rgb,
            border: rgb((46, 52, 68)),
            border_focus: rgb(accent_primary_rgb),
            divider: rgb((36, 41, 54)),
            fg_primary: rgb((232, 236, 244)),
            fg_secondary: rgb((194, 200, 214)),
            fg_muted: rgb((140, 148, 166)),
            fg_dim: rgb((96, 104, 122)),
            accent_primary: rgb(accent_primary_rgb),
            accent_secondary: rgb(accent_secondary_rgb),
            accent_primary_rgb,
            accent_secondary_rgb,
            success: rgb((79, 214, 156)),
            warning: rgb((255, 206, 107)),
            error: rgb(error_rgb),
            info: rgb(accent_secondary_rgb),
            error_rgb,
            diff_add_fg: rgb((118, 235, 174)),
            diff_add_bg: rgb((16, 44, 32)),
            diff_del_fg: rgb((255, 128, 128)),
            diff_del_bg: rgb((54, 20, 24)),
            diff_hunk_fg: rgb((130, 196, 255)),
            thinking_fg: rgb((168, 176, 196)),
            thinking_border: rgb((120, 132, 162)),
        }
    }

    /// Tier 2: Terminal-native ANSI 0-15 + Color::Reset so Kitty/terminal themes match automatically.
    pub fn ansi() -> Self {
        Self {
            mode: ThemeMode::Ansi,
            is_ansi: true,
            scrim: false,
            bg_base: Color::Reset,
            bg_panel: Color::Reset,
            bg_elevated: Color::Black,
            bg_code: Color::Reset,
            bg_user_card: Color::Black,
            bg_base_rgb: (10, 12, 18),
            bg_panel_rgb: (16, 19, 27),
            border: Color::DarkGray,
            border_focus: Color::Yellow,
            divider: Color::DarkGray,
            fg_primary: Color::Reset,
            fg_secondary: Color::White,
            fg_muted: Color::Gray,
            fg_dim: Color::DarkGray,
            accent_primary: Color::Yellow,
            accent_secondary: Color::Cyan,
            accent_primary_rgb: (245, 176, 65),
            accent_secondary_rgb: (106, 211, 255),
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            info: Color::Cyan,
            error_rgb: (226, 86, 76),
            diff_add_fg: Color::Green,
            diff_add_bg: Color::Reset,
            diff_del_fg: Color::Red,
            diff_del_bg: Color::Reset,
            diff_hunk_fg: Color::Cyan,
            thinking_fg: Color::Gray,
            thinking_border: Color::DarkGray,
        }
    }

    /// Tier 3: Pulls 1-2 contrast-clamped accents from caelestia / matugen / pywal while keeping
    /// body text, code blocks, and diffs readable.
    pub fn from_watcher_file(scrim: bool, source: WatcherSource, path: &Path) -> Self {
        let mut base = Self::dark(scrim);
        base.mode = ThemeMode::Watcher;
        let Ok(raw) = fs::read_to_string(path) else {
            return base;
        };
        let Some((p_rgb, s_rgb)) = extract_accents(source, &raw) else {
            return base;
        };

        let clamped_primary = ensure_contrast(p_rgb, base.bg_panel_rgb, 5.0);
        let clamped_secondary = ensure_contrast(s_rgb, base.bg_panel_rgb, 4.8);

        base.accent_primary_rgb = clamped_primary;
        base.accent_secondary_rgb = clamped_secondary;
        base.accent_primary = rgb(clamped_primary);
        base.accent_secondary = rgb(clamped_secondary);
        base.border_focus = rgb(clamped_primary);
        base.info = rgb(clamped_secondary);
        base
    }

    /// Blackbody accretion LUT for Gargantua, subtly tinted by Tier 3 accents when in Watcher mode.
    pub fn blackbody(&self, temp: f32) -> (u8, u8, u8) {
        let t = temp.clamp(0.0, 1.0);
        if self.mode == ThemeMode::Watcher {
            let low = lerp_rgb((24, 30, 42), self.accent_secondary_rgb, 0.35);
            let mid = self.accent_primary_rgb;
            let hi = lerp_rgb(self.accent_primary_rgb, (255, 252, 245), 0.85);
            if t < 0.45 {
                lerp_rgb(low, mid, t / 0.45)
            } else if t < 0.85 {
                lerp_rgb(mid, hi, (t - 0.45) / 0.40)
            } else {
                lerp_rgb(hi, (255, 255, 252), (t - 0.85) / 0.15)
            }
        } else if t < 0.22 {
            lerp_rgb((72, 38, 16), (158, 72, 22), t / 0.22)
        } else if t < 0.48 {
            lerp_rgb((158, 72, 22), (228, 128, 36), (t - 0.22) / 0.26)
        } else if t < 0.72 {
            lerp_rgb((228, 128, 36), (255, 198, 92), (t - 0.48) / 0.24)
        } else if t < 0.90 {
            lerp_rgb((255, 198, 92), (255, 240, 204), (t - 0.72) / 0.18)
        } else {
            lerp_rgb((255, 240, 204), (255, 255, 250), (t - 0.90) / 0.10)
        }
    }
}

pub type RgbTuple = (u8, u8, u8);

pub fn extract_accents(source: WatcherSource, raw: &str) -> Option<(RgbTuple, RgbTuple)> {
    let val: Value = serde_json::from_str(raw).ok()?;
    match source {
        WatcherSource::Caelestia => {
            let cols = val.get("colours")?;
            let p = cols
                .get("primary")
                .or_else(|| cols.get("primaryDim"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)?;
            let s = cols
                .get("tertiary")
                .or_else(|| cols.get("secondary"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)
                .unwrap_or(p);
            Some((p, s))
        }
        WatcherSource::Matugen => {
            let p = val
                .pointer("/colors/dark/primary")
                .or_else(|| val.pointer("/colors/primary/dark"))
                .or_else(|| val.pointer("/colors/primary"))
                .or_else(|| val.get("primary"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)?;
            let s = val
                .pointer("/colors/dark/secondary")
                .or_else(|| val.pointer("/colors/secondary/dark"))
                .or_else(|| val.pointer("/colors/secondary"))
                .or_else(|| val.get("secondary"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)
                .unwrap_or(p);
            Some((p, s))
        }
        WatcherSource::Pywal => {
            let p = val
                .pointer("/colors/color4")
                .or_else(|| val.pointer("/special/cursor"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)?;
            let s = val
                .pointer("/colors/color6")
                .or_else(|| val.pointer("/colors/color5"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)
                .unwrap_or(p);
            Some((p, s))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast::contrast_ratio;

    #[test]
    fn caelestia_accents_parse_and_clamp() {
        let json =
            r##"{"colours": {"primary": "b7ffec", "secondary": "3efbed", "tertiary": "6ad3ff"}}"##;
        let (p, s) = extract_accents(WatcherSource::Caelestia, json).unwrap();
        assert_eq!(p, (0xb7, 0xff, 0xec));
        assert_eq!(s, (0x6a, 0xd3, 0xff));
    }

    #[test]
    fn matugen_and_pywal_accents_parse() {
        let matugen = r##"{"colors":{"dark":{"primary":"#a8c7fa","secondary":"#bec6dc"}}}"##;
        assert!(extract_accents(WatcherSource::Matugen, matugen).is_some());

        let pywal = r##"{"special":{"cursor":"#ffaa00"},"colors":{"color4":"#224488","color6":"#44aacc"}}"##;
        let (p, _) = extract_accents(WatcherSource::Pywal, pywal).unwrap();
        let clamped = ensure_contrast(p, (16, 19, 27), 5.0);
        assert!(contrast_ratio(clamped, (16, 19, 27)) >= 4.95);
    }

    #[test]
    fn ansi_mode_uses_reset_bg() {
        let p = ThemePalette::ansi();
        assert!(p.is_ansi);
        assert_eq!(p.bg_base, Color::Reset);
        assert_eq!(p.fg_primary, Color::Reset);
    }
}
