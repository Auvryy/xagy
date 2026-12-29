//! agy's `settings.json`, edited through a list of settings instead of fixed fields.
//!
//! The list ships in `assets/agy-settings.json`, in the format of the schema Google publishes.
//! Refreshing it in `/settings` downloads that schema, so settings added by a newer agy show up
//! without a new xagy.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

pub const SCHEMA_URL: &str = "https://antigravity.google/schemas/v1/settings.json";
const BUNDLED: &str = include_str!("../../assets/agy-settings.json");

/// Settings that only change agy's own screen. xagy does not show them.
const AGY_SCREEN_ONLY: &[&str] = &[
    "agentViewOnStart",
    "altScreenMode",
    "clearScrollbackOnResize",
    "colorScheme",
    "copyOnSelect",
    "darkColorScheme",
    "disableSlashCommands",
    "editorMode",
    "hideActiveItems",
    "historySize",
    "lightColorScheme",
    "pickerGrouping",
    "runningLightSpeed",
    "sharedServer",
    "showFeedbackSurvey",
    "showThinking",
    "showTips",
    "terminalTitle",
    "useTerminalCursor",
    "verbosity",
    "vimInsertFirst",
];

/// Edited elsewhere in xagy.
const HANDLED_ELSEWHERE: &[&str] = &["$schema", "model"];

#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    Toggle,
    Choice(Vec<String>),
    /// Multiple items from a fixed list (stored as JSON array of strings).
    MultiChoice(Vec<String>),
    /// Free text, with values to step through.
    Text(Vec<String>),
    Number,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingSpec {
    pub key: String,
    pub label: String,
    pub help: String,
    pub kind: SettingKind,
    pub default: Value,
}

impl SettingSpec {
    pub fn agy_screen_only(&self) -> bool {
        AGY_SCREEN_ONLY.contains(&self.key.as_str())
    }

    /// Any text is allowed.
    pub fn is_text(&self) -> bool {
        matches!(self.kind, SettingKind::Text(_))
    }
}

/// `someKeyName` → `Some key name`
fn humanize(key: &str) -> String {
    let mut out = String::new();
    for (i, ch) in key.chars().enumerate() {
        if i == 0 {
            out.extend(ch.to_uppercase());
        } else if ch.is_uppercase() {
            out.push(' ');
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn parse_schema(raw: &str) -> Option<Vec<SettingSpec>> {
    let root: Value = serde_json::from_str(raw).ok()?;
    let props = root.get("properties")?.as_object()?;
    let strings = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for (key, spec) in props {
        if HANDLED_ELSEWHERE.contains(&key.as_str())
            || spec.get("deprecated").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let choices = strings(spec.get("enum"));
        let item_choices = spec
            .get("items")
            .and_then(|items| items.get("enum"))
            .map(|e| strings(Some(e)))
            .unwrap_or_default();
        let kind = match spec.get("type").and_then(Value::as_str) {
            Some("boolean") => SettingKind::Toggle,
            Some("string") if !choices.is_empty() => SettingKind::Choice(choices),
            Some("string") => SettingKind::Text(strings(spec.get("examples"))),
            Some("array") if !item_choices.is_empty() => SettingKind::MultiChoice(item_choices),
            Some("integer" | "number") => SettingKind::Number,
            // Other lists and objects need a real editor
            _ => continue,
        };
        let help = spec
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let label = spec
            .get("title")
            .and_then(Value::as_str)
            .map_or_else(|| humanize(key), str::to_string);
        let default = spec.get("default").cloned().unwrap_or_else(|| match kind {
            SettingKind::Toggle => json!(false),
            SettingKind::MultiChoice(_) => json!([]),
            _ => json!(""),
        });
        out.push(SettingSpec {
            key: key.clone(),
            label,
            help,
            kind,
            default,
        });
    }
    (!out.is_empty()).then_some(out)
}

/// The shipped list, updated with a downloaded schema if there is one.
pub fn load_specs(downloaded: Option<&Path>) -> Vec<SettingSpec> {
    let mut specs = parse_schema(BUNDLED).unwrap_or_default();
    if let Some(newer) = downloaded
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| parse_schema(&raw))
    {
        for spec in newer {
            if let Some(known) = specs.iter_mut().find(|s| s.key == spec.key) {
                // Keep the shorter wording, and values the published schema does not list yet
                let kind = match (&known.kind, spec.kind) {
                    (SettingKind::Choice(ours), SettingKind::Choice(mut theirs)) => {
                        for v in ours {
                            if !theirs.contains(v) {
                                theirs.push(v.clone());
                            }
                        }
                        SettingKind::Choice(theirs)
                    }
                    (SettingKind::MultiChoice(ours), SettingKind::MultiChoice(mut theirs)) => {
                        for v in ours {
                            if !theirs.contains(v) {
                                theirs.push(v.clone());
                            }
                        }
                        SettingKind::MultiChoice(theirs)
                    }
                    (SettingKind::Text(ours), SettingKind::Text(_)) => {
                        SettingKind::Text(ours.clone())
                    }
                    (_, theirs) => theirs,
                };
                known.kind = kind;
                known.default = spec.default;
            } else {
                specs.push(spec);
            }
        }
    }
    specs
}

pub fn schema_cache_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|c| c.join("xagy/agy-settings-schema.json"))
}

#[derive(Debug, Clone, Default)]
pub struct AgySettings {
    pub specs: Vec<SettingSpec>,
    pub values: Map<String, Value>,
}

impl AgySettings {
    pub fn load(path: Option<&Path>, schema: Option<&Path>) -> Self {
        let values = path.and_then(|p| read_settings(p).ok()).unwrap_or_default();
        Self {
            specs: load_specs(schema),
            values,
        }
    }

    /// The saved value, or agy's default.
    pub fn get(&self, key: &str) -> Value {
        self.values.get(key).cloned().unwrap_or_else(|| {
            self.specs
                .iter()
                .find(|s| s.key == key)
                .map_or(Value::Null, |s| s.default.clone())
        })
    }

    pub fn is_on(&self, key: &str) -> bool {
        self.get(key) == Value::Bool(true)
    }

    pub fn text(&self, key: &str) -> String {
        self.get(key).as_str().unwrap_or("").to_string()
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.get(key)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    }

    pub fn list_has(&self, key: &str, item: &str) -> bool {
        self.get(key)
            .as_array()
            .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(item)))
    }

    pub fn display(&self, spec: &SettingSpec) -> String {
        match self.get(&spec.key) {
            Value::Bool(b) => if b { "on" } else { "off" }.to_string(),
            Value::String(s) if s.is_empty() && spec.key == "agentMode" => {
                "request review".to_string()
            }
            Value::String(s) if s.is_empty() => "default".to_string(),
            Value::String(s) => s,
            Value::Array(arr) => {
                let items: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
                if items.is_empty() {
                    "off".to_string()
                } else {
                    items.join(", ")
                }
            }
            other => other.to_string(),
        }
    }

    /// The value one step to the right or left. None if it has to be typed or multi-selected.
    pub fn stepped(&self, spec: &SettingSpec, forward: bool) -> Option<Value> {
        let options = match &spec.kind {
            SettingKind::Toggle => return Some(json!(!self.is_on(&spec.key))),
            SettingKind::Choice(v) | SettingKind::Text(v) => v,
            SettingKind::MultiChoice(_) | SettingKind::Number => return None,
        };
        if options.is_empty() {
            return None;
        }
        let current = self.text(&spec.key);
        let next = match (options.iter().position(|o| *o == current), forward) {
            (Some(i), true) => (i + 1) % options.len(),
            (Some(i), false) => (i + options.len() - 1) % options.len(),
            (None, _) => 0,
        };
        Some(json!(options[next]))
    }
}

/// Read `settings.json`. A missing or empty file is an empty object, a broken one an error.
pub fn read_settings(path: &Path) -> io::Result<Map<String, Value>> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e),
    };
    let raw = raw.trim_start_matches('\u{feff}');
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(raw).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not valid JSON ({e})", path.display()),
        )
    })
}

/// Change only the given keys and keep the rest. A broken file is never overwritten.
pub fn write_settings(path: &Path, changes: &[(&str, Value)]) -> io::Result<()> {
    update_json(path, |root| {
        for (key, value) in changes {
            root.insert((*key).to_string(), value.clone());
        }
    })
}

/// Change a JSON file, keeping what `change` does not touch. A broken file is never overwritten.
pub fn update_json(path: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> io::Result<()> {
    let mut root = read_settings(path)?;
    change(&mut root);
    let text = serde_json::to_string_pretty(&root).map_err(io::Error::other)?;
    write_file(path, &(text + "\n"))
}

/// Replace a file in one step, so a crash cannot leave half of it. Links stay links.
pub fn write_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let tmp = target.with_extension(format!("xagy-{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    if let Ok(meta) = std::fs::metadata(&target) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, &target).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xagy-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_only_the_changed_key() {
        let dir = temp_dir("settings-write");
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"zeta":1,"permissions":{"allow":["x"]},"alpha":2}"#,
        )
        .unwrap();
        write_settings(&path, &[("notifications", json!(true))]).unwrap();
        let root = read_settings(&path).unwrap();
        let keys: Vec<&String> = root.keys().collect();
        assert_eq!(keys, ["zeta", "permissions", "alpha", "notifications"]);

        std::fs::write(&path, "{ broken").unwrap();
        assert!(write_settings(&path, &[("notifications", json!(true))]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn steps_through_values_and_keeps_unknown_ones_visible() {
        let mut s = AgySettings {
            specs: load_specs(None),
            values: Map::new(),
        };
        let spec =
            |s: &AgySettings, key: &str| s.specs.iter().find(|x| x.key == key).unwrap().clone();
        let perm = spec(&s, "toolPermission");
        assert_eq!(s.display(&perm), "request-review");
        let mode = spec(&s, "agentMode");
        assert_eq!(s.display(&mode), "auto");
        s.values.insert("agentMode".into(), json!(""));
        assert_eq!(s.display(&mode), "request review");
        assert_eq!(s.stepped(&perm, true), Some(json!("proceed-in-sandbox")));
        assert_eq!(s.stepped(&perm, false), Some(json!("strict")));
        s.values
            .insert("toolPermission".into(), json!("from-the-future"));
        assert_eq!(s.display(&perm), "from-the-future");
        assert_eq!(s.stepped(&perm, true), Some(json!("request-review")));
        assert_eq!(s.stepped(&spec(&s, "historySize"), true), None);
        assert_eq!(
            s.stepped(&spec(&s, "notifications"), true),
            Some(json!(true))
        );
    }

    #[test]
    fn a_downloaded_schema_adds_new_settings() {
        let dir = temp_dir("settings-schema");
        let path = dir.join("schema.json");
        std::fs::write(
            &path,
            r#"{"properties":{
                "brandNewThing":{"type":"boolean","default":true,"description":"New."},
                "verbosity":{"type":"string","enum":["high","low","tiny"],"default":"low"},
                "gone":{"deprecated":true},
                "nested":{"type":"object"}}}"#,
        )
        .unwrap();
        let specs = load_specs(Some(&path));
        let get = |k: &str| specs.iter().find(|s| s.key == k);
        assert_eq!(get("brandNewThing").unwrap().label, "Brand new thing");
        assert!(matches!(&get("verbosity").unwrap().kind,
            SettingKind::Choice(v) if v.contains(&"tiny".to_string())));
        assert_eq!(get("verbosity").unwrap().label, "Verbosity");
        assert!(get("gone").is_none() && get("nested").is_none());
        assert!(get("toolPermission").is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_and_displays_usage_indicators_multi_choice() {
        let mut s = AgySettings {
            specs: load_specs(None),
            values: Map::new(),
        };
        let ui = s
            .specs
            .iter()
            .find(|x| x.key == "usageIndicators")
            .unwrap()
            .clone();
        assert_eq!(
            ui.kind,
            SettingKind::MultiChoice(vec![
                "context".to_string(),
                "quota".to_string(),
                "reset".to_string(),
            ])
        );
        assert_eq!(s.display(&ui), "off");
        assert!(!s.list_has("usageIndicators", "context"));
        s.values
            .insert("usageIndicators".to_string(), json!(["context", "quota"]));
        assert_eq!(s.display(&ui), "context, quota");
        assert!(s.list_has("usageIndicators", "context"));
        assert!(!s.list_has("usageIndicators", "reset"));
        assert_eq!(s.stepped(&ui, true), None);
    }
}
