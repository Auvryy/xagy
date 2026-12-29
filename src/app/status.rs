//! What the line at the top and the window title show.

use std::path::Path;

use crate::app::state::{AppState, display_path};
use crate::app::status_script::Script;

/// Name in the config, and what it is.
pub const STATUS_ITEMS: &[(&str, &str)] = &[
    ("model", "Model"),
    ("mode", "Agent mode"),
    ("context", "Context used"),
    ("speed", "Tokens per second while agy writes"),
    ("folder", "Folder"),
    ("branch", "Git branch"),
    ("conversation", "Name of the conversation"),
    ("quota", "Quota left"),
    ("reset", "Quota reset countdown"),
    ("tasks", "Running background tasks"),
    ("remote", "Remote Control status"),
    ("script", "What your own command prints"),
];

pub const TITLE_ITEMS: &[(&str, &str)] = &[
    ("state", "● while agy works, ! when it waits for you"),
    ("conversation", "Name of the conversation"),
    ("folder", "Folder"),
    ("branch", "Git branch"),
    ("model", "Model"),
    ("app", "xagy"),
    ("script", "What your own command prints"),
];

/// Percentage of context used against `size` or an optional auto-compaction override ceiling.
pub fn context_used_percent_with_override(
    used: u64,
    size: u64,
    override_limit: Option<u64>,
) -> f64 {
    if size == 0 {
        return 0.0;
    }
    let ceiling = match override_limit.filter(|&v| v > 0) {
        Some(limit) => limit.min(size),
        None => size,
    };
    (used as f64 * 100.0 / ceiling.max(1) as f64).clamp(0.0, 100.0)
}

/// Effective auto-compaction ceiling for `size`, honoring `AGY_CLI_AUTO_COMPACT_OVERRIDE`.
pub fn context_effective_ceiling(size: u64) -> u64 {
    if size == 0 {
        return 0;
    }
    let override_limit = std::env::var("AGY_CLI_AUTO_COMPACT_OVERRIDE")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&v| v > 0);
    match override_limit {
        Some(limit) => limit.min(size),
        None => size,
    }
}

/// Percentage of context used, honoring `AGY_CLI_AUTO_COMPACT_OVERRIDE` when set.
pub fn context_used_percent(used: u64, size: u64) -> f64 {
    let override_limit = std::env::var("AGY_CLI_AUTO_COMPACT_OVERRIDE")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok());
    context_used_percent_with_override(used, size, override_limit)
}

/// Configured Orchestrator planner display label, checking cached config then raw `settings.json`.
pub(crate) fn planner_label(app: &AppState) -> Option<String> {
    app.orch_config.planner.display_label().or_else(|| {
        app.agy_settings
            .get("orchestrator")
            .get("planner")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

fn sanitize_label(text: &str, max_chars: usize) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    *c,
                    '\u{200b}'..='\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{feff}'
                )
        })
        .collect();
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let mut out: String = cleaned.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

/// The value of an item now. Empty if there is nothing to show.
pub fn item(app: &AppState, id: &str) -> String {
    match id {
        "model" => app.current_model_label(),
        "mode" => app.current_mode_label(),
        // agy tells the size with its first answer
        "context" if app.context_size > 0 => {
            format!(
                "{:.0}% ctx",
                context_used_percent(app.context_used, app.context_size)
            )
        }
        "speed" => match app.speed.per_second() {
            Some(speed) if app.streaming => format!("~{speed:.0} t/s"),
            _ => String::new(),
        },
        "folder" => display_path(&app.cwd, 30),
        "branch" => app.git_branch.clone().unwrap_or_default(),
        "conversation" => app.session_title.clone(),
        "quota" => {
            let planner = planner_label(app);
            app.usage_data
                .as_ref()
                .and_then(|u| {
                    let model = app.current_model_label();
                    u.active_remaining_for(Some(&model), planner.as_deref())
                        .map(|p| format!("{p:.2}% quota"))
                        .or_else(|| {
                            u.active_group_for(Some(&model), planner.as_deref())
                                .and_then(|g| {
                                    g.buckets
                                        .iter()
                                        .filter(|b| !b.disabled)
                                        .find_map(|b| b.remaining_amount)
                                })
                                .map(|n| format!("{n} left"))
                        })
                })
                .unwrap_or_default()
        }
        "reset" => {
            let planner = planner_label(app);
            app.usage_data
                .as_ref()
                .and_then(|u| {
                    u.active_reset_countdown_for(
                        Some(&app.current_model_label()),
                        planner.as_deref(),
                    )
                })
                .map(|d| format!("resets {d}"))
                .unwrap_or_default()
        }
        "tasks" => match app.running_tasks() {
            0 => String::new(),
            1 => "1 task".to_string(),
            n => format!("{n} tasks"),
        },
        "remote" if app.remote_control_active => match app.remote_control_name.as_deref() {
            Some(name) if !name.trim().is_empty() => {
                let clean = sanitize_label(name.trim(), 20);
                if clean.is_empty() {
                    "remote".to_string()
                } else {
                    format!("remote:{clean}")
                }
            }
            _ => "remote".to_string(),
        },
        "state" if app.needs_answer() => "!".to_string(),
        "state" if app.streaming => "●".to_string(),
        "app" => "xagy".to_string(),
        _ => String::new(),
    }
}

/// Top status-line items, including opt-in `usageIndicators` (`quota` / `reset`) when enabled.
pub fn status_line_parts(app: &AppState) -> Vec<String> {
    let mut out = parts(app, &app.config.ui.status_line, &app.status_script);
    let want_quota = app.agy_settings.list_has("usageIndicators", "quota")
        && !app.config.ui.status_line.iter().any(|s| s == "quota");
    let want_reset = app.agy_settings.list_has("usageIndicators", "reset")
        && !app.config.ui.status_line.iter().any(|s| s == "reset");
    if (want_quota || want_reset)
        && let Some(u) = &app.usage_data
    {
        let model = app.current_model_label();
        let planner = planner_label(app);
        let pct = want_quota
            .then(|| u.active_remaining_for(Some(&model), planner.as_deref()))
            .flatten();
        let reset = want_reset
            .then(|| u.active_reset_countdown_for(Some(&model), planner.as_deref()))
            .flatten();
        let badge = match (pct, reset) {
            (Some(p), Some(r)) => format!("{p:.0}% ({r})"),
            (Some(p), None) => format!("{p:.0}% quota"),
            (None, Some(r)) => format!("resets {r}"),
            (None, None) => {
                if want_quota {
                    item(app, "quota")
                } else {
                    String::new()
                }
            }
        };
        if !badge.is_empty() {
            out.push(badge);
        }
    }
    out
}

/// The items that have something to show, in the user's order.
pub fn parts(app: &AppState, ids: &[String], script: &Script) -> Vec<String> {
    ids.iter()
        .map(|id| match id.as_str() {
            "script" => script.text.clone(),
            id => item(app, id),
        })
        .filter(|text| !text.is_empty())
        .collect()
}

/// Window title. Empty if the user turned it off.
pub fn window_title(app: &AppState) -> String {
    let mut ids = app.config.ui.window_title.clone();
    let state = ids.iter().position(|i| i == "state").map(|i| {
        ids.remove(i);
        item(app, "state")
    });
    let text = parts(app, &ids, &app.title_script).join(" · ");
    let text = match state.filter(|s| !s.is_empty()) {
        Some(s) => format!("{s} {text}"),
        None => text,
    };
    // Conversation names come from outside and must not control the terminal
    text.chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(120)
        .collect()
}

/// The branch checked out in the repository around this folder.
pub fn git_branch(folder: &Path) -> Option<String> {
    let dot_git = folder
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|g| g.exists())?;
    let git_dir = if dot_git.is_file() {
        // A worktree or submodule: `gitdir: <path>`
        let text = std::fs::read_to_string(&dot_git).ok()?;
        dot_git.parent()?.join(text.strip_prefix("gitdir:")?.trim())
    } else {
        dot_git
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => branch.to_string(),
        None => head.chars().take(7).collect(),
    })
}

/// Version control system enclosing `folder`, if any (`"jj"`, `"git"`, or `"hg"`).
pub fn vcs_kind(folder: &Path) -> Option<&'static str> {
    for dir in folder.ancestors() {
        if dir.join(".jj").is_dir() {
            return Some("jj");
        }
        if dir.join(".git").exists() {
            return Some("git");
        }
        if dir.join(".hg").is_dir() {
            return Some("hg");
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_percent_respects_auto_compact_override() {
        assert_eq!(context_used_percent_with_override(420, 1000, None), 42.0);
        assert_eq!(
            context_used_percent_with_override(420, 1000, Some(500)),
            84.0
        );
        // Never clamps above 100% or exceeds raw capacity
        assert_eq!(
            context_used_percent_with_override(900, 1000, Some(500)),
            100.0
        );
        assert_eq!(
            context_used_percent_with_override(500, 1000, Some(2000)),
            50.0
        );
        assert_eq!(context_used_percent_with_override(10, 0, Some(500)), 0.0);
    }
}
