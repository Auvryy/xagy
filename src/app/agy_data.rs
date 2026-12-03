use std::path::Path;

use serde_json::Value;

use crate::app::models::agy_settings_path;

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaBucket {
    pub id: String,
    pub name: String,
    pub description: String,
    pub window: String,
    pub remaining_fraction: f64,
    pub reset_time: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaGroup {
    pub name: String,
    pub description: String,
    pub buckets: Vec<QuotaBucket>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageData {
    pub description: String,
    pub groups: Vec<QuotaGroup>,
}

pub fn parse_agy_usage_json(raw: &str) -> Option<UsageData> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let data = val.pointer("/command/data")?;
    let description = data
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let groups_arr = data.get("groups")?.as_array()?;
    let mut groups = Vec::new();
    for g in groups_arr {
        let name = g
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Models")
            .to_string();
        let g_desc = g
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut buckets = Vec::new();
        if let Some(arr) = g.get("buckets").and_then(Value::as_array) {
            for b in arr {
                buckets.push(QuotaBucket {
                    id: b
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    name: b
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Limit Remaining")
                        .to_string(),
                    description: b
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    window: b
                        .get("window")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    remaining_fraction: b
                        .get("remaining_fraction")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0),
                    reset_time: b
                        .get("reset_time")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }
        groups.push(QuotaGroup {
            name,
            description: g_desc,
            buckets,
        });
    }

    Some(UsageData {
        description,
        groups,
    })
}

pub fn mock_usage_data() -> UsageData {
    UsageData {
        description: "Demo quota overview (live account quota is fetched from `agy usage --json`)."
            .to_string(),
        groups: vec![
            QuotaGroup {
                name: "Gemini Models".to_string(),
                description: "Gemini 4 Neon / Carbon / Hydrogen & Orchestrator".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "gemini-weekly".to_string(),
                        name: "Weekly Limit Remaining".to_string(),
                        description: "Refreshes over a rolling 7-day window.".to_string(),
                        window: "weekly".to_string(),
                        remaining_fraction: 0.72,
                        reset_time: "2026-12-08T06:51:30Z".to_string(),
                    },
                    QuotaBucket {
                        id: "gemini-5h".to_string(),
                        name: "Five Hour Limit Remaining".to_string(),
                        description: "Refreshes on a 5-hour rolling window.".to_string(),
                        window: "5h".to_string(),
                        remaining_fraction: 0.85,
                        reset_time: "2026-12-03T18:00:00Z".to_string(),
                    },
                ],
            },
            QuotaGroup {
                name: "Claude and GPT models".to_string(),
                description: "Claude Opus 5.5, Claude Sonnet 5.5".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "3p-weekly".to_string(),
                        name: "Weekly Limit Remaining".to_string(),
                        description: "Full quota available.".to_string(),
                        window: "weekly".to_string(),
                        remaining_fraction: 1.0,
                        reset_time: String::new(),
                    },
                    QuotaBucket {
                        id: "3p-5h".to_string(),
                        name: "Five Hour Limit Remaining".to_string(),
                        description: "Full quota available.".to_string(),
                        window: "5h".to_string(),
                        remaining_fraction: 1.0,
                        reset_time: String::new(),
                    },
                ],
            },
        ],
    }
}

pub async fn fetch_agy_usage(is_demo: bool) -> Result<UsageData, String> {
    if is_demo {
        return Ok(mock_usage_data());
    }
    let out = tokio::process::Command::new("agy")
        .args(["usage", "--json"])
        .output()
        .await
        .map_err(|e| format!("Failed to launch `agy usage --json`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("`agy usage --json` exited with {}", out.status)
        } else {
            stderr
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_agy_usage_json(&stdout).ok_or_else(|| "Unable to parse `agy usage --json`".to_string())
}

pub async fn fetch_agy_cli_list(args: &[&str], is_demo: bool) -> Result<String, String> {
    if is_demo {
        return Ok(if args.first().copied() == Some("mcp") {
            "NAME      TYPE   STATUS   COMMAND\nrea       stdio  enabled  /usr/bin/rea mcp\n"
                .to_string()
        } else {
            "Installed plugins (demo):\n- flutter (enabled, 1.0.5)\n".to_string()
        });
    }
    let out = tokio::process::Command::new("agy")
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Failed to run `agy {}`: {e}", args.join(" ")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() && stdout.trim().is_empty() {
        return Err(stderr.trim().to_string());
    }
    Ok(if stdout.trim().is_empty() {
        stderr
    } else {
        stdout
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgySettingsState {
    pub model: String,
    pub tool_permission: String,
    pub artifact_review_policy: String,
    pub allow_non_workspace_access: bool,
    pub notifications: bool,
    pub editor_mode: String,
    pub editor: String,
    pub queued_messages: String,
}

impl Default for AgySettingsState {
    fn default() -> Self {
        Self {
            model: "Gemini 4 Neon (High)".to_string(),
            tool_permission: "ask".to_string(),
            artifact_review_policy: "always-proceed".to_string(),
            allow_non_workspace_access: false,
            notifications: true,
            editor_mode: "default".to_string(),
            editor: "vim".to_string(),
            queued_messages: "send-immediately".to_string(),
        }
    }
}

pub fn load_agy_settings() -> AgySettingsState {
    let Some(path) = agy_settings_path() else {
        return AgySettingsState::default();
    };
    load_agy_settings_from(&path)
}

pub fn load_agy_settings_from(path: &Path) -> AgySettingsState {
    let mut cfg = AgySettingsState::default();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return cfg;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return cfg;
    };
    if let Some(v) = val.get("model").and_then(Value::as_str) {
        cfg.model = v.to_string();
    }
    if let Some(v) = val.get("toolPermission").and_then(Value::as_str) {
        cfg.tool_permission = v.to_string();
    }
    if let Some(v) = val.get("artifactReviewPolicy").and_then(Value::as_str) {
        cfg.artifact_review_policy = v.to_string();
    }
    if let Some(v) = val.get("allowNonWorkspaceAccess").and_then(Value::as_bool) {
        cfg.allow_non_workspace_access = v;
    }
    if let Some(v) = val.get("notifications").and_then(Value::as_bool) {
        cfg.notifications = v;
    }
    if let Some(v) = val.get("editorMode").and_then(Value::as_str) {
        cfg.editor_mode = v.to_string();
    }
    if let Some(v) = val.get("editor").and_then(Value::as_str) {
        cfg.editor = v.to_string();
    }
    if let Some(v) = val.get("queuedMessages").and_then(Value::as_str) {
        cfg.queued_messages = v.to_string();
    }
    cfg
}

pub fn save_agy_settings_to(path: &Path, s: &AgySettingsState) -> std::io::Result<()> {
    let mut root: Value = if let Ok(raw) = std::fs::read_to_string(path) {
        serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}))
    } else {
        serde_json::json!({})
    };
    if !root.is_object() {
        root = serde_json::json!({});
    }
    if let Some(obj) = root.as_object_mut() {
        obj.insert("model".to_string(), serde_json::json!(s.model));
        obj.insert(
            "toolPermission".to_string(),
            serde_json::json!(s.tool_permission),
        );
        obj.insert(
            "artifactReviewPolicy".to_string(),
            serde_json::json!(s.artifact_review_policy),
        );
        obj.insert(
            "allowNonWorkspaceAccess".to_string(),
            serde_json::json!(s.allow_non_workspace_access),
        );
        obj.insert(
            "notifications".to_string(),
            serde_json::json!(s.notifications),
        );
        obj.insert("editorMode".to_string(), serde_json::json!(s.editor_mode));
        obj.insert("editor".to_string(), serde_json::json!(s.editor));
        obj.insert(
            "queuedMessages".to_string(),
            serde_json::json!(s.queued_messages),
        );
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let formatted = serde_json::to_string_pretty(&root).map_err(std::io::Error::other)?;
    std::fs::write(path, formatted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_agy_usage_json_payload() {
        let sample = r#"{
            "status":"SUCCESS",
            "command":{
                "name":"usage",
                "data":{
                    "description":"Quota summary",
                    "groups":[
                        {
                            "name":"Gemini Models",
                            "description":"Gemini 4 Neon",
                            "buckets":[
                                {"id":"gemini-weekly","name":"Weekly Limit Remaining","description":"7d","window":"weekly","remaining_fraction":0.1515,"reset_time":"2026-12-08T06:51:30Z"},
                                {"id":"gemini-5h","name":"Five Hour Limit Remaining","description":"5h","window":"5h","remaining_fraction":0.118,"reset_time":"2026-12-03T07:05:37Z"}
                            ]
                        }
                    ]
                }
            }
        }"#;
        let parsed = parse_agy_usage_json(sample).unwrap();
        assert_eq!(parsed.description, "Quota summary");
        assert_eq!(parsed.groups.len(), 1);
        assert_eq!(parsed.groups[0].buckets.len(), 2);
        assert!((parsed.groups[0].buckets[0].remaining_fraction - 0.1515).abs() < 1e-4);
    }

    #[test]
    fn save_agy_settings_preserves_unknown_keys() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_agy_settings_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"orchestrator":{"planner":"Gemini 4 Neon (High)","executor":"Gemini 4 Hydrogen (Medium)"},"trustedWorkspaces":["/home/andy"]}"#,
        )
        .unwrap();

        let s = AgySettingsState {
            model: "Orchestrator (Neon)".to_string(),
            tool_permission: "auto".to_string(),
            artifact_review_policy: "always-proceed".to_string(),
            allow_non_workspace_access: true,
            notifications: false,
            editor_mode: "vim".to_string(),
            editor: "nvim".to_string(),
            queued_messages: "queue".to_string(),
        };
        save_agy_settings_to(&path, &s).unwrap();

        let val: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(val["orchestrator"]["planner"], "Gemini 4 Neon (High)");
        assert_eq!(val["trustedWorkspaces"][0], "/home/andy");
        assert_eq!(val["toolPermission"], "auto");
        assert_eq!(val["notifications"], false);
        assert_eq!(val["editor"], "nvim");

        let loaded = load_agy_settings_from(&path);
        assert_eq!(loaded, s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
