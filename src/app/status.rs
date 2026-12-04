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
    ("tasks", "Running background tasks"),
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

/// The value of an item now. Empty if there is nothing to show.
pub fn item(app: &AppState, id: &str) -> String {
    match id {
        "model" => app.current_model_label(),
        "mode" => app.current_mode_label(),
        // agy tells the size with its first answer
        "context" if app.context_size > 0 => {
            let part = app.context_used as f64 / app.context_size as f64;
            format!("{:.0}% ctx", (part * 100.0).min(100.0))
        }
        "speed" => match app.speed.per_second() {
            Some(speed) if app.streaming => format!("~{speed:.0} t/s"),
            _ => String::new(),
        },
        "folder" => display_path(&app.cwd, 30),
        "branch" => app.git_branch.clone().unwrap_or_default(),
        "conversation" => app.session_title.clone(),
        "quota" => app
            .usage_data
            .as_ref()
            .and_then(|u| u.lowest_remaining())
            .map(|p| format!("{p:.0}% quota"))
            .unwrap_or_default(),
        "tasks" => match app.running_tasks() {
            0 => String::new(),
            1 => "1 task".to_string(),
            n => format!("{n} tasks"),
        },
        "state" if app.needs_answer() => "!".to_string(),
        "state" if app.streaming => "●".to_string(),
        "app" => "xagy".to_string(),
        _ => String::new(),
    }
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
