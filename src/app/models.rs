use std::path::PathBuf;

use crate::acp::protocol::ModelInfo;
use crate::app::files::fuzzy_score;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelPickerFocus {
    #[default]
    List,
    PlannerModel,
    PlannerEffort,
    ExecutorModel,
    ExecutorEffort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorConfig {
    pub planner_family: String,
    pub planner_effort: String,
    pub executor_family: String,
    pub executor_effort: String,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            planner_family: "Gemini 4 Neon".to_string(),
            planner_effort: "High".to_string(),
            executor_family: "Gemini 4 Hydrogen".to_string(),
            executor_effort: "Medium".to_string(),
        }
    }
}

pub fn agy_settings_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".gemini/antigravity-cli/settings.json"))
}

pub fn xagy_last_model_path() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("xagy/last_model.json"))
}

pub fn save_last_model_to(
    last_model_path: Option<&std::path::Path>,
    settings_path: Option<&std::path::Path>,
    model_id: &str,
    model_name: &str,
) {
    if let Some(p) = last_model_path {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let payload = serde_json::json!({
            "model_id": model_id,
            "model_name": model_name,
        });
        if let Ok(text) = serde_json::to_string_pretty(&payload) {
            let _ = std::fs::write(p, text);
        }
    }
    if let Some(sp) = settings_path {
        let mut root: serde_json::Value = if let Ok(raw) = std::fs::read_to_string(sp) {
            serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}))
        } else {
            serde_json::json!({})
        };
        if !root.is_object() {
            root = serde_json::json!({});
        }
        if let Some(obj) = root.as_object_mut() {
            obj.insert("model".to_string(), serde_json::json!(model_name));
        }
        if let Some(parent) = sp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&root) {
            let _ = std::fs::write(sp, text);
        }
    }
}

pub fn load_last_model_from(
    last_model_path: Option<&std::path::Path>,
    settings_path: Option<&std::path::Path>,
    models: &[ModelInfo],
) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    if let Some(p) = last_model_path
        && let Ok(raw) = std::fs::read_to_string(p)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
    {
        if let Some(id) = val.get("model_id").and_then(|v| v.as_str())
            && let Some(found) = models.iter().find(|m| m.model_id == id)
        {
            return Some(found.model_id.clone());
        }
        if let Some(name) = val.get("model_name").and_then(|v| v.as_str())
            && let Some(found) = models.iter().find(|m| m.name.eq_ignore_ascii_case(name))
        {
            return Some(found.model_id.clone());
        }
    }
    if let Some(sp) = settings_path
        && let Ok(raw) = std::fs::read_to_string(sp)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(mname) = val.get("model").and_then(|v| v.as_str())
        && let Some(found) = models
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(mname) || m.model_id == mname)
    {
        return Some(found.model_id.clone());
    }
    None
}

pub fn load_agy_orchestrator_settings() -> OrchestratorConfig {
    let Some(path) = agy_settings_path() else {
        return OrchestratorConfig::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return OrchestratorConfig::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return OrchestratorConfig::default();
    };
    let mut cfg = OrchestratorConfig::default();
    if let Some(orch) = val.get("orchestrator").and_then(|v| v.as_object()) {
        if let Some(planner) = orch.get("planner").and_then(|v| v.as_str()) {
            let (fam, eff) = parse_family_and_variant(planner);
            cfg.planner_family = fam;
            cfg.planner_effort = eff;
        }
        if let Some(executor) = orch.get("executor").and_then(|v| v.as_str()) {
            let (fam, eff) = parse_family_and_variant(executor);
            cfg.executor_family = fam;
            cfg.executor_effort = eff;
        }
    }
    cfg
}

pub fn save_agy_orchestrator_settings(cfg: &OrchestratorConfig) -> std::io::Result<()> {
    let Some(path) = agy_settings_path() else {
        return Ok(());
    };
    save_agy_orchestrator_settings_to(&path, cfg)
}

pub fn save_agy_orchestrator_settings_to(
    path: &std::path::Path,
    cfg: &OrchestratorConfig,
) -> std::io::Result<()> {
    let mut root: serde_json::Value = if let Ok(raw) = std::fs::read_to_string(path) {
        serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}))
    } else {
        serde_json::json!({})
    };
    if !root.is_object() {
        root = serde_json::json!({});
    }
    let planner_str = format!("{} ({})", cfg.planner_family, cfg.planner_effort);
    let executor_str = format!("{} ({})", cfg.executor_family, cfg.executor_effort);
    if let Some(obj) = root.as_object_mut() {
        obj.insert(
            "orchestrator".to_string(),
            serde_json::json!({
                "planner": planner_str,
                "executor": executor_str,
            }),
        );
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let formatted = serde_json::to_string_pretty(&root).map_err(std::io::Error::other)?;
    std::fs::write(path, formatted)
}

pub fn resolve_orchestrator_model_id(orch_family: &ModelFamily, planner_family: &str) -> String {
    let lower = planner_family.to_ascii_lowercase();
    let target = if lower.contains("neon") {
        "neon"
    } else if lower.contains("argon") {
        "argon"
    } else {
        "carbon"
    };
    orch_family
        .variants
        .iter()
        .find(|v| {
            v.label.to_ascii_lowercase().contains(target)
                || v.model_id.to_ascii_lowercase().contains(target)
        })
        .or_else(|| orch_family.variants.first())
        .map(|v| v.model_id.clone())
        .unwrap_or_else(|| "gemini-pro-orchestrator".to_string())
}

pub fn effort_description(label: &str) -> &'static str {
    match label.trim().to_ascii_lowercase().as_str() {
        "low" => "Fastest response and lowest latency for quick tasks",
        "medium" | "med" => "Balanced speed and reasoning quality for most tasks",
        "high" => "Deep reasoning for complex multi-file engineering",
        "xhigh" | "extra" | "extra high" => {
            "Maximum reasoning depth for hard architecture & debugging"
        }
        _ => "Standard model configuration",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelVariant {
    pub model_id: String,
    pub full_name: String,
    pub label: String,
}

impl ModelVariant {
    pub fn short_label(&self) -> &str {
        match self.label.trim() {
            "Medium" => "Med",
            "Default" => "Std",
            other => other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFamily {
    pub name: String,
    pub variants: Vec<ModelVariant>,
    pub is_orchestrator: bool,
}

impl ModelFamily {
    pub fn describe(&self, variant: &ModelVariant) -> String {
        if self.is_orchestrator {
            return match variant.label.to_ascii_lowercase().as_str() {
                "neon" => {
                    "Multi-agent orchestrator · Neon tier (fast parallel routing)".to_string()
                }
                "carbon" => {
                    "Multi-agent orchestrator · Carbon tier (balanced planning)".to_string()
                }
                "argon" => "Multi-agent orchestrator · Argon tier (deepest synthesis)".to_string(),
                _ => format!("Multi-agent orchestrator · {} tier", variant.label),
            };
        }
        match variant.label.to_ascii_lowercase().as_str() {
            "low" => "Fastest response & lowest latency for quick edits".to_string(),
            "medium" | "med" => "Balanced speed and reasoning for everyday tasks".to_string(),
            "high" => "Deep reasoning & complex multi-file coding".to_string(),
            "xhigh" | "extra" | "extra high" => {
                "Maximum reasoning depth for hard architecture & debugging".to_string()
            }
            _ => variant.model_id.clone(),
        }
    }
}

fn parse_family_and_variant(name: &str) -> (String, String) {
    let trimmed = name.trim();
    if let Some(open) = trimmed.rfind('(')
        && trimmed.ends_with(')')
        && open > 0
    {
        let fam = trimmed[..open].trim().to_string();
        let var = trimmed[open + 1..trimmed.len() - 1].trim().to_string();
        if !fam.is_empty() && !var.is_empty() {
            return (fam, var);
        }
    }
    (trimmed.to_string(), "Default".to_string())
}

fn quality_rank(label: &str) -> Option<u8> {
    match label.trim().to_ascii_lowercase().as_str() {
        "low" => Some(1),
        "medium" | "med" => Some(2),
        "high" => Some(3),
        "xhigh" | "extra" | "extra high" => Some(4),
        _ => None,
    }
}

/// Group flat ACP `ModelInfo` entries into families with quality/tier variants.
/// Quality levels are ordered `Low -> Medium -> High -> XHigh`; custom tiers
/// (like `Orchestrator (Neon / Carbon / Argon)`) preserve server order.
pub fn group_models(models: &[ModelInfo]) -> Vec<ModelFamily> {
    let mut families: Vec<ModelFamily> = Vec::new();

    for m in models {
        let (fam_name, var_label) = parse_family_and_variant(&m.name);
        let variant = ModelVariant {
            model_id: m.model_id.clone(),
            full_name: m.name.clone(),
            label: var_label,
        };
        if let Some(existing) = families.iter_mut().find(|f| f.name == fam_name) {
            existing.variants.push(variant);
        } else {
            let is_orch = fam_name.to_ascii_lowercase().contains("orchestrator");
            families.push(ModelFamily {
                name: fam_name,
                variants: vec![variant],
                is_orchestrator: is_orch,
            });
        }
    }

    for fam in &mut families {
        if fam
            .variants
            .iter()
            .all(|v| quality_rank(&v.label).is_some())
        {
            fam.variants
                .sort_by_key(|v| quality_rank(&v.label).unwrap_or(99));
        }
    }

    families
}

/// Filter model families by `query`, matching against family name, variant label, or model ID.
/// Returns `(family_idx, matched_variant_idx)` sorted by relevance.
pub fn filter_families(families: &[ModelFamily], query: &str) -> Vec<(usize, Option<usize>)> {
    let q = query.trim();
    if q.is_empty() {
        return (0..families.len()).map(|i| (i, None)).collect();
    }

    let mut scored: Vec<(i32, usize, Option<usize>)> = Vec::new();
    for (fi, fam) in families.iter().enumerate() {
        let fam_score = fuzzy_score(q, &fam.name);
        let mut best_var: Option<(i32, usize)> = None;
        for (vi, var) in fam.variants.iter().enumerate() {
            let vs = fuzzy_score(q, &var.full_name)
                .into_iter()
                .chain(fuzzy_score(q, &var.label))
                .chain(fuzzy_score(q, &var.model_id))
                .max();
            if let Some(s) = vs
                && best_var.is_none_or(|(bs, _)| s > bs)
            {
                best_var = Some((s, vi));
            }
        }

        match (fam_score, best_var) {
            (Some(fs), Some((vs, vi))) => {
                if vs > fs {
                    scored.push((vs, fi, Some(vi)));
                } else {
                    scored.push((fs, fi, None));
                }
            }
            (Some(fs), None) => scored.push((fs, fi, None)),
            (None, Some((vs, vi))) => scored.push((vs, fi, Some(vi))),
            (None, None) => {}
        }
    }

    scored.sort_by_key(|item| std::cmp::Reverse(item.0));
    scored.into_iter().map(|(_, fi, vi)| (fi, vi)).collect()
}

/// Find `(family_idx, variant_idx)` for `current_model_id` (with prefix fallback).
pub fn find_active_position(
    families: &[ModelFamily],
    current_model_id: Option<&str>,
) -> Option<(usize, usize)> {
    let id = current_model_id?;
    for (fi, fam) in families.iter().enumerate() {
        if let Some(vi) = fam.variants.iter().position(|v| v.model_id == id) {
            return Some((fi, vi));
        }
    }
    for (fi, fam) in families.iter().enumerate() {
        if let Some(vi) = fam
            .variants
            .iter()
            .position(|v| v.model_id.starts_with(id) || id.starts_with(&v.model_id))
        {
            return Some((fi, vi));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: &str, name: &str) -> ModelInfo {
        ModelInfo {
            model_id: id.to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn groups_orders_and_filters_models_and_orchestrator_tiers() {
        let raw = vec![
            mk("gemini-4-neon-high", "Gemini 4 Neon (High)"),
            mk("gemini-4-neon-xhigh", "Gemini 4 Neon (XHigh)"),
            mk("gemini-4-neon-low", "Gemini 4 Neon (Low)"),
            mk("gemini-4-neon-medium", "Gemini 4 Neon (Medium)"),
            mk("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
            mk("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
            mk("gemini-pro-orchestrator-argon", "Orchestrator (Argon)"),
            mk("custom-agent-1", "Custom Agent"),
        ];

        let fams = group_models(&raw);
        assert_eq!(fams.len(), 3);

        let labels: Vec<&str> = fams[0].variants.iter().map(|v| v.short_label()).collect();
        assert_eq!(labels, vec!["Low", "Med", "High", "XHigh"]);

        assert!(fams[1].is_orchestrator);
        let orch_labels: Vec<&str> = fams[1].variants.iter().map(|v| v.label.as_str()).collect();
        assert_eq!(orch_labels, vec!["Neon", "Carbon", "Argon"]);

        // Filtering by variant name highlights that variant
        let argon_hits = filter_families(&fams, "argon");
        assert_eq!(argon_hits, vec![(1, Some(2))]);

        assert_eq!(
            find_active_position(&fams, Some("gemini-4-neon-xhigh")),
            Some((0, 3))
        );
    }

    #[test]
    fn orchestrator_settings_roundtrip_preserves_other_keys_and_resolves_id() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_settings_test_{}_{}",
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
            r#"{"theme":"aura","orchestrator":{"planner":"Old","executor":"Old"},"keep":42}"#,
        )
        .unwrap();

        let cfg = OrchestratorConfig {
            planner_family: "Gemini 4 Neon".to_string(),
            planner_effort: "High".to_string(),
            executor_family: "Gemini 4 Hydrogen".to_string(),
            executor_effort: "Medium".to_string(),
        };
        save_agy_orchestrator_settings_to(&path, &cfg).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(val["theme"], "aura");
        assert_eq!(val["keep"], 42);
        assert_eq!(val["orchestrator"]["planner"], "Gemini 4 Neon (High)");
        assert_eq!(
            val["orchestrator"]["executor"],
            "Gemini 4 Hydrogen (Medium)"
        );

        let orch = ModelFamily {
            name: "Orchestrator".to_string(),
            variants: vec![
                ModelVariant {
                    model_id: "gemini-pro-orchestrator-neon".to_string(),
                    full_name: "Orchestrator (Neon)".to_string(),
                    label: "Neon".to_string(),
                },
                ModelVariant {
                    model_id: "gemini-pro-orchestrator".to_string(),
                    full_name: "Orchestrator (Carbon)".to_string(),
                    label: "Carbon".to_string(),
                },
                ModelVariant {
                    model_id: "gemini-pro-orchestrator-argon".to_string(),
                    full_name: "Orchestrator (Argon)".to_string(),
                    label: "Argon".to_string(),
                },
            ],
            is_orchestrator: true,
        };
        assert_eq!(
            resolve_orchestrator_model_id(&orch, "Gemini 4 Neon"),
            "gemini-pro-orchestrator-neon"
        );
        assert_eq!(
            resolve_orchestrator_model_id(&orch, "Gemini 4 Carbon"),
            "gemini-pro-orchestrator"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_and_restores_last_model_while_preserving_settings_keys() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_last_model_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let lm_path = dir.join("last_model.json");
        let set_path = dir.join("settings.json");
        std::fs::write(&set_path, r#"{"keepKey":true}"#).unwrap();

        let models = vec![
            mk("gemini-4-neon-high", "Gemini 4 Neon (High)"),
            mk("claude-opus-5-5-medium", "Claude Opus 5.5 (Medium)"),
        ];
        save_last_model_to(
            Some(&lm_path),
            Some(&set_path),
            "claude-opus-5-5-medium",
            "Claude Opus 5.5 (Medium)",
        );

        assert_eq!(
            load_last_model_from(Some(&lm_path), Some(&set_path), &models).as_deref(),
            Some("claude-opus-5-5-medium")
        );
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&set_path).unwrap()).unwrap();
        assert_eq!(saved["keepKey"], true);
        assert_eq!(saved["model"], "Claude Opus 5.5 (Medium)");

        // Fallback via settings.json when last_model.json is absent
        let _ = std::fs::remove_file(&lm_path);
        assert_eq!(
            load_last_model_from(Some(&lm_path), Some(&set_path), &models).as_deref(),
            Some("claude-opus-5-5-medium")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
