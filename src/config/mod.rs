use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::app::agy_settings::write_file;
use crate::app::keymap::Keys;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundPreset {
    #[default]
    Auto,
    PitchBlack,
    Midnight,
    Obsidian,
    Slate,
    TokyoIndigo,
    CatppuccinMocha,
    RosePlum,
    DeepForest,
    GruvboxWarm,
    NordPolar,
    WarmEspresso,
    SoftPaper,
}

impl BackgroundPreset {
    pub const ALL: [Self; 13] = [
        Self::Auto,
        Self::PitchBlack,
        Self::Midnight,
        Self::Obsidian,
        Self::Slate,
        Self::TokyoIndigo,
        Self::CatppuccinMocha,
        Self::RosePlum,
        Self::DeepForest,
        Self::GruvboxWarm,
        Self::NordPolar,
        Self::WarmEspresso,
        Self::SoftPaper,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::PitchBlack => "pitch-black",
            Self::Midnight => "midnight",
            Self::Obsidian => "obsidian",
            Self::Slate => "slate",
            Self::TokyoIndigo => "tokyo-indigo",
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::RosePlum => "rose-plum",
            Self::DeepForest => "deep-forest",
            Self::GruvboxWarm => "gruvbox-warm",
            Self::NordPolar => "nord-polar",
            Self::WarmEspresso => "warm-espresso",
            Self::SoftPaper => "soft-paper",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Match Theme",
            Self::PitchBlack => "OLED Black",
            Self::Midnight => "Midnight Navy",
            Self::Obsidian => "Deep Obsidian",
            Self::Slate => "Slate Blue",
            Self::TokyoIndigo => "Tokyo Indigo",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::RosePlum => "Rosé Plum",
            Self::DeepForest => "Deep Forest",
            Self::GruvboxWarm => "Gruvbox Warm",
            Self::NordPolar => "Nord Polar",
            Self::WarmEspresso => "Warm Espresso",
            Self::SoftPaper => "Soft Paper (Light)",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Self::Auto => "Matches active theme or live sync",
            Self::PitchBlack => "True pure black",
            Self::Midnight => "Deep ocean blue-black",
            Self::Obsidian => "Clean ultra-dark charcoal",
            Self::Slate => "Classic xagy slate",
            Self::TokyoIndigo => "Cool indigo night",
            Self::CatppuccinMocha => "Rich violet-slate",
            Self::RosePlum => "Muted plum dusk",
            Self::DeepForest => "Dark evergreen pine",
            Self::GruvboxWarm => "Warm earthy charcoal",
            Self::NordPolar => "Cool arctic blue-slate",
            Self::WarmEspresso => "Cozy dark coffee",
            Self::SoftPaper => "Clean warm light surface",
        }
    }

    pub fn rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Auto => None,
            Self::PitchBlack => Some((0, 0, 0)),
            Self::Midnight => Some((11, 18, 32)),
            Self::Obsidian => Some((18, 20, 26)),
            Self::Slate => Some((20, 24, 34)),
            Self::TokyoIndigo => Some((26, 27, 38)),
            Self::CatppuccinMocha => Some((30, 30, 46)),
            Self::RosePlum => Some((25, 23, 36)),
            Self::DeepForest => Some((15, 31, 26)),
            Self::GruvboxWarm => Some((40, 40, 40)),
            Self::NordPolar => Some((46, 52, 64)),
            Self::WarmEspresso => Some((33, 25, 21)),
            Self::SoftPaper => Some((246, 244, 239)),
        }
    }

    pub fn from_str_loose(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        match norm.as_str() {
            "" | "auto" | "default" | "match" | "match-theme" => Some(Self::Auto),
            "pitch-black" | "black" | "oled" | "oled-black" => Some(Self::PitchBlack),
            "midnight" | "midnight-navy" | "navy" => Some(Self::Midnight),
            "obsidian" | "deep-obsidian" | "charcoal" => Some(Self::Obsidian),
            "slate" | "slate-blue" => Some(Self::Slate),
            "tokyo-indigo" | "tokyo" | "tokyo-night" => Some(Self::TokyoIndigo),
            "catppuccin-mocha" | "catppuccin" | "mocha" => Some(Self::CatppuccinMocha),
            "rose-plum" | "rose" | "rose-pine" | "plum" => Some(Self::RosePlum),
            "deep-forest" | "forest" | "emerald" => Some(Self::DeepForest),
            "gruvbox-warm" | "gruvbox" => Some(Self::GruvboxWarm),
            "nord-polar" | "nord" => Some(Self::NordPolar),
            "warm-espresso" | "espresso" | "coffee" => Some(Self::WarmEspresso),
            "soft-paper" | "paper" | "light" => Some(Self::SoftPaper),
            _ => None,
        }
    }

    pub fn step(self, forward: bool) -> Self {
        let idx = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        let next = if forward {
            (idx + 1) % Self::ALL.len()
        } else {
            (idx + Self::ALL.len() - 1) % Self::ALL.len()
        };
        Self::ALL[next]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackgroundSpec {
    Preset(BackgroundPreset),
    CustomHex((u8, u8, u8), String),
}

impl BackgroundSpec {
    pub fn canonical_string(&self) -> String {
        match self {
            Self::Preset(p) => p.slug().to_string(),
            Self::CustomHex(_, hex) => hex.clone(),
        }
    }

    pub fn display_label(&self) -> String {
        match self {
            Self::Preset(p) => p.label().to_string(),
            Self::CustomHex(_, hex) => hex.clone(),
        }
    }

    pub fn rgb(&self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Preset(p) => p.rgb(),
            Self::CustomHex(rgb, _) => Some(*rgb),
        }
    }
}

pub fn parse_background_spec(raw: &str) -> Option<BackgroundSpec> {
    if let Some(preset) = BackgroundPreset::from_str_loose(raw) {
        return Some(BackgroundSpec::Preset(preset));
    }
    let (r, g, b) = crate::theme::contrast::parse_hex_rgb(raw)?;
    Some(BackgroundSpec::CustomHex(
        (r, g, b),
        format!("#{r:02x}{g:02x}{b:02x}"),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Ansi,
    Watcher,
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Ansi => "ansi",
            Self::Watcher => "watcher",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    #[default]
    OceanBlue,
    TokyoNight,
    Catppuccin,
    Nord,
    GlacialMint,
    RosePine,
    Gruvbox,
    Emerald,
}

impl ThemePreset {
    pub const ALL: [Self; 8] = [
        Self::OceanBlue,
        Self::TokyoNight,
        Self::Catppuccin,
        Self::Nord,
        Self::GlacialMint,
        Self::RosePine,
        Self::Gruvbox,
        Self::Emerald,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OceanBlue => "Ocean Blue",
            Self::TokyoNight => "Tokyo Night",
            Self::Catppuccin => "Catppuccin Mocha",
            Self::Nord => "Nord Frost",
            Self::GlacialMint => "Glacial Mint",
            Self::RosePine => "Rose Pine",
            Self::Gruvbox => "Gruvbox Warm",
            Self::Emerald => "Emerald Slate",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Self::OceanBlue => "Default blue",
            Self::TokyoNight => "Indigo & lavender",
            Self::Catppuccin => "Soft sapphire & mauve",
            Self::Nord => "Arctic frost & slate blue",
            Self::GlacialMint => "Mint & pale blue",
            Self::RosePine => "Muted iris & warm rose",
            Self::Gruvbox => "Warm aqua & amber gold",
            Self::Emerald => "Seafoam green & sky blue",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum WatcherSource {
    #[default]
    Caelestia,
    Matugen,
    Pywal,
}

impl WatcherSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Caelestia => "Caelestia",
            Self::Matugen => "Matugen",
            Self::Pywal => "Pywal",
        }
    }

    pub fn default_path(self) -> PathBuf {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        match self {
            Self::Caelestia => home.join(".local/state/caelestia/scheme.json"),
            Self::Matugen => dirs::config_dir()
                .unwrap_or_else(|| home.join(".config"))
                .join("matugen/colors.json"),
            Self::Pywal => dirs::cache_dir()
                .unwrap_or_else(|| home.join(".cache"))
                .join("wal/colors.json"),
        }
    }

    pub fn detect_path(self) -> PathBuf {
        match self {
            Self::Caelestia | Self::Pywal => self.default_path(),
            Self::Matugen => detect_matugen_path().unwrap_or_else(|| self.default_path()),
        }
    }
}

fn expand_tilde(raw: &str, home: &Path) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest)
    } else if raw == "~" {
        home.to_path_buf()
    } else {
        PathBuf::from(raw)
    }
}

fn detect_matugen_path() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let config_dir = dirs::config_dir().unwrap_or_else(|| home.join(".config"));
    let cache_dir = dirs::cache_dir().unwrap_or_else(|| home.join(".cache"));
    let state_dir = dirs::state_dir().unwrap_or_else(|| home.join(".local/state"));

    let json_candidates = [
        config_dir.join("matugen/colors.json"),
        cache_dir.join("matugen/colors.json"),
        state_dir.join("matugen/colors.json"),
    ];
    if let Some(p) = json_candidates.into_iter().find(|p| p.exists()) {
        return Some(p);
    }

    let matugen_toml = config_dir.join("matugen/config.toml");
    if let Ok(raw) = fs::read_to_string(&matugen_toml)
        && let Ok(val) = toml::from_str::<toml::Value>(&raw)
        && let Some(templates) = val.get("templates").and_then(|v| v.as_table())
    {
        let mut outs: Vec<PathBuf> = templates
            .values()
            .filter_map(|tpl| tpl.get("output_path").and_then(|v| v.as_str()))
            .map(|s| expand_tilde(s, &home))
            .filter(|p| p.exists())
            .collect();
        outs.sort_by_key(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext == "json" {
                0
            } else if name == "colors.css" {
                1
            } else if ext == "css" {
                2
            } else if ext == "scss" {
                3
            } else {
                4
            }
        });
        if let Some(best) = outs.into_iter().find(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("json" | "css" | "scss")
            )
        }) {
            return Some(best);
        }
    }

    let fallback_candidates = [
        config_dir.join("colors/colors.css"),
        config_dir.join("waybar/colors.css"),
        config_dir.join("gtk-3.0/colors.css"),
    ];
    fallback_candidates.into_iter().find(|p| p.exists())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum DiffStyle {
    #[default]
    Unified,
    Split,
}

impl DiffStyle {
    pub fn toggle(self) -> Self {
        match self {
            Self::Unified => Self::Split,
            Self::Split => Self::Unified,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unified => "unified",
            Self::Split => "split",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackendConfig {
    pub command: String,
    pub args: Vec<String>,
    pub dangerously_skip_permissions: bool,
    pub sandbox: bool,
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            command: "agy".to_string(),
            args: vec!["acp".to_string(), "--disable-telemetry".to_string()],
            dangerously_skip_permissions: false,
            sandbox: false,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_background() -> String {
    "auto".to_string()
}

fn default_system() -> String {
    "system".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub mode: ThemeMode,
    #[serde(default)]
    pub preset: ThemePreset,
    #[serde(default = "default_true")]
    pub glass: bool,
    #[serde(default = "default_background")]
    pub background: String,
    pub watcher_source: WatcherSource,
    pub watcher_path: Option<PathBuf>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            preset: ThemePreset::OceanBlue,
            glass: true,
            background: default_background(),
            watcher_source: WatcherSource::Caelestia,
            watcher_path: None,
        }
    }
}

impl ThemeConfig {
    pub fn resolved_watcher_path(&self) -> PathBuf {
        self.watcher_path
            .clone()
            .unwrap_or_else(|| self.watcher_source.detect_path())
    }

    pub fn background_spec(&self) -> BackgroundSpec {
        parse_background_spec(&self.background)
            .unwrap_or(BackgroundSpec::Preset(BackgroundPreset::Auto))
    }

    pub fn background_label(&self) -> String {
        self.background_spec().display_label()
    }

    pub fn display_label(&self) -> String {
        match self.mode {
            ThemeMode::Dark => self.preset.label().to_string(),
            ThemeMode::Ansi => "Terminal ANSI".to_string(),
            ThemeMode::Watcher => format!("{} Sync", self.watcher_source.label()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SidebarTab {
    #[default]
    Thinking,
    Tools,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ActivityTab {
    #[default]
    Activity,
    Agents,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub sidebar_open: bool,
    #[serde(default = "default_true")]
    pub show_inspector: bool,
    #[serde(default = "default_true")]
    pub show_activity: bool,
    pub sidebar_tab: SidebarTab,
    pub activity_tab: ActivityTab,
    pub sidebar_width_percent: u16,
    pub expand_thinking_by_default: bool,
    pub diff_style: DiffStyle,
    pub show_line_numbers: bool,
    pub syntax_theme: String,
    pub vim_mode: bool,
    /// Parts of the line at the top, see `/statusline`.
    pub status_line: Vec<String>,
    /// Parts of the window title, see `/title`. Empty leaves the title alone.
    pub window_title: Vec<String>,
    /// Commands that print the `script` part of the two.
    pub status_command: String,
    pub title_command: String,
    /// How clicked file links open: "system" (OS default), "editor" (agy/$EDITOR), or a command (e.g. "nvim", "code").
    #[serde(default = "default_system")]
    pub link_opener: String,
    /// How clicked folder links open: "system" (OS file manager) or a command (e.g. "yazi", "ranger", "thunar").
    #[serde(default = "default_system")]
    pub folder_opener: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            sidebar_open: false,
            show_inspector: true,
            show_activity: true,
            sidebar_tab: SidebarTab::Thinking,
            activity_tab: ActivityTab::Activity,
            sidebar_width_percent: 32,
            expand_thinking_by_default: false,
            diff_style: DiffStyle::Unified,
            show_line_numbers: true,
            syntax_theme: "base16-ocean.dark".to_string(),
            vim_mode: false,
            status_line: ["model", "mode", "context", "speed"].map(Into::into).into(),
            window_title: ["conversation", "app"].map(Into::into).into(),
            status_command: String::new(),
            title_command: String::new(),
            link_opener: default_system(),
            folder_opener: default_system(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NotificationMode {
    #[default]
    Auto,
    Desktop,
    Terminal,
    Bell,
    Off,
}

impl NotificationMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Desktop => "desktop",
            Self::Terminal => "terminal",
            Self::Bell => "bell",
            Self::Off => "off",
        }
    }

    pub fn step(self, forward: bool) -> Self {
        const ALL: [NotificationMode; 5] = [
            NotificationMode::Auto,
            NotificationMode::Desktop,
            NotificationMode::Terminal,
            NotificationMode::Bell,
            NotificationMode::Off,
        ];
        let idx = ALL.iter().position(|&m| m == self).unwrap_or(0);
        let next = if forward {
            (idx + 1) % ALL.len()
        } else {
            (idx + ALL.len() - 1) % ALL.len()
        };
        ALL[next]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NotificationWhen {
    #[default]
    Unfocused,
    Always,
}

impl NotificationWhen {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unfocused => "unfocused",
            Self::Always => "always",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Unfocused => Self::Always,
            Self::Always => Self::Unfocused,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationConfig {
    pub mode: NotificationMode,
    pub when: NotificationWhen,
    #[serde(default = "default_true")]
    pub bell: bool,
    #[serde(default = "default_true")]
    pub preview: bool,
    #[serde(default = "default_true")]
    pub on_done: bool,
    #[serde(default = "default_true")]
    pub on_reply: bool,
    #[serde(default = "default_true")]
    pub on_question: bool,
    #[serde(default = "default_true")]
    pub on_permission: bool,
    #[serde(default = "default_true")]
    pub on_error: bool,
    pub command: String,
    /// Icon path/name: empty uses built-in xagy logo; "default" uses system theme icons.
    pub icon: String,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            mode: NotificationMode::Auto,
            when: NotificationWhen::Unfocused,
            bell: true,
            preview: true,
            on_done: true,
            on_reply: true,
            on_question: true,
            on_permission: true,
            on_error: true,
            command: String::new(),
            icon: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub backend: BackendConfig,
    pub theme: ThemeConfig,
    pub ui: UiConfig,
    pub notifications: NotificationConfig,
    /// Changed shortcuts, see `/keybindings`.
    pub keys: Keys,
}

impl Config {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| {
                dirs::home_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join(".config")
            })
            .join("xagy")
            .join("config.toml")
    }

    pub fn load() -> Result<Self> {
        let path = Self::config_path();
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read config from {}", path.display()))?;
        let parsed: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML config at {}", path.display()))?;
        Ok(parsed)
    }

    /// Write what is different from `before`. Comments, and changes made by another window, stay.
    pub fn save_changes(&self, before: &Self, path: &Path) -> Result<()> {
        let old = toml_edit::ser::to_document(before)?;
        let new = toml_edit::ser::to_document(self)?;
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let mut file: toml_edit::DocumentMut = raw
            .parse()
            .with_context(|| format!("{} has a mistake", path.display()))?;
        let mut changed = false;
        for section in ["backend", "theme", "ui", "notifications", "keys"] {
            let part = |doc: &toml_edit::DocumentMut| {
                let table = doc.get(section).and_then(|i| i.as_table_like());
                let pairs = table.into_iter().flat_map(|t| t.iter());
                pairs
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect::<BTreeMap<_, _>>()
            };
            let (old, new) = (part(&old), part(&new));
            let same = |key: &String| {
                old.get(key).map(|v| v.to_string()) == new.get(key).map(|v| v.to_string())
            };
            let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
            for key in keys.into_iter().filter(|k| !same(k)) {
                let table = file
                    .entry(section)
                    .or_insert_with(toml_edit::table)
                    .as_table_like_mut()
                    .with_context(|| format!("[{section}] in {} is no table", path.display()))?;
                match new.get(key) {
                    Some(value) => table.insert(key, value.clone()),
                    None => table.remove(key),
                };
                changed = true;
            }
        }
        if changed {
            write_file(path, &file.to_string())?;
        }
        Ok(())
    }

    pub fn default_toml() -> String {
        r##"# xagy configuration (~/.config/xagy/config.toml)

[backend]
# Any ACP-compatible stdio agent binary works here
command = "agy"
args = ["acp", "--disable-telemetry"]
dangerously_skip_permissions = false
sandbox = false

[theme]
# "dark" (built-in preset), "ansi" (terminal palette), or "watcher" (matugen / caelestia / pywal)
mode = "dark"
# Built-in preset when mode = "dark": "ocean-blue" (default), "tokyo-night", "catppuccin", "nord", "glacial-mint", "rose-pine", "gruvbox", "emerald"
preset = "ocean-blue"
# Transparent glass background by default (Ctrl+G toggles solid background)
glass = true
# Solid background color when glass = false ("auto" matches theme, preset slug, or "#rrggbb" hex)
background = "auto"
# Accent watcher source when mode = "watcher": "caelestia", "matugen", or "pywal"
watcher_source = "caelestia"
# Optional override path for the accent JSON/CSS file:
# watcher_path = "/home/user/.local/state/caelestia/scheme.json"

[ui]
# Remembered across restarts when toggled (Tab, Alt+1/Alt+2, clicking tabs, or /settings)
sidebar_open = false
show_inspector = true
show_activity = true
sidebar_tab = "thinking"
activity_tab = "activity"
sidebar_width_percent = 32
expand_thinking_by_default = false
diff_style = "unified"
show_line_numbers = true
syntax_theme = "base16-ocean.dark"
# Vim keybindings in the prompt and chat (/vim toggles)
vim_mode = false
# Parts of the top line and the window title (/statusline and /title change them)
status_line = ["model", "mode", "context", "speed"]
window_title = ["conversation", "app"]
# Commands that print the "script" part of the two
# status_command = "~/bin/status.sh"
# title_command = "~/bin/title.sh"
# How clicked file/folder links open ("system", "editor", or any command like "nvim", "code", "yazi")
link_opener = "system"
folder_opener = "system"

[notifications]
# Delivery mode: "auto" (notify-send/osascript when available, else terminal OSC), "desktop", "terminal", "bell", or "off"
mode = "auto"
# "unfocused" (only when terminal lacks focus) or "always"
when = "unfocused"
bell = true
preview = true
on_done = true
on_reply = true
on_question = true
on_permission = true
on_error = true
# Optional shell command run with XAGY_NOTIFY_{KIND,TITLE,BODY,URGENCY,WORKSPACE,SESSION}
# command = ""
# Icon path or theme icon name; leave empty for built-in xagy logo or "default" for system icons
# icon = ""

# Shortcuts that differ from the built-in ones (/keybindings changes them)
# [keys]
# model = "f3"
"##
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_toml_round_trips() {
        let parsed: Config = toml::from_str(&Config::default_toml()).expect("valid default toml");
        assert_eq!(parsed.backend.command, "agy");
        assert_eq!(parsed.theme.mode, ThemeMode::Dark);
        assert_eq!(parsed.theme.preset, ThemePreset::OceanBlue);
        assert_eq!(parsed.theme.background, "auto");
        assert!(!parsed.ui.sidebar_open);
        assert!(parsed.ui.show_inspector);
        assert!(parsed.ui.show_activity);
        assert_eq!(parsed.ui.sidebar_tab, SidebarTab::Thinking);
        assert_eq!(parsed.ui.activity_tab, ActivityTab::Activity);
        assert_eq!(parsed.ui.diff_style, DiffStyle::Unified);
        assert!(!parsed.ui.vim_mode);

        // Older config files without the new sidebar/tab keys still load with sensible defaults
        let old: Config = toml::from_str("[ui]\nsidebar_open = true\n").unwrap();
        assert!(old.ui.sidebar_open);
        assert!(old.ui.show_inspector);
        assert!(old.ui.show_activity);
        assert_eq!(old.ui.sidebar_tab, SidebarTab::Thinking);
        assert_eq!(old.ui.activity_tab, ActivityTab::Activity);
    }

    #[test]
    fn missing_config_returns_default() {
        let cfg = Config::load_from(Path::new("/nonexistent/xagy/config.toml")).unwrap();
        assert_eq!(cfg.backend.command, "agy");
        assert!(!cfg.ui.sidebar_open);
    }

    #[test]
    fn saving_keeps_comments_and_what_others_changed() {
        let dir = std::env::temp_dir().join(format!("xagy-config-{}", std::process::id()));
        let path = dir.join("config.toml");
        let before = Config::default();
        let mut mine = before.clone();
        mine.ui.vim_mode = true;
        mine.keys.insert("model".into(), "ctrl+o".into());
        mine.save_changes(&before, &path).unwrap();
        let first = Config::load_from(&path).unwrap();
        assert!(first.ui.vim_mode && first.keys["model"].as_str() == Some("ctrl+o"));
        // Only what was changed is in the file
        assert!(!fs::read_to_string(&path).unwrap().contains("glass"));

        // Another window, or the user, changes the file
        fs::write(
            &path,
            "# mine\n[ui]\nvim_mode = true # yes\nshow_line_numbers = false\n",
        )
        .unwrap();
        let before = mine.clone();
        mine.theme.glass = false;
        mine.keys.clear();
        mine.save_changes(&before, &path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with("# mine") && text.contains("# yes"),
            "{text}"
        );
        let now = Config::load_from(&path).unwrap();
        assert!(!now.theme.glass && !now.ui.show_line_numbers && now.keys.is_empty());

        fs::write(&path, "[ui\nbroken").unwrap();
        assert!(before.save_changes(&mine, &path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[ui\nbroken");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn background_spec_parses_presets_aliases_and_hex() {
        assert_eq!(
            parse_background_spec("auto"),
            Some(BackgroundSpec::Preset(BackgroundPreset::Auto))
        );
        assert_eq!(
            parse_background_spec("BLACK"),
            Some(BackgroundSpec::Preset(BackgroundPreset::PitchBlack))
        );
        assert_eq!(
            parse_background_spec("paper"),
            Some(BackgroundSpec::Preset(BackgroundPreset::SoftPaper))
        );
        assert_eq!(
            parse_background_spec(" #0D1117 "),
            Some(BackgroundSpec::CustomHex(
                (13, 17, 23),
                "#0d1117".to_string()
            ))
        );
        assert_eq!(parse_background_spec("not-a-color"), None);
    }
}
