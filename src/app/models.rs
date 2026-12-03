use crate::acp::protocol::ModelInfo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelVariant {
    pub model_id: String,
    pub full_name: String,
    pub label: String,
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
    fn groups_and_orders_quality_and_orchestrator_tiers() {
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

        assert_eq!(fams[0].name, "Gemini 4 Neon");
        let labels: Vec<&str> = fams[0].variants.iter().map(|v| v.label.as_str()).collect();
        assert_eq!(labels, vec!["Low", "Medium", "High", "XHigh"]);

        assert!(fams[1].is_orchestrator);
        let orch_labels: Vec<&str> = fams[1].variants.iter().map(|v| v.label.as_str()).collect();
        assert_eq!(orch_labels, vec!["Neon", "Carbon", "Argon"]);

        assert_eq!(fams[2].name, "Custom Agent");
        assert_eq!(fams[2].variants[0].label, "Default");

        assert_eq!(
            find_active_position(&fams, Some("gemini-4-neon-xhigh")),
            Some((0, 3))
        );
        assert_eq!(
            find_active_position(&fams, Some("gemini-pro-orchestrator-argon")),
            Some((1, 2))
        );
    }
}
