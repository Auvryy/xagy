//! `/projects`: start a conversation in another folder or in one of agy's projects.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::acp::AcpBackend;
use crate::app::actions::restore_last_model;
use crate::app::panel::{Panel, Row, letter};
use crate::app::run_command::{apply_start_mode, report_error};
use crate::app::send::{Open, open_or_ask};
use crate::app::state::{ActiveModal, AppState, display_path};
use crate::app::tools::{Question, Tool, path_of_uri, uri_of_path};

/// agy's own ones, for conversations without a project.
const BUILT_IN: &[&str] = &["default-cli-project", "outside-of-project"];

fn folder(project: &Value) -> Option<String> {
    let resources = project["projectResources"]["resources"].as_array()?;
    resources
        .iter()
        .find_map(|r| {
            r["folderUri"]
                .as_str()
                .or(r["gitFolder"]["folderUri"].as_str())
        })
        .map(|uri| path_of_uri(uri).to_string_lossy().into_owned())
}

async fn load(backend: &Arc<dyn AcpBackend>) -> anyhow::Result<Vec<Value>> {
    let answer = backend.api("ListProjects", json!({})).await?;
    let ids = answer["projectIds"].clone();
    if ids.as_array().is_none_or(Vec::is_empty) {
        return Ok(Vec::new());
    }
    let answer = backend.api("ReadProjects", json!({ "ids": ids })).await?;
    let all = answer["projects"].as_array().cloned().unwrap_or_default();
    Ok(all
        .into_iter()
        .filter(|p| !BUILT_IN.contains(&p["id"].as_str().unwrap_or("")))
        .collect())
}

pub async fn open(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    // Old agy versions have no projects, but folders always work
    app.tools.projects = load(backend).await.unwrap_or_default();
    if let Ok(list) = backend.list_sessions(&app.cwd).await {
        app.session_list = list;
    }
    show(app);
}

fn show(app: &mut AppState) {
    let mut panel = Panel::new(Tool::Projects, "Projects and folders")
        .button("Enter new conversation", super::ENTER)
        .button("n new project", letter('n'))
        .button("r rename", letter('r'))
        .button("z archive", letter('z'))
        .button("x delete", letter('x'))
        .button("Esc close", super::ESC);
    let mut rows: Vec<(bool, Row)> = app
        .tools
        .projects
        .iter()
        .map(|p| {
            let archived = p["archived"] == json!(true);
            let id = p["id"].as_str().unwrap_or("");
            let name = p["name"].as_str().unwrap_or(id);
            let place = folder(p).map_or_else(|| "no folder".to_string(), |f| display_path(&f, 40));
            (
                archived,
                Row::new(format!("project:{id}"), name).detail(place),
            )
        })
        .collect();
    rows.sort_by_key(|(_, row)| row.text.to_lowercase());
    let (archived, active): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(a, _)| *a);
    if !active.is_empty() {
        panel.rows.push(Row::heading("Projects"));
        panel.rows.extend(active.into_iter().map(|(_, r)| r));
    }
    let mut seen = HashSet::new();
    let here = app.cwd.clone();
    let mut sessions: Vec<_> = app.session_list.iter().collect();
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let recent = std::iter::once(here.as_str())
        .chain(sessions.iter().map(|s| s.cwd.as_str()))
        .filter(|c| !c.is_empty() && seen.insert((*c).to_string()) && Path::new(c).is_dir())
        .take(30)
        .map(|c| {
            let row = Row::new(format!("folder:{c}"), display_path(c, 70));
            if c == here { row.detail("here") } else { row }
        });
    panel.rows.push(Row::heading("Recent folders"));
    panel.rows.extend(recent);
    if !archived.is_empty() {
        panel.rows.push(Row::heading("Archived projects"));
        panel.rows.extend(archived.into_iter().map(|(_, r)| r));
    }
    app.show_panel(panel);
}

fn find(app: &AppState, id: &str) -> Option<Value> {
    let id = id.strip_prefix("project:")?;
    app.tools
        .projects
        .iter()
        .find(|p| p["id"] == json!(id))
        .cloned()
}

pub async fn start_in(app: &mut AppState, backend: &Arc<dyn AcpBackend>, project: &Value) {
    let cwd = folder(project).unwrap_or_else(|| app.cwd.clone());
    if !Path::new(&cwd).is_dir() {
        app.set_toast(format!("{cwd} is not there anymore"));
        return;
    }
    let request = json!({
        "source": "CORTEX_TRAJECTORY_SOURCE_CLI",
        "trajectoryType": "CORTEX_TRAJECTORY_TYPE_CASCADE",
        "workspaceUris": [uri_of_path(&cwd)],
        "projectEnvConfig": { "projectId": project["id"] },
        "interactionMode": "INTERACTION_MODE_INTERACTIVE",
    });
    let opened = async {
        let answer = backend.api("StartCascade", request).await?;
        let id = answer["cascadeId"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("agy did not start a conversation"))?;
        backend.add_unused_session(id).await;
        backend.resume_session(id, &cwd).await
    };
    match opened.await {
        Ok(init) => {
            app.close_panel();
            app.set_workspace(cwd.clone());
            app.shell_cwd = cwd;
            app.apply_session_init(init, true);
            app.session_title = "New Session".to_string();
            restore_last_model(app, backend).await;
            apply_start_mode(app, backend).await;
            let name = project["name"].as_str().unwrap_or("");
            app.set_toast(format!("New conversation in {name}"));
        }
        Err(e) => report_error(app, "Not started", &e),
    }
}

/// Save a changed project and show the list again.
async fn save(app: &mut AppState, backend: &Arc<dyn AcpBackend>, request: Value, done: &str) {
    match backend.api("UpdateProject", request).await {
        Ok(_) => {
            app.set_toast(done);
            open(app, backend).await;
        }
        Err(e) => report_error(app, "Not changed", &e),
    }
}

pub async fn handle_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
    id: &str,
) -> bool {
    let project = find(app, id);
    match (key.code, project) {
        (KeyCode::Enter, Some(project)) => {
            open_or_ask(app, backend, Open::Project(project)).await;
        }
        (KeyCode::Enter, None) => {
            if let Some(folder) = id.strip_prefix("folder:") {
                app.shell_cwd = folder.to_string();
                app.close_panel();
                open_or_ask(app, backend, Open::New).await;
            }
        }
        (KeyCode::Char('n'), _) => {
            let place = id
                .strip_prefix("folder:")
                .map_or_else(|| app.cwd.clone(), str::to_string);
            let name = Path::new(&place).file_name();
            let name = name.map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            if let Some(p) = app.panel.as_mut() {
                p.notes = vec![format!("A project for {}", display_path(&place, 60))];
                p.ask(&format!("new:{place}"), "Name", &name);
            }
        }
        (KeyCode::Char('r'), Some(project)) => {
            if let Some(p) = app.panel.as_mut() {
                let old = project["name"].as_str().unwrap_or("");
                p.ask(&format!("name:{id}"), "Name", old);
            }
        }
        (KeyCode::Char('z'), Some(mut project)) => {
            let archive = project["archived"] != json!(true);
            project["archived"] = json!(archive);
            let done = if archive {
                "Archived"
            } else {
                "Not archived anymore"
            };
            save(app, backend, json!({ "project": project }), done).await;
        }
        (KeyCode::Char('x'), Some(project)) => {
            let name = project["name"].as_str().unwrap_or("").to_string();
            super::ask(
                app,
                Question::DeleteProject(id.to_string()),
                &format!("Delete the project {name}?"),
                &[
                    "This also deletes all its conversations, for good. Your files stay.",
                    "Archive it instead (z) to only hide it.",
                ],
                "Delete the project and its conversations",
            );
        }
        (KeyCode::Char('r' | 'z' | 'x'), None) => app.set_toast("This is a folder, not a project"),
        _ => return false,
    }
    true
}

pub async fn typed(app: &mut AppState, backend: &Arc<dyn AcpBackend>, purpose: &str, text: &str) {
    let name = text.trim();
    if name.is_empty() {
        app.set_toast("The name cannot be empty");
        return;
    }
    if let Some(place) = purpose.strip_prefix("new:") {
        let project = json!({
            "id": new_id(),
            "name": name,
            "projectResources": { "resources": [{ "folderUri": uri_of_path(place) }] },
        });
        match backend
            .api("CreateProject", json!({ "project": project }))
            .await
        {
            Ok(_) => {
                app.set_toast(format!("Made the project {name}"));
                open(app, backend).await;
            }
            Err(e) => report_error(app, "Not made", &e),
        }
    } else if let Some(mut project) = purpose.strip_prefix("name:").and_then(|id| find(app, id)) {
        project["name"] = json!(name);
        let request = json!({ "project": project, "rename": true });
        save(app, backend, request, "Renamed").await;
    }
}

/// Open an existing project by ID or name (used by `--project`).
pub async fn start_named(app: &mut AppState, backend: &Arc<dyn AcpBackend>, wanted: &str) {
    let Ok(projects) = load(backend).await else {
        app.set_toast(format!("Could not look up project `{wanted}`"));
        return;
    };
    let found = projects.into_iter().find(|p| {
        p["id"].as_str() == Some(wanted)
            || p["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
    });
    match found {
        Some(project) => start_in(app, backend, &project).await,
        None => app.set_toast(format!("Project not found: {wanted}")),
    }
}

/// Create a new project for the current folder and start in it (used by `--new-project`).
pub async fn create_and_start(app: &mut AppState, backend: &Arc<dyn AcpBackend>, name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let project = json!({
        "id": new_id(),
        "name": name,
        "projectResources": { "resources": [{ "folderUri": uri_of_path(&app.cwd) }] },
    });
    match backend
        .api("CreateProject", json!({ "project": project }))
        .await
    {
        Ok(_) => start_in(app, backend, &project).await,
        Err(e) => report_error(app, "Could not create project", &e),
    }
}

pub async fn delete(app: &mut AppState, backend: &Arc<dyn AcpBackend>, id: &str) {
    let Some(project) = find(app, id) else { return };
    // A conversation must not be open while it is deleted
    if let Some(current) = app.session_id.clone() {
        let request = json!({ "conversationId": current });
        let here = backend.api("GetConversationMetadata", request).await;
        if here.is_ok_and(|m| m["metadata"]["projectId"] == project["id"]) {
            app.modal = ActiveModal::Panel;
            app.set_toast("The open conversation belongs to it · start a /new one elsewhere first");
            open(app, backend).await;
            return;
        }
    }
    match backend
        .api("DeleteProject", json!({ "id": project["id"] }))
        .await
    {
        Ok(_) => app.set_toast("Deleted"),
        Err(e) => report_error(app, "Not deleted", &e),
    }
    open(app, backend).await;
}

/// A random ID in the usual form.
fn new_id() -> String {
    let hex = crate::acp::agy_api::new_token().unwrap_or_else(|_| "0".repeat(48));
    format!(
        "{}-{}-4{}-a{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..15],
        &hex[15..18],
        &hex[18..30]
    )
}
