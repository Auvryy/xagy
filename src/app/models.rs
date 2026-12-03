use crate::acp::protocol::ModelInfo;
use crate::app::files::fuzzy_score;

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
}
