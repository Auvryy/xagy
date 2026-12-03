use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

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

    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::Ansi,
            Self::Ansi => Self::Watcher,
            Self::Watcher => Self::Dark,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum, Default)]
#[serde(rename_all = "lowercase")]
pub enum VisualizerMode {
    Off,
    #[default]
    Mini,
    Full,
}

impl VisualizerMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Mini => Self::Full,
            Self::Full => Self::Off,
            Self::Off => Self::Mini,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Mini => "mini",
            Self::Full => "full",
        }
    }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub mode: ThemeMode,
    #[serde(default = "default_true")]
    pub glass: bool,
    pub watcher_source: WatcherSource,
    pub watcher_path: Option<PathBuf>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            glass: true,
            watcher_source: WatcherSource::Caelestia,
            watcher_path: None,
        }
    }
}

impl ThemeConfig {
    pub fn resolved_watcher_path(&self) -> PathBuf {
        self.watcher_path
            .clone()
            .unwrap_or_else(|| self.watcher_source.default_path())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub sidebar_open: bool,
    pub sidebar_width_percent: u16,
    pub visualizer: VisualizerMode,
    pub expand_thinking_by_default: bool,
    pub diff_style: DiffStyle,
    pub show_line_numbers: bool,
    pub syntax_theme: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            sidebar_open: true,
            sidebar_width_percent: 32,
            visualizer: VisualizerMode::Mini,
            expand_thinking_by_default: false,
            diff_style: DiffStyle::Unified,
            show_line_numbers: true,
            syntax_theme: "base16-ocean.dark".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub backend: BackendConfig,
    pub theme: ThemeConfig,
    pub ui: UiConfig,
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

    pub fn default_toml() -> String {
        r#"# xagy configuration (~/.config/xagy/config.toml)

[backend]
# Any ACP-compatible stdio agent binary works here
command = "agy"
args = ["acp", "--disable-telemetry"]
dangerously_skip_permissions = false
sandbox = false

[theme]
# "dark" (Interstellar Gargantua tungsten + amber), "ansi" (terminal palette), or "watcher"
mode = "dark"
# Transparent glass background by default ([g] / Ctrl+G toggles solid deep-space void)
glass = true
# Accent watcher source when mode = "watcher": "caelestia", "matugen", or "pywal"
watcher_source = "caelestia"
# Optional override path for the accent JSON file:
# watcher_path = "/home/user/.local/state/caelestia/scheme.json"

[ui]
# Right sidebar is open by default (toggled with [Tab], auto-hides on narrow terminals)
sidebar_open = true
sidebar_width_percent = 32
# Gargantua Braille visualizer: "mini" (sidebar slot), "full", or "off" ([v] cycles)
visualizer = "mini"
expand_thinking_by_default = false
diff_style = "unified"
show_line_numbers = true
syntax_theme = "base16-ocean.dark"
"#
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
        assert!(parsed.ui.sidebar_open);
        assert_eq!(parsed.ui.visualizer, VisualizerMode::Mini);
        assert_eq!(parsed.ui.diff_style, DiffStyle::Unified);
    }

    #[test]
    fn missing_config_returns_default() {
        let cfg = Config::load_from(Path::new("/nonexistent/xagy/config.toml")).unwrap();
        assert_eq!(cfg.backend.command, "agy");
        assert!(cfg.ui.sidebar_open);
    }
}
