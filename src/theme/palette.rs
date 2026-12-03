use std::fs;
use std::path::Path;

use ratatui::style::Color;
use serde_json::Value;

use crate::config::{ThemeConfig, ThemeMode, WatcherSource};
use crate::theme::contrast::{ensure_contrast, lerp_rgb, parse_hex_rgb, rgb};

pub type RgbTuple = (u8, u8, u8);

#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub is_ansi: bool,
    pub glass: bool,

    // Surfaces (Color::Reset in glass mode so Kitty transparency shines through)
    pub bg_base: Color,
    pub bg_panel: Color,
    pub bg_elevated: Color,
    pub bg_code: Color,
    pub bg_user_card: Color,
    pub bg_base_rgb: RgbTuple,
    pub bg_panel_rgb: RgbTuple,

    // Hairline borders & chrome
    pub border: Color,
    pub border_focus: Color,
    pub divider: Color,

    // Crisp luminous typography for glass & blurred wallpapers
    pub fg_primary: Color,
    pub fg_secondary: Color,
    pub fg_muted: Color,
    pub fg_dim: Color,

    // Glacial Mint-Cyan + Frost Silver (or watcher-clamped accents)
    pub accent_primary: Color,
    pub accent_secondary: Color,
    pub accent_primary_rgb: RgbTuple,
    pub accent_secondary_rgb: RgbTuple,

    // Semantic status
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,
    pub error_rgb: RgbTuple,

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
            ThemeMode::Dark => Self::dark(cfg.glass),
            ThemeMode::Ansi => Self::ansi(),
            ThemeMode::Watcher => {
                let path = cfg.resolved_watcher_path();
                Self::from_watcher_file(cfg.glass, cfg.watcher_source, &path)
            }
        }
    }

    /// Tier 1: Serene, minimalist Glacial Mint-Cyan + Frost Silver palette with true
    /// glass transparency (`Color::Reset`) by default and lifted foreground legibility.
    pub fn dark(glass: bool) -> Self {
        let solid_bg_rgb = (20, 24, 34);
        let bg_panel_rgb = (30, 36, 50);
        let accent_primary_rgb = (132, 242, 226);
        let accent_secondary_rgb = (190, 218, 252);
        let error_rgb = (252, 134, 134);

        let bg_surface = if glass {
            Color::Reset
        } else {
            rgb(solid_bg_rgb)
        };
        let bg_elevated = if glass {
            Color::Reset
        } else {
            rgb(bg_panel_rgb)
        };
        let bg_code = if glass {
            Color::Reset
        } else {
            rgb((24, 29, 41))
        };
        let hairline = if glass {
            rgb((156, 170, 190))
        } else {
            rgb((68, 78, 96))
        };

        Self {
            mode: ThemeMode::Dark,
            is_ansi: false,
            glass,
            bg_base: bg_surface,
            bg_panel: bg_surface,
            bg_elevated,
            bg_code,
            bg_user_card: bg_surface,
            bg_base_rgb: solid_bg_rgb,
            bg_panel_rgb,
            border: hairline,
            border_focus: rgb(accent_primary_rgb),
            divider: hairline,
            fg_primary: rgb((252, 253, 255)),
            fg_secondary: rgb((238, 243, 250)),
            fg_muted: rgb((212, 222, 236)),
            fg_dim: rgb((188, 200, 218)),
            accent_primary: rgb(accent_primary_rgb),
            accent_secondary: rgb(accent_secondary_rgb),
            accent_primary_rgb,
            accent_secondary_rgb,
            success: rgb((124, 240, 184)),
            warning: rgb((248, 218, 136)),
            error: rgb(error_rgb),
            info: rgb(accent_secondary_rgb),
            error_rgb,
            diff_add_fg: rgb((124, 240, 184)),
            diff_add_bg: if glass {
                Color::Reset
            } else {
                rgb((18, 44, 34))
            },
            diff_del_fg: rgb(error_rgb),
            diff_del_bg: if glass {
                Color::Reset
            } else {
                rgb((54, 22, 28))
            },
            diff_hunk_fg: rgb(accent_secondary_rgb),
            thinking_fg: rgb((214, 224, 238)),
            thinking_border: rgb((156, 170, 190)),
        }
    }

    /// Tier 2: Terminal-native ANSI 0-15 + Color::Reset so Kitty/terminal themes match automatically.
    pub fn ansi() -> Self {
        Self {
            mode: ThemeMode::Ansi,
            is_ansi: true,
            glass: true,
            bg_base: Color::Reset,
            bg_panel: Color::Reset,
            bg_elevated: Color::Reset,
            bg_code: Color::Reset,
            bg_user_card: Color::Reset,
            bg_base_rgb: (10, 12, 16),
            bg_panel_rgb: (14, 17, 23),
            border: Color::DarkGray,
            border_focus: Color::Cyan,
            divider: Color::DarkGray,
            fg_primary: Color::Reset,
            fg_secondary: Color::White,
            fg_muted: Color::Gray,
            fg_dim: Color::DarkGray,
            accent_primary: Color::Cyan,
            accent_secondary: Color::Blue,
            accent_primary_rgb: (126, 238, 222),
            accent_secondary_rgb: (182, 212, 248),
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            info: Color::Cyan,
            error_rgb: (250, 126, 126),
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
    /// luminous typography, code blocks, diffs, and glass transparency readable.
    pub fn from_watcher_file(glass: bool, source: WatcherSource, path: &Path) -> Self {
        let mut base = Self::dark(glass);
        base.mode = ThemeMode::Watcher;
        let Ok(raw) = fs::read_to_string(path) else {
            return base;
        };
        let Some((p_rgb, s_rgb)) = extract_accents(source, &raw) else {
            return base;
        };

        let clamped_primary = ensure_contrast(p_rgb, base.bg_panel_rgb, 5.5);
        let clamped_secondary = ensure_contrast(s_rgb, base.bg_panel_rgb, 5.0);

        base.accent_primary_rgb = clamped_primary;
        base.accent_secondary_rgb = clamped_secondary;
        base.accent_primary = rgb(clamped_primary);
        base.accent_secondary = rgb(clamped_secondary);
        base.border_focus = rgb(clamped_primary);
        base.diff_hunk_fg = rgb(clamped_secondary);
        base
    }

    /// Smooth gradient for the Braille Harmonic Pulse Ribbon (`t` in 0.0..=1.0):
    /// soft mist-blue -> luminous mint-cyan -> crisp pearl-white.
    pub fn wave_gradient(&self, t: f32) -> RgbTuple {
        let t = t.clamp(0.0, 1.0);
        if t < 0.55 {
            lerp_rgb(self.accent_secondary_rgb, self.accent_primary_rgb, t / 0.55)
        } else {
            lerp_rgb(self.accent_primary_rgb, (244, 250, 255), (t - 0.55) / 0.45)
        }
    }
}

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
    fn dark_theme_is_glass_transparent_by_default() {
        let p = ThemePalette::dark(true);
        assert!(p.glass);
        assert_eq!(p.bg_base, Color::Reset);
        assert_eq!(p.bg_panel, Color::Reset);
        assert_eq!(p.bg_elevated, Color::Reset);
        assert_eq!(p.bg_code, Color::Reset);
        assert_eq!(p.bg_user_card, Color::Reset);

        let solid = ThemePalette::dark(false);
        assert!(!solid.glass);
        assert_eq!(solid.bg_base, Color::Rgb(20, 24, 34));
        assert_eq!(solid.bg_elevated, Color::Rgb(30, 36, 50));
    }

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
        let clamped = ensure_contrast(p, (14, 17, 23), 5.5);
        assert!(contrast_ratio(clamped, (14, 17, 23)) >= 5.45);
    }

    #[test]
    fn ansi_mode_uses_reset_bg() {
        let p = ThemePalette::ansi();
        assert!(p.is_ansi);
        assert_eq!(p.bg_base, Color::Reset);
        assert_eq!(p.fg_primary, Color::Reset);
    }
}
