//! `/rewind`: go back to before an earlier message. agy keeps the old contents of files it edited,
//! so it can bring those back too.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::acp::AcpBackend;
use crate::app::editing;
use crate::app::panel::{Panel, Row, Tone};
use crate::app::run_command::report_error;
use crate::app::state::{AppState, Job};
use crate::app::tools::Tool;

#[derive(Debug, Clone)]
pub struct Message {
    /// Position among the steps agy saved.
    step: i64,
    text: String,
}

#[derive(Debug, Default)]
pub struct Rewind {
    messages: Vec<Message>,
    chosen: Option<Message>,
}

/// The messages of the user, oldest first.
fn messages(answer: &Value) -> Vec<Message> {
    let steps = answer["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let text = |step: &Value| {
        let input = &step["userInput"];
        let text = match input["userResponse"].as_str() {
            Some(text) if !text.is_empty() => text.to_string(),
            _ => input["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|i| i["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        if !text.trim().is_empty() {
            text
        } else if input["media"].as_array().is_some_and(|a| !a.is_empty())
            || input["items"].as_array().is_some_and(|a| !a.is_empty())
        {
            "(attached media)".to_string()
        } else {
            String::new()
        }
    };
    steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s["type"] == "CORTEX_STEP_TYPE_USER_INPUT")
        .map(|(i, s)| Message {
            step: i as i64,
            text: text(s),
        })
        .filter(|m| !m.text.trim().is_empty())
        .collect()
}

pub async fn open(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(id) = app.session_id.clone().filter(|_| app.has_chat()) else {
        app.set_toast("There is nothing to go back to yet");
        return;
    };
    if app.streaming {
        app.set_toast("agy is working · interrupt it first");
        return;
    }
    let request = json!({ "cascadeId": id });
    let found = match backend.api("GetCascadeTrajectorySteps", request).await {
        Ok(answer) => messages(&answer),
        Err(e) => {
            report_error(app, "Cannot go back", &e);
            return;
        }
    };
    if found.is_empty() {
        app.set_toast("There is nothing to go back to yet");
        return;
    }
    app.tools.rewind.messages = found;
    list(app);
    if let Some(p) = app.panel.as_mut() {
        p.step(isize::MAX);
    }
}

fn list(app: &mut AppState) {
    let mut panel = Panel::new(Tool::Rewind, "Go back to before a message")
        .button("Enter choose", super::ENTER)
        .button("Esc close", super::ESC);
    let found = &app.tools.rewind.messages;
    panel.rows = found
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let line = m.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            let line: String = line.chars().take(160).collect();
            Row::new(i.to_string(), line).mark(&(i + 1).to_string())
        })
        .collect();
    app.show_panel(panel);
}

fn file_name(app: &AppState, uri: &str) -> String {
    let path = super::path_of_uri(uri);
    let path = path
        .strip_prefix(&app.cwd)
        .map(std::path::Path::to_path_buf)
        .unwrap_or(path);
    path.to_string_lossy().into_owned()
}

/// Show what would change, before anything does.
async fn preview(app: &mut AppState, backend: &Arc<dyn AcpBackend>, message: Message) {
    let Some(id) = app.session_id.clone() else {
        return;
    };
    let request = json!({ "cascadeId": id, "stepIndex": message.step - 1 });
    let answer = match backend.api("GetRevertPreview", request).await {
        Ok(answer) => answer,
        Err(e) => {
            report_error(app, "Cannot go back", &e);
            return;
        }
    };
    let files = answer["codeEditPreviews"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut panel = Panel::new(Tool::RewindPreview, "Go back?")
        .button("Enter do it", super::ENTER)
        .button("Esc back", super::ESC);
    let first: String = message
        .text
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(60)
        .collect();
    panel.notes = vec![format!(
        "This removes “{first}” and everything after it from the chat. The message goes back into the prompt."
    )];
    if files.is_empty() {
        panel.rows.push(Row::new("chat", "Go back"));
        panel.rows.push(Row::note(
            "agy has no file changes to undo after that point.",
        ));
    } else {
        panel
            .rows
            .push(Row::new("all", "Go back and undo agy's file changes"));
        panel
            .rows
            .push(Row::new("chat", "Go back and keep the files as they are"));
        panel.rows.push(Row::heading("Undoing changes these files"));
        for f in &files {
            let name = file_name(app, f["fileUri"].as_str().unwrap_or(""));
            let action = f["actionType"].as_str().unwrap_or("");
            let what = if action.ends_with("DELETE") {
                "is deleted, agy made it"
            } else if action.ends_with("CREATE") {
                "comes back"
            } else {
                "gets its old content"
            };
            let mut row = Row::note(format!("{name} {what}"));
            row.tone = Tone::Normal;
            panel.rows.push(row);
            for line in f["diff"]["lines"].as_array().into_iter().flatten() {
                let kind = line["type"].as_str().unwrap_or("");
                let (mark, tone) = match kind {
                    k if k.ends_with("INSERT") => ("+", Tone::Good),
                    k if k.ends_with("DELETE") => ("-", Tone::Bad),
                    _ => continue,
                };
                let text = line["text"].as_str().unwrap_or("").trim_end();
                let mut row = Row::note(format!("  {mark} {text}"));
                row.tone = tone;
                panel.rows.push(row);
            }
        }
        let warning = "Your own later changes to these files are lost too.";
        panel.rows.push(Row::note(warning));
    }
    panel.rows.push(Row::note(
        "Files that were changed by commands, not by agy's edits, stay as they are.",
    ));
    app.tools.rewind.chosen = Some(message);
    app.show_panel(panel);
}

async fn run(app: &mut AppState, backend: &Arc<dyn AcpBackend>, keep_files: bool) {
    let Some(id) = app.session_id.clone() else {
        return;
    };
    let Some(message) = app.tools.rewind.chosen.take() else {
        return;
    };
    app.close_panel();
    if app.streaming {
        app.set_toast("agy is working · interrupt it first");
        return;
    }
    // agy must not have the conversation open while it changes
    if let Err(e) = backend.close_session(&id).await {
        report_error(app, "Nothing was changed", &e);
        return;
    }
    let request = json!({
        "cascadeId": id,
        "stepIndex": message.step - 1,
        "conversationOnly": keep_files,
    });
    let done = backend.api("RevertToCascadeStep", request).await;
    let model = app.current_model_id.clone();
    let mode = app.current_mode_id.clone();
    let title = app.session_title.clone();
    match backend.load_session(&id, &app.cwd).await {
        Ok(init) => {
            // The history that is left follows as events
            app.apply_session_init(init, true);
            app.session_title = title;
            app.restore_choices(backend, model, mode).await;
        }
        Err(e) => {
            report_error(app, "Could not open it again", &e);
            app.job = Some(Job::Reconnect);
        }
    }
    match done {
        Ok(answer) => {
            if !app.composer.has_text() {
                app.composer.set_text(message.text.trim_end());
                editing::move_to_end(&mut app.composer);
            }
            app.focus = crate::app::Focus::Composer;
            let files = answer["metadata"]["revertedUris"]
                .as_array()
                .map_or(0, Vec::len);
            app.set_toast(match files {
                0 => "Went back".to_string(),
                1 => "Went back · 1 file restored".to_string(),
                n => format!("Went back · {n} files restored"),
            });
        }
        Err(e) => report_error(app, "Nothing was changed", &e),
    }
}

pub async fn handle_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    tool: Tool,
    key: KeyEvent,
    id: &str,
) -> bool {
    match (tool, key.code) {
        (Tool::Rewind, KeyCode::Enter) => {
            let chosen = id
                .parse()
                .ok()
                .and_then(|i: usize| app.tools.rewind.messages.get(i));
            if let Some(message) = chosen.cloned() {
                preview(app, backend, message).await;
            }
        }
        (Tool::RewindPreview, KeyCode::Enter) => run(app, backend, id == "chat").await,
        (Tool::RewindPreview, KeyCode::Esc | KeyCode::Char('q')) => list(app),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_users_messages() {
        let answer = json!({"steps": [
            {"type": "CORTEX_STEP_TYPE_USER_INPUT", "userInput": {"userResponse": "one"}},
            {"type": "CORTEX_STEP_TYPE_PLANNER_RESPONSE"},
            {"type": "CORTEX_STEP_TYPE_USER_INPUT", "userInput": {"items": [{"text": "two"}]}},
            {"type": "CORTEX_STEP_TYPE_USER_INPUT", "userInput": {"media": [{"mimeType": "image/png"}]}},
            {"type": "CORTEX_STEP_TYPE_USER_INPUT"},
        ]});
        let found: Vec<_> = messages(&answer)
            .into_iter()
            .map(|m| (m.step, m.text))
            .collect();
        assert_eq!(
            found,
            [
                (0, "one".to_string()),
                (2, "two".to_string()),
                (3, "(attached media)".to_string()),
            ]
        );
        assert!(messages(&json!({})).is_empty());
    }
}
