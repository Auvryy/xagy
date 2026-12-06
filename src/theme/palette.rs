use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use ratatui::style::Color;
use serde_json::Value;

use crate::config::{ThemeConfig, ThemeMode, ThemePreset, WatcherSource};
use crate::theme::contrast::{ensure_contrast, lerp_rgb, parse_hex_rgb, rgb};

pub type RgbTuple = (u8, u8, u8);

#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub is_ansi: bool,
    pub glass: bool,

    // Surfaces (Color::Reset in glass mode so Kitty transparency shines through)
    pub bg_base: Color,
    pub bg_elevated: Color,
    pub bg_code: Color,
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

#[derive(Debug, Clone)]
pub struct WatcherInspection {
    pub path: PathBuf,
    pub found: bool,
    pub accents: Option<(RgbTuple, RgbTuple)>,
}

pub fn preset_accents(preset: ThemePreset) -> (RgbTuple, RgbTuple) {
    match preset {
        ThemePreset::OceanBlue => ((108, 178, 255), (164, 208, 255)),
        ThemePreset::TokyoNight => ((122, 162, 247), (187, 154, 247)),
        ThemePreset::Catppuccin => ((137, 180, 250), (203, 166, 247)),
        ThemePreset::Nord => ((136, 192, 208), (129, 161, 193)),
        ThemePreset::GlacialMint => ((132, 242, 226), (190, 218, 252)),
        ThemePreset::RosePine => ((196, 167, 231), (235, 188, 186)),
        ThemePreset::Gruvbox => ((131, 165, 152), (250, 189, 47)),
        ThemePreset::Emerald => ((110, 231, 183), (147, 197, 253)),
    }
}

pub fn inspect_watcher_source(
    source: WatcherSource,
    override_path: Option<&Path>,
) -> WatcherInspection {
    let path = override_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| source.detect_path());
    let Ok(raw) = fs::read_to_string(&path) else {
        return WatcherInspection {
            path,
            found: false,
            accents: None,
        };
    };
    let panel_bg = (30, 36, 50);
    let accents = extract_accents(source, &raw).map(|(p, s)| {
        (
            ensure_contrast(p, panel_bg, 5.5),
            ensure_contrast(s, panel_bg, 5.0),
        )
    });
    WatcherInspection {
        path,
        found: true,
        accents,
    }
}

impl ThemePalette {
    pub fn from_config(cfg: &ThemeConfig) -> Self {
        match cfg.mode {
            ThemeMode::Dark => Self::from_preset(cfg.preset, cfg.glass),
            ThemeMode::Ansi => Self::ansi(),
            ThemeMode::Watcher => {
                let path = cfg.resolved_watcher_path();
                Self::from_watcher_file_with_preset(
                    cfg.preset,
                    cfg.glass,
                    cfg.watcher_source,
                    &path,
                )
            }
        }
    }

    /// Tier 1: Default Ocean Blue glass theme (`Color::Reset` surfaces by default).
    pub fn dark(glass: bool) -> Self {
        Self::from_preset(ThemePreset::OceanBlue, glass)
    }

    pub fn from_preset(preset: ThemePreset, glass: bool) -> Self {
        let solid_bg_rgb = (20, 24, 34);
        let bg_panel_rgb = (30, 36, 50);
        let (accent_primary_rgb, accent_secondary_rgb) = preset_accents(preset);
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
            bg_elevated,
            bg_code,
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
            bg_elevated: Color::Reset,
            bg_code: Color::Reset,
            bg_base_rgb: (10, 12, 16),
            bg_panel_rgb: (14, 17, 23),
            border: Color::DarkGray,
            border_focus: Color::Cyan,
            divider: Color::DarkGray,
            fg_primary: Color::Reset,
            // White and Gray cannot be read on a light background
            fg_secondary: Color::Reset,
            fg_muted: Color::DarkGray,
            fg_dim: Color::DarkGray,
            accent_primary: Color::Cyan,
            accent_secondary: Color::Blue,
            accent_primary_rgb: (126, 238, 222),
            accent_secondary_rgb: (182, 212, 248),
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            diff_add_fg: Color::Green,
            diff_add_bg: Color::Reset,
            diff_del_fg: Color::Red,
            diff_del_bg: Color::Reset,
            diff_hunk_fg: Color::Cyan,
            thinking_fg: Color::DarkGray,
            thinking_border: Color::DarkGray,
        }
    }

    /// Tier 3: Pulls 1-2 contrast-clamped accents from caelestia / matugen / pywal while keeping
    /// luminous typography, code blocks, diffs, and glass transparency readable.
    pub fn from_watcher_file_with_preset(
        preset: ThemePreset,
        glass: bool,
        source: WatcherSource,
        path: &Path,
    ) -> Self {
        let mut base = Self::from_preset(preset, glass);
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

    /// Bright theme-derived accent color used for quota bars and high-visibility highlights.
    pub fn bright_accent(&self) -> Color {
        if self.is_ansi {
            return Color::LightCyan;
        }
        let lifted = lerp_rgb(self.accent_primary_rgb, (255, 255, 255), 0.28);
        rgb(ensure_contrast(lifted, self.bg_panel_rgb, 8.5))
    }

    pub fn bright_warning(&self) -> Color {
        if self.is_ansi {
            return Color::LightYellow;
        }
        rgb(lerp_rgb((248, 218, 136), (255, 255, 255), 0.18))
    }

    pub fn bright_error(&self) -> Color {
        if self.is_ansi {
            return Color::LightRed;
        }
        rgb(lerp_rgb((252, 134, 134), (255, 255, 255), 0.16))
    }

    pub fn bar_empty(&self) -> Color {
        if self.is_ansi {
            Color::DarkGray
        } else {
            self.border
        }
    }
}

pub fn extract_accents(source: WatcherSource, raw: &str) -> Option<(RgbTuple, RgbTuple)> {
    match source {
        WatcherSource::Matugen => {
            if let Ok(val) = serde_json::from_str::<Value>(raw) {
                let p = val
                    .pointer("/colors/dark/primary")
                    .or_else(|| val.pointer("/colors/primary/dark"))
                    .or_else(|| val.pointer("/colors/primary"))
                    .or_else(|| val.get("primary"))
                    .and_then(Value::as_str)
                    .and_then(parse_hex_rgb);
                if let Some(p) = p {
                    let s = val
                        .pointer("/colors/dark/secondary")
                        .or_else(|| val.pointer("/colors/secondary/dark"))
                        .or_else(|| val.pointer("/colors/secondary"))
                        .or_else(|| val.get("secondary"))
                        .and_then(Value::as_str)
                        .and_then(parse_hex_rgb)
                        .unwrap_or(p);
                    return Some((p, s));
                }
            }
            extract_matugen_text_accents(raw)
        }
        WatcherSource::Caelestia => {
            let val: Value = serde_json::from_str(raw).ok()?;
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
        WatcherSource::Pywal => {
            let val: Value = serde_json::from_str(raw).ok()?;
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

fn extract_matugen_text_accents(raw: &str) -> Option<(RgbTuple, RgbTuple)> {
    let mut map: HashMap<String, RgbTuple> = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with("/*")
            || trimmed.starts_with('#')
        {
            continue;
        }
        let parsed = if let Some(rest) = trimmed.strip_prefix("@define-color") {
            let mut parts = rest.split_whitespace();
            match (parts.next(), parts.next()) {
                (Some(name), Some(val)) => Some((name, val)),
                _ => None,
            }
        } else if let Some(rest) = trimmed.strip_prefix('$') {
            rest.split_once(':').map(|(k, v)| (k.trim(), v.trim()))
        } else if let Some(rest) = trimmed.strip_prefix("--") {
            rest.split_once(':').map(|(k, v)| (k.trim(), v.trim()))
        } else if let Some((k, v)) = trimmed.split_once('=') {
            Some((k.trim(), v.trim()))
        } else {
            None
        };

        if let Some((name, val)) = parsed {
            let hex = val
                .trim_end_matches(';')
                .trim_end_matches(',')
                .trim_matches('"')
                .trim_matches('\'')
                .trim();
            if let Some(c) = parse_hex_rgb(hex) {
                map.insert(name.to_ascii_lowercase(), c);
            }
        }
    }

    let primary_keys = [
        "primary",
        "accent",
        "main-blue",
        "blue",
        "cyan",
        "purple",
        "color4",
    ];
    let secondary_keys = [
        "tertiary",
        "secondary",
        "cyan",
        "purple",
        "orange",
        "blue",
        "color6",
    ];
    let p = primary_keys.iter().find_map(|k| map.get(*k).copied())?;
    let s = secondary_keys
        .iter()
        .filter_map(|k| map.get(*k).copied())
        .find(|&c| c != p)
        .or_else(|| secondary_keys.iter().find_map(|k| map.get(*k).copied()))
        .unwrap_or(p);
    Some((p, s))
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
        assert_eq!(p.bg_elevated, Color::Reset);
        assert_eq!(p.bg_code, Color::Reset);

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

    #[test]
    fn default_theme_is_ocean_blue() {
        let p = ThemePalette::dark(true);
        assert_eq!(p.accent_primary_rgb, (108, 178, 255));
        assert_eq!(p.accent_secondary_rgb, (164, 208, 255));
    }

    #[test]
    fn all_theme_presets_have_high_contrast() {
        for preset in ThemePreset::ALL {
            let p = ThemePalette::from_preset(preset, false);
            assert!(
                contrast_ratio(p.accent_primary_rgb, p.bg_panel_rgb) >= 4.5,
                "preset {:?} primary contrast too low",
                preset
            );
            assert!(
                contrast_ratio(p.accent_secondary_rgb, p.bg_panel_rgb) >= 4.5,
                "preset {:?} secondary contrast too low",
                preset
            );
        }
    }

    #[test]
    fn matugen_css_and_scss_accents_parse() {
        let css = "@define-color background #121318;\n@define-color main-blue #b6c4ff;\n@define-color cyan #e3bada;\n";
        let (p, s) = extract_accents(WatcherSource::Matugen, css).unwrap();
        assert_eq!(p, (0xb6, 0xc4, 0xff));
        assert_eq!(s, (0xe3, 0xba, 0xda));

        let scss = "$background: #121318;\n$primary: #a8c7fa;\n";
        let (p2, s2) = extract_accents(WatcherSource::Matugen, scss).unwrap();
        assert_eq!(p2, (0xa8, 0xc7, 0xfa));
        assert_eq!(s2, (0xa8, 0xc7, 0xfa));
    }

    #[test]
    fn bright_accent_tracks_theme_preset_and_ansi_mode() {
        assert_eq!(ThemePalette::ansi().bright_accent(), Color::LightCyan);
        let ocean = ThemePalette::from_preset(ThemePreset::OceanBlue, true).bright_accent();
        let gruvbox = ThemePalette::from_preset(ThemePreset::Gruvbox, true).bright_accent();
        assert_ne!(ocean, gruvbox);
    }
}
