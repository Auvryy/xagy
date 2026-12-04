//! `/hooks`: commands that agy runs at certain moments.

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::app::agy_data::agy_answer;
use crate::app::agy_settings::update_json;
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::state::{AppState, Job, display_path};
use crate::app::tools::Tool;

const EXAMPLE: &str = r#"{
  "example": {
    "enabled": false,
    "PostToolUse": [
      {
        "matcher": "run_command",
        "hooks": [{ "type": "command", "command": "echo a command was run", "timeout": 10 }]
      }
    ],
    "Stop": [{ "type": "command", "command": "echo agy is done" }]
  }
}
"#;

fn panel() -> Panel {
    Panel::new(Tool::Hooks, "Hooks")
        .button("Enter on or off", super::ENTER)
        .button("e edit file", letter('e'))
        .button("g all projects", letter('g'))
        .button("w this folder", letter('w'))
        .button("Esc close", super::ESC)
}

pub fn open(app: &mut AppState) {
    if super::gemini_folder(app).is_none() {
        app.set_toast("Not available in the demo");
        return;
    }
    let mut loading = panel();
    loading.empty = "Loading…".to_string();
    app.show_panel(loading);
    load(app);
}

fn load(app: &AppState) {
    let cwd = app.cwd.clone();
    app.spawn(async move {
        let answer = agy_answer("/hooks", &cwd).await;
        Some(move |app: &mut AppState| {
            let mut panel = panel();
            match answer {
                Ok(data) => panel.rows = rows(&data),
                Err(e) => panel.notes = vec![e],
            }
            panel.empty = "No hooks. Press g or w to write some in your editor.".to_string();
            app.refresh_panel(panel);
        })
    });
}

fn rows(data: &Value) -> Vec<Row> {
    let mut rows = Vec::new();
    for hook in data["hooks"].as_array().into_iter().flatten() {
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let on = hook["enabled"] != json!(false);
        let source = text(&hook["source"]);
        let name = text(&hook["name"]);
        let id = json!([source, name, on]).to_string();
        let row = Row::new(id, name)
            .mark(if on { "✓" } else { " " })
            .detail(display_path(&source, 40));
        rows.push(if on { row } else { row.tone(Tone::Dim) });
        for action in hook["actions"].as_array().into_iter().flatten() {
            let matcher = match text(&action["matcher"]) {
                m if m.is_empty() => String::new(),
                m => format!(" {m}"),
            };
            rows.push(Row::note(format!(
                "  {}{matcher}: {}",
                text(&action["event"]),
                text(&action["command"])
            )));
        }
    }
    rows
}

fn edit(app: &mut AppState, path: PathBuf) {
    if !path.exists() {
        let made = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, EXAMPLE));
        if let Err(e) = made {
            app.set_toast(format!("Could not make {}: {e}", path.display()));
            return;
        }
    }
    app.job = Some(Job::Edit(path, None));
}

/// The editor was closed.
pub fn reread(app: &mut AppState) {
    if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Hooks) {
        load(app);
    }
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: Option<&str>) -> bool {
    let chosen = id
        .and_then(|id| serde_json::from_str::<(String, String, bool)>(id).ok())
        .filter(|(source, ..)| !source.is_empty());
    match (key.code, chosen) {
        (KeyCode::Char('g'), _) => {
            if let Some(folder) = super::gemini_folder(app) {
                edit(app, folder.join("config/hooks.json"));
            }
        }
        (KeyCode::Char('w'), _) => edit(app, Path::new(&app.cwd).join(".agents/hooks.json")),
        (KeyCode::Char('e'), Some((source, ..))) => edit(app, PathBuf::from(source)),
        (KeyCode::Enter | KeyCode::Char(' '), Some((source, name, on))) => {
            let saved = update_json(Path::new(&source), |root| {
                if let Some(hook) = root.get_mut(&name).and_then(Value::as_object_mut) {
                    hook.insert("enabled".to_string(), json!(!on));
                }
            });
            match saved {
                Ok(()) => app.set_toast(format!("{name} is {}", if on { "off" } else { "on" })),
                Err(e) => app.set_toast(format!("Not changed: {e}")),
            }
            load(app);
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tools::{ENTER, test_app};

    #[test]
    fn a_hook_is_turned_off_in_its_own_file() {
        let dir = std::env::temp_dir().join(format!("xagy-hooks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("hooks.json");
        std::fs::write(&file, EXAMPLE.replace("false", "true")).unwrap();
        let list = rows(&json!({ "hooks": [{
            "name": "example", "source": file.to_string_lossy(), "enabled": true,
            "actions": [{ "event": "Stop", "command": "echo agy is done" }],
        }] }));
        assert_eq!(list.len(), 2);
        assert!(list[1].text.contains("Stop: echo agy is done"));

        let mut app = test_app();
        assert!(handle_key(&mut app, ENTER, Some(&list[0].id)));
        let now: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(now["example"]["enabled"], false);
        assert!(now["example"]["Stop"].is_array());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
