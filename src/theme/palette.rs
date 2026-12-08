use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use ratatui::style::Color;
use serde_json::Value;

use crate::config::{ThemeConfig, ThemeMode, ThemePreset, WatcherSource};
use crate::theme::contrast::{ensure_contrast, lerp_rgb, parse_hex_rgb, relative_luminance, rgb};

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

pub fn preset_background(preset: ThemePreset) -> RgbTuple {
    match preset {
        ThemePreset::OceanBlue => (20, 24, 34),
        ThemePreset::TokyoNight => (26, 27, 38),
        ThemePreset::Catppuccin => (30, 30, 46),
        ThemePreset::Nord => (46, 52, 64),
        ThemePreset::GlacialMint => (15, 28, 30),
        ThemePreset::RosePine => (25, 23, 36),
        ThemePreset::Gruvbox => (40, 40, 40),
        ThemePreset::Emerald => (15, 29, 24),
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
        let bg_override = if cfg.glass {
            None
        } else {
            cfg.background_spec().rgb()
        };
        match cfg.mode {
            ThemeMode::Dark => Self::from_preset_with_bg(cfg.preset, cfg.glass, bg_override),
            ThemeMode::Ansi => Self::ansi(),
            ThemeMode::Watcher => {
                let path = cfg.resolved_watcher_path();
                Self::from_watcher_file_with_bg(
                    cfg.preset,
                    cfg.glass,
                    bg_override,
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
        Self::from_preset_with_bg(preset, glass, None)
    }

    pub fn from_preset_with_bg(
        preset: ThemePreset,
        glass: bool,
        bg_override: Option<RgbTuple>,
    ) -> Self {
        let solid_bg_rgb = if glass {
            preset_background(preset)
        } else {
            bg_override.unwrap_or_else(|| preset_background(preset))
        };
        let is_light = !glass && relative_luminance(solid_bg_rgb) >= 0.179;

        let (bg_panel_rgb, bg_code_rgb, hairline_solid_rgb, diff_add_bg_rgb, diff_del_bg_rgb) =
            if solid_bg_rgb == (20, 24, 34) {
                (
                    (30, 36, 50),
                    (24, 29, 41),
                    (68, 78, 96),
                    (18, 44, 34),
                    (54, 22, 28),
                )
            } else if is_light {
                (
                    lerp_rgb(solid_bg_rgb, (0, 0, 0), 0.06),
                    lerp_rgb(solid_bg_rgb, (0, 0, 0), 0.04),
                    lerp_rgb(solid_bg_rgb, (0, 0, 0), 0.22),
                    lerp_rgb(solid_bg_rgb, (34, 160, 96), 0.16),
                    lerp_rgb(solid_bg_rgb, (210, 56, 68), 0.16),
                )
            } else {
                let panel_raw = lerp_rgb(solid_bg_rgb, (255, 255, 255), 0.06);
                let panel = (
                    panel_raw.0.max(15),
                    panel_raw.1.max(15),
                    panel_raw.2.max(15),
                );
                (
                    panel,
                    lerp_rgb(solid_bg_rgb, panel, 0.45),
                    lerp_rgb(solid_bg_rgb, (255, 255, 255), 0.22),
                    lerp_rgb(solid_bg_rgb, (24, 140, 82), 0.22),
                    lerp_rgb(solid_bg_rgb, (168, 42, 54), 0.22),
                )
            };

        let (raw_primary, raw_secondary) = preset_accents(preset);
        let (
            accent_primary_rgb,
            accent_secondary_rgb,
            fg_primary_rgb,
            fg_secondary_rgb,
            fg_muted_rgb,
            fg_dim_rgb,
            success_rgb,
            warning_rgb,
            error_rgb,
            thinking_fg_rgb,
            thinking_border_rgb,
        ) = if is_light {
            (
                ensure_contrast(raw_primary, bg_panel_rgb, 4.8),
                ensure_contrast(raw_secondary, bg_panel_rgb, 4.5),
                ensure_contrast((24, 28, 38), bg_panel_rgb, 7.0),
                ensure_contrast((46, 54, 68), bg_panel_rgb, 5.5),
                ensure_contrast((78, 88, 104), bg_panel_rgb, 4.5),
                ensure_contrast((102, 112, 128), bg_panel_rgb, 3.8),
                ensure_contrast((22, 136, 82), bg_panel_rgb, 4.5),
                ensure_contrast((166, 110, 12), bg_panel_rgb, 4.5),
                ensure_contrast((192, 46, 58), bg_panel_rgb, 4.5),
                ensure_contrast((70, 80, 96), bg_panel_rgb, 4.5),
                hairline_solid_rgb,
            )
        } else {
            (
                ensure_contrast(raw_primary, bg_panel_rgb, 4.5),
                ensure_contrast(raw_secondary, bg_panel_rgb, 4.5),
                ensure_contrast((252, 253, 255), bg_panel_rgb, 7.0),
                ensure_contrast((238, 243, 250), bg_panel_rgb, 5.5),
                ensure_contrast((212, 222, 236), bg_panel_rgb, 4.5),
                ensure_contrast((188, 200, 218), bg_panel_rgb, 4.0),
                ensure_contrast((124, 240, 184), bg_panel_rgb, 4.5),
                ensure_contrast((248, 218, 136), bg_panel_rgb, 4.5),
                ensure_contrast((252, 134, 134), bg_panel_rgb, 4.5),
                ensure_contrast((214, 224, 238), bg_panel_rgb, 4.5),
                (156, 170, 190),
            )
        };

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
            rgb(bg_code_rgb)
        };
        let hairline = if glass {
            rgb((156, 170, 190))
        } else {
            rgb(hairline_solid_rgb)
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
            fg_primary: rgb(fg_primary_rgb),
            fg_secondary: rgb(fg_secondary_rgb),
            fg_muted: rgb(fg_muted_rgb),
            fg_dim: rgb(fg_dim_rgb),
            accent_primary: rgb(accent_primary_rgb),
            accent_secondary: rgb(accent_secondary_rgb),
            accent_primary_rgb,
            accent_secondary_rgb,
            success: rgb(success_rgb),
            warning: rgb(warning_rgb),
            error: rgb(error_rgb),
            diff_add_fg: rgb(success_rgb),
            diff_add_bg: if glass {
                Color::Reset
            } else {
                rgb(diff_add_bg_rgb)
            },
            diff_del_fg: rgb(error_rgb),
            diff_del_bg: if glass {
                Color::Reset
            } else {
                rgb(diff_del_bg_rgb)
            },
            diff_hunk_fg: rgb(accent_secondary_rgb),
            thinking_fg: rgb(thinking_fg_rgb),
            thinking_border: rgb(thinking_border_rgb),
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
        Self::from_watcher_file_with_bg(preset, glass, None, source, path)
    }

    pub fn from_watcher_file_with_bg(
        preset: ThemePreset,
        glass: bool,
        bg_override: Option<RgbTuple>,
        source: WatcherSource,
        path: &Path,
    ) -> Self {
        let raw = fs::read_to_string(path).ok();
        let watcher_bg = if !glass && bg_override.is_none() {
            raw.as_deref().and_then(|s| extract_background(source, s))
        } else {
            bg_override
        };
        let mut base = Self::from_preset_with_bg(preset, glass, watcher_bg);
        base.mode = ThemeMode::Watcher;
        let Some(raw) = raw else {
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
        if relative_luminance(self.bg_panel_rgb) >= 0.179 {
            let darkened = lerp_rgb(self.accent_primary_rgb, (0, 0, 0), 0.22);
            return rgb(ensure_contrast(darkened, self.bg_panel_rgb, 7.0));
        }
        let lifted = lerp_rgb(self.accent_primary_rgb, (255, 255, 255), 0.28);
        rgb(ensure_contrast(lifted, self.bg_panel_rgb, 8.5))
    }

    pub fn bright_warning(&self) -> Color {
        if self.is_ansi {
            return Color::LightYellow;
        }
        if relative_luminance(self.bg_panel_rgb) >= 0.179 {
            return rgb(ensure_contrast((145, 92, 8), self.bg_panel_rgb, 4.5));
        }
        rgb(lerp_rgb((248, 218, 136), (255, 255, 255), 0.18))
    }

    pub fn bright_error(&self) -> Color {
        if self.is_ansi {
            return Color::LightRed;
        }
        if relative_luminance(self.bg_panel_rgb) >= 0.179 {
            return rgb(ensure_contrast((176, 36, 48), self.bg_panel_rgb, 4.5));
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

pub fn extract_background(source: WatcherSource, raw: &str) -> Option<RgbTuple> {
    match source {
        WatcherSource::Matugen => {
            if let Ok(val) = serde_json::from_str::<Value>(raw) {
                return val
                    .pointer("/colors/dark/background")
                    .or_else(|| val.pointer("/colors/background/dark"))
                    .or_else(|| val.pointer("/colors/dark/surface"))
                    .or_else(|| val.pointer("/colors/background"))
                    .or_else(|| val.get("background"))
                    .and_then(Value::as_str)
                    .and_then(parse_hex_rgb);
            }
            let map = parse_css_scss_colors(raw);
            ["background", "surface", "base", "bg"]
                .iter()
                .find_map(|k| map.get(*k).copied())
        }
        WatcherSource::Caelestia => {
            let val: Value = serde_json::from_str(raw).ok()?;
            let cols = val.get("colours")?;
            cols.get("background")
                .or_else(|| cols.get("surface"))
                .or_else(|| cols.get("base"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)
        }
        WatcherSource::Pywal => {
            let val: Value = serde_json::from_str(raw).ok()?;
            val.pointer("/special/background")
                .or_else(|| val.pointer("/colors/color0"))
                .and_then(Value::as_str)
                .and_then(parse_hex_rgb)
        }
    }
}

fn parse_css_scss_colors(raw: &str) -> HashMap<String, RgbTuple> {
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
    map
}

fn extract_matugen_text_accents(raw: &str) -> Option<(RgbTuple, RgbTuple)> {
    let map = parse_css_scss_colors(raw);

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

    #[test]
    fn custom_and_preset_solid_backgrounds_preserve_high_contrast() {
        use crate::config::BackgroundPreset;

        for bg_preset in BackgroundPreset::ALL {
            for theme_preset in ThemePreset::ALL {
                let p = ThemePalette::from_preset_with_bg(theme_preset, false, bg_preset.rgb());
                assert!(
                    contrast_ratio(p.accent_primary_rgb, p.bg_panel_rgb) >= 4.45,
                    "low contrast for ({:?}, {:?})",
                    theme_preset,
                    bg_preset
                );
                assert!(
                    contrast_ratio(p.accent_secondary_rgb, p.bg_panel_rgb) >= 4.45,
                    "low secondary contrast for ({:?}, {:?})",
                    theme_preset,
                    bg_preset
                );
            }
        }

        for (hex, min_fg) in [
            ((0, 0, 0), 6.9),
            ((13, 17, 23), 6.9),
            ((128, 128, 128), 4.5),
            ((255, 255, 255), 6.9),
        ] {
            let p = ThemePalette::from_preset_with_bg(ThemePreset::OceanBlue, false, Some(hex));
            assert_eq!(p.bg_base, Color::Rgb(hex.0, hex.1, hex.2));
            let fg_rgb = match p.fg_primary {
                Color::Rgb(r, g, b) => (r, g, b),
                _ => panic!("expected RGB fg_primary"),
            };
            assert!(
                contrast_ratio(fg_rgb, p.bg_panel_rgb) >= min_fg,
                "fg contrast too low on {:?}",
                hex
            );
        }

        // Glass mode ignores solid background override so text stays luminous on Color::Reset
        let glass_with_light_bg =
            ThemePalette::from_preset_with_bg(ThemePreset::OceanBlue, true, Some((246, 244, 239)));
        assert_eq!(glass_with_light_bg.bg_base, Color::Reset);
        assert_eq!(glass_with_light_bg.fg_primary, Color::Rgb(252, 253, 255));
    }

    #[test]
    fn watcher_extracts_backgrounds_for_matugen_caelestia_and_pywal() {
        let caelestia = r##"{"colours":{"background":"#11111b","primary":"#89b4fa"}}"##;
        assert_eq!(
            extract_background(WatcherSource::Caelestia, caelestia),
            Some((0x11, 0x11, 0x1b))
        );
        let matugen_css = "@define-color background #121318;\n@define-color primary #b6c4ff;\n";
        assert_eq!(
            extract_background(WatcherSource::Matugen, matugen_css),
            Some((0x12, 0x13, 0x18))
        );
        let pywal = r##"{"special":{"background":"#0c0e14"},"colors":{"color4":"#224488"}}"##;
        assert_eq!(
            extract_background(WatcherSource::Pywal, pywal),
            Some((0x0c, 0x0e, 0x14))
        );
    }
}
