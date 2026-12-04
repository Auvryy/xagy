//! `/rename`: give a conversation another name.

use std::sync::Arc;

use serde_json::json;

use crate::acp::AcpBackend;
use crate::app::panel::Panel;
use crate::app::run_command::report_error;
use crate::app::state::{ActiveModal, AppState};
use crate::app::tools::Tool;

/// The conversation that gets a new name.
#[derive(Debug, Clone)]
pub struct Rename {
    id: String,
    /// Go back to the list of conversations afterwards.
    from_list: bool,
}

pub async fn current(app: &mut AppState, backend: &Arc<dyn AcpBackend>, name: &str) {
    let Some(id) = app.session_id.clone() else {
        return;
    };
    if !app.has_chat() {
        app.set_toast("Send a message first, then give it a name");
        return;
    }
    let old = app.session_title.clone();
    start(app, id, &old, false);
    if !name.is_empty() {
        save(app, backend, name).await;
    }
}

/// Ask for the new name of a conversation in the list.
pub fn in_list(app: &mut AppState) {
    let found = app
        .filtered_sessions()
        .get(app.session_selected)
        .map(|s| (s.session_id.clone(), s.display_title().to_string()));
    if let Some((id, old)) = found {
        start(app, id, &old, true);
    }
}

fn start(app: &mut AppState, id: String, old: &str, from_list: bool) {
    let mut panel = Panel::new(Tool::Rename, "Rename this conversation");
    panel.ask("name", "Name", old);
    app.show_panel(panel);
    app.tools.rename = Some(Rename { id, from_list });
}

pub fn close(app: &mut AppState) {
    let from_list = app.tools.rename.take().is_some_and(|r| r.from_list);
    app.close_panel();
    if from_list {
        app.modal = ActiveModal::SessionSwitcher;
    }
}

pub async fn save(app: &mut AppState, backend: &Arc<dyn AcpBackend>, name: &str) {
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    let Some(rename) = app.tools.rename.clone() else {
        return;
    };
    close(app);
    if name.is_empty() {
        app.set_toast("The name cannot be empty");
        return;
    }
    let request = json!({
        "cascadeId": rename.id,
        "annotations": { "title": name },
        "mergeAnnotations": true,
    });
    match backend.api("UpdateConversationAnnotations", request).await {
        Ok(_) => {
            if app.session_id.as_ref() == Some(&rename.id) {
                app.session_title.clone_from(&name);
            }
            for s in &mut app.session_list {
                if s.session_id == rename.id {
                    s.title = Some(name.clone());
                }
            }
            app.set_toast(format!("Renamed: {name}"));
        }
        Err(e) => report_error(app, "Not renamed", &e),
    }
}
