use std::path::PathBuf;

use crate::acp::protocol::ModelInfo;
use crate::app::agy_settings::{read_settings, update_json, write_file, write_settings};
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

/// The models the orchestrator works with. Empty: agy decides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrchestratorConfig {
    pub planner: ModelChoice,
    pub executor: ModelChoice,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelChoice {
    pub family: String,
    pub effort: String,
}

impl ModelChoice {
    fn parse(name: &str) -> Self {
        let (family, effort) = parse_family_and_variant(name);
        Self { family, effort }
    }

    /// Choose the next or previous model.
    pub fn step_family(&mut self, families: &[ModelFamily], forward: bool) {
        let all: Vec<&ModelFamily> = families.iter().filter(|f| !f.is_orchestrator).collect();
        if all.is_empty() {
            return;
        }
        let next = match (all.iter().position(|f| f.name == self.family), forward) {
            (Some(i), true) => (i + 1) % all.len(),
            (Some(i), false) => (i + all.len() - 1) % all.len(),
            (None, true) => 0,
            (None, false) => all.len() - 1,
        };
        self.family.clone_from(&all[next].name);
        let efforts = self.efforts(families);
        if !efforts.iter().any(|e| e.eq_ignore_ascii_case(&self.effort)) {
            self.effort = efforts.first().cloned().unwrap_or_default();
        }
    }

    pub fn step_effort(&mut self, families: &[ModelFamily], forward: bool) {
        let efforts = self.efforts(families);
        let at = efforts
            .iter()
            .position(|e| e.eq_ignore_ascii_case(&self.effort));
        let next = match at {
            Some(i) if forward => (i + 1).min(efforts.len().saturating_sub(1)),
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        if let Some(effort) = efforts.get(next) {
            self.effort.clone_from(effort);
        }
    }

    /// What the chosen model can be set to.
    pub fn efforts(&self, families: &[ModelFamily]) -> Vec<String> {
        let family = families.iter().find(|f| f.name == self.family);
        let variants = family.into_iter().flat_map(|f| &f.variants);
        variants.map(|v| v.label.clone()).collect()
    }

    pub fn display_label(&self) -> Option<String> {
        if self.family.is_empty() {
            return None;
        }
        Some(
            if self.effort.is_empty() || self.effort.eq_ignore_ascii_case("default") {
                self.family.clone()
            } else {
                format!("{} ({})", self.family, self.effort)
            },
        )
    }
}

pub fn agy_settings_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".gemini/antigravity-cli/settings.json"))
}

pub fn xagy_last_model_path() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("xagy/last_model.json"))
}

/// Start with this model next time.
pub fn save_last_model_to(
    last_model_path: Option<&std::path::Path>,
    settings_path: Option<&std::path::Path>,
    model_id: &str,
    model_name: &str,
) -> std::io::Result<()> {
    // Write agy settings first so xagy's own file stays at least as recent, while later external
    // switches made directly in agy make settings_path strictly newer.
    if let Some(sp) = settings_path {
        write_settings(sp, &[("model", serde_json::json!(model_name))])?;
    }
    if let Some(p) = last_model_path {
        let text = serde_json::to_string_pretty(&serde_json::json!({
            "model_id": model_id,
            "model_name": model_name,
        }))?;
        write_file(p, &text)?;
    }
    Ok(())
}

fn file_modified_time(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn load_model_from_last_file(path: &std::path::Path, models: &[ModelInfo]) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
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
    None
}

fn load_model_from_settings_file(path: &std::path::Path, models: &[ModelInfo]) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let mname = val.get("model").and_then(|v| v.as_str())?;
    models
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(mname) || m.model_id == mname)
        .map(|m| m.model_id.clone())
}

pub fn load_last_model_from(
    last_model_path: Option<&std::path::Path>,
    settings_path: Option<&std::path::Path>,
    models: &[ModelInfo],
) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    let prefer_settings = match (
        last_model_path.and_then(file_modified_time),
        settings_path.and_then(file_modified_time),
    ) {
        (Some(lm_t), Some(sp_t)) => sp_t > lm_t,
        (None, Some(_)) => true,
        _ => false,
    };
    let from_last = || last_model_path.and_then(|p| load_model_from_last_file(p, models));
    let from_settings = || settings_path.and_then(|p| load_model_from_settings_file(p, models));
    if prefer_settings {
        from_settings().or_else(from_last)
    } else {
        from_last().or_else(from_settings)
    }
}

pub fn load_agy_orchestrator_settings(path: Option<&std::path::Path>) -> OrchestratorConfig {
    let root = path.and_then(|p| read_settings(p).ok()).unwrap_or_default();
    let role = |name: &str| {
        let chosen = root.get("orchestrator").and_then(|o| o.get(name));
        let chosen = chosen.and_then(|v| v.as_str());
        chosen.map(ModelChoice::parse).unwrap_or_default()
    };
    OrchestratorConfig {
        planner: role("planner"),
        executor: role("executor"),
    }
}

/// Write the models that were chosen. Everything else in the file stays.
pub fn save_agy_orchestrator_settings_to(
    path: &std::path::Path,
    cfg: &OrchestratorConfig,
) -> std::io::Result<()> {
    update_json(path, |root| {
        for (role, choice) in [("planner", &cfg.planner), ("executor", &cfg.executor)] {
            if choice.family.is_empty() {
                continue;
            }
            let entry = root
                .entry("orchestrator")
                .or_insert_with(|| serde_json::json!({}));
            if !entry.is_object() {
                *entry = serde_json::json!({});
            }
            entry[role] = match choice.effort.as_str() {
                "" => choice.family.clone().into(),
                effort => format!("{} ({effort})", choice.family).into(),
            };
        }
    })
}

/// The orchestrator that is named after the planner, such as `Orchestrator (Neon)` for
/// `Gemini 4 Neon`. Otherwise the usual one, whose ID has no name at the end.
pub fn resolve_orchestrator_model_id(orch_family: &ModelFamily, planner_family: &str) -> String {
    let planner = planner_family.to_ascii_lowercase();
    let named = |v: &&ModelVariant| {
        let label = v.label.to_ascii_lowercase();
        planner.split_whitespace().any(|word| word == label)
    };
    let variants = &orch_family.variants;
    variants
        .iter()
        .find(named)
        .or_else(|| variants.iter().min_by_key(|v| v.model_id.len()))
        .map(|v| v.model_id.clone())
        .unwrap_or_default()
}

/// What the level means. How fast or good a model is, only Google can say.
pub fn effort_description(label: &str) -> &'static str {
    match label.trim().to_ascii_lowercase().as_str() {
        "low" => "The model thinks less before it answers",
        "medium" | "med" => "Between low and high",
        "high" => "The model thinks more, which takes longer and uses more quota",
        "xhigh" | "extra" | "extra high" => "Even more thinking than high",
        "max" => "The most thinking this model offers",
        _ => "",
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
        "minimal" => Some(0),
        "low" => Some(1),
        "medium" | "med" => Some(2),
        "high" => Some(3),
        "xhigh" | "extra" | "extra high" => Some(4),
        "max" => Some(5),
        _ => None,
    }
}

/// Group flat ACP `ModelInfo` entries into families with quality/tier variants.
/// Quality levels are ordered from `Minimal` to `Max`; custom tiers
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
            r#"{"theme":"aura","orchestrator":{"planner":"Old","executor":"Gemini 4 Hydrogen (Medium)","x":1},"keep":42}"#,
        )
        .unwrap();

        let cfg = OrchestratorConfig {
            planner: ModelChoice::parse("Gemini 4 Neon (High)"),
            executor: ModelChoice::default(),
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
        assert_eq!(val["orchestrator"]["x"], 1);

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
    fn models_that_do_not_exist_yet_work_too() {
        let mk = |id: &str, name: &str| ModelInfo {
            model_id: id.to_string(),
            name: name.to_string(),
        };
        let families = group_models(&[
            mk("new-max", "Gemini 9 Xenon (Max)"),
            mk("new-low", "Gemini 9 Xenon (Low)"),
            mk("new-xhigh", "Gemini 9 Xenon (XHigh)"),
            mk("plain", "Something Else"),
            mk("odd-b", "Odd (Turbo)"),
            mk("odd-a", "Odd (Calm)"),
            mk("orchestrator-xenon", "Orchestrator (Xenon)"),
            mk("orchestrator", "Orchestrator (Krypton)"),
        ]);
        let labels = |i: usize| -> Vec<&str> {
            let variants = families[i].variants.iter();
            variants.map(|v| v.label.as_str()).collect()
        };
        assert_eq!(labels(0), ["Low", "XHigh", "Max"]);
        assert_eq!(families[1].name, "Something Else");
        assert_eq!(labels(2), ["Turbo", "Calm"]); // unknown levels keep agy's order
        let orchestrator = |planner| resolve_orchestrator_model_id(&families[3], planner);
        assert_eq!(orchestrator("Gemini 9 Xenon"), "orchestrator-xenon");
        assert_eq!(orchestrator("Something Else"), "orchestrator");
        assert_eq!(orchestrator(""), "orchestrator");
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
        )
        .unwrap();

        assert_eq!(
            load_last_model_from(Some(&lm_path), Some(&set_path), &models).as_deref(),
            Some("claude-opus-5-5-medium")
        );
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&set_path).unwrap()).unwrap();
        assert_eq!(saved["keepKey"], true);
        assert_eq!(saved["model"], "Claude Opus 5.5 (Medium)");

        // External agy change (newer settings.json) wins over older last_model.json
        std::thread::sleep(std::time::Duration::from_millis(25));
        write_settings(
            &set_path,
            &[("model", serde_json::json!("Gemini 4 Neon (High)"))],
        )
        .unwrap();
        assert_eq!(
            load_last_model_from(Some(&lm_path), Some(&set_path), &models).as_deref(),
            Some("gemini-4-neon-high")
        );

        // Subsequent save from xagy updates last_model.json and wins again
        std::thread::sleep(std::time::Duration::from_millis(25));
        save_last_model_to(
            Some(&lm_path),
            Some(&set_path),
            "claude-opus-5-5-medium",
            "Claude Opus 5.5 (Medium)",
        )
        .unwrap();
        assert_eq!(
            load_last_model_from(Some(&lm_path), Some(&set_path), &models).as_deref(),
            Some("claude-opus-5-5-medium")
        );

        // Fallback via settings.json when last_model.json is absent
        let _ = std::fs::remove_file(&lm_path);
        assert_eq!(
            load_last_model_from(Some(&lm_path), Some(&set_path), &models).as_deref(),
            Some("claude-opus-5-5-medium")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
