//! Features with a panel of their own. Each file is one feature: `open` fills the panel and
//! `handle_key` does what its keys say.

use std::path::PathBuf;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::acp::AcpBackend;
use crate::app::panel::{Input, Panel, Row, Tone};
use crate::app::state::{ActiveModal, AppState};
use crate::ui::clipboard::copy_to_clipboard;

pub mod artifacts;
pub mod code_search;
pub mod credits;
pub mod feedback;
pub mod hooks;
pub mod keybindings;
pub mod mcp;
pub mod permissions;
pub mod plugins;
pub mod projects;
pub mod remote;
pub mod rename;
pub mod rewind;
pub mod settings;
pub mod status_items;
pub mod tasks;
pub mod voice;

pub const ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
pub const ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Artifact,
    Artifacts,
    CodeSearch,
    Credits,
    Feedback,
    Fork,
    Hooks,
    Keybindings,
    Mcp,
    MultiSetting,
    Permissions,
    PluginHooksReview,
    Plugins,
    Projects,
    Question,
    Remote,
    Rename,
    Rewind,
    RewindPreview,
    Settings,
    StatusLine,
    TaskOutput,
    Tasks,
    Voice,
    WindowTitle,
}

/// Something a tool asks about before it does it.
#[derive(Debug, Clone)]
pub enum Question {
    DeleteProject(String),
    RemoveMcp(String),
    StartRemote {
        persistent: bool,
        name: Option<String>,
    },
    UnpairRemote(usize),
    UninstallPlugin(String),
}

/// What the tools remember between keys.
#[derive(Debug, Default)]
pub struct ToolState {
    pub artifacts: artifacts::Artifacts,
    pub code_search: code_search::CodeSearch,
    pub credits: serde_json::Value,
    pub feedback: String,
    pub permissions: permissions::Permissions,
    pub projects: Vec<serde_json::Value>,
    /// The open question, and the panel to go back to.
    question: Option<(Question, Panel)>,
    pub rename: Option<rename::Rename>,
    pub rewind: rewind::Rewind,
    pub agy_tasks: Vec<tasks::AgyTask>,
    pub voice: Option<voice::Voice>,
    voice_number: u64,
    /// The task whose output is open.
    pub task_shown: String,
    pub multi_setting: Option<settings::MultiSetting>,
    pub fork_turns: Vec<(usize, String, String)>,
    pub mcp_servers: Vec<mcp::McpServer>,
    pub plugins: Vec<plugins::PluginEntry>,
    pub pending_hook_review: Option<plugins::PendingHookReview>,
}

/// Returns false if the key means nothing here.
pub async fn handle_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) -> bool {
    let Some(panel) = &app.panel else {
        return false;
    };
    let tool = panel.tool;
    let row = panel.current().map(|r| r.id.clone());
    let id = row.as_deref();
    match (tool, id) {
        (Tool::Artifact | Tool::Artifacts, _) => {
            artifacts::handle_key(app, backend, tool, key, id).await
        }
        (Tool::Rewind | Tool::RewindPreview, Some(id)) => {
            rewind::handle_key(app, backend, tool, key, id).await
        }
        (Tool::CodeSearch, _) => code_search::handle_key(app, key, id),
        (Tool::Credits, Some(id)) => credits::handle_key(app, key, id),
        (Tool::Feedback, Some(id)) => feedback::handle_key(app, key, id),
        (Tool::Fork, Some(id)) => {
            if key.code == KeyCode::Enter {
                if let Ok(idx) = id.parse::<usize>() {
                    app.close_panel();
                    crate::app::run_command::fork_at_selected(app, backend, idx).await;
                }
                true
            } else {
                false
            }
        }
        (Tool::Hooks, _) => hooks::handle_key(app, key, id),
        (Tool::Mcp, _) => mcp::handle_key(app, key, id),
        (Tool::Plugins | Tool::PluginHooksReview, _) => plugins::handle_key(app, tool, key, id),
        (Tool::Permissions, _) => permissions::handle_key(app, backend, key, id).await,
        (Tool::Projects, Some(id)) => projects::handle_key(app, backend, key, id).await,
        (Tool::Question, Some(id)) => answer(app, backend, key, id).await,
        (Tool::Remote, _) => remote::handle_key(app, key, id),
        (Tool::Settings, _) => settings::handle_key(app, key, id),
        (Tool::MultiSetting, _) => settings::handle_multi_key(app, key, id),
        (Tool::Voice, _) => voice::handle_key(app, key),
        (Tool::Tasks | Tool::TaskOutput, _) => tasks::handle_key(app, backend, tool, key, id).await,
        (Tool::Keybindings, Some(id)) => keybindings::handle_key(app, key, id),
        (Tool::StatusLine | Tool::WindowTitle, Some(id)) => {
            status_items::handle_key(app, tool, key, id)
        }
        _ => false,
    }
}

/// The text field was confirmed with Enter.
pub async fn submitted(app: &mut AppState, backend: &Arc<dyn AcpBackend>, input: Input) {
    match app.panel.as_ref().map(|p| p.tool) {
        Some(Tool::Artifact) => artifacts::commented(app, &input.purpose, &input.text),
        Some(Tool::Feedback) => feedback::typed(app, &input.purpose, &input.text),
        Some(Tool::Permissions) => {
            permissions::typed(app, backend, &input.purpose, &input.text).await;
        }
        Some(Tool::Projects) => projects::typed(app, backend, &input.purpose, &input.text).await,
        Some(Tool::Plugins) => plugins::typed(app, &input.purpose, &input.text),
        Some(Tool::Remote) => remote::typed(app, &input.purpose, &input.text),
        Some(Tool::Settings) => settings::typed(app, &input.purpose, &input.text),
        Some(tool @ (Tool::StatusLine | Tool::WindowTitle)) => {
            status_items::typed(app, tool, &input.text);
        }
        Some(Tool::Rename) => rename::save(app, backend, &input.text).await,
        _ => {}
    }
}

pub fn input_cancelled(app: &mut AppState) {
    if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Rename) {
        rename::close(app);
    }
}

pub(crate) fn update_remote_back_panel(app: &mut AppState, panel: Panel) {
    if let Some((_, back)) = app.tools.question.as_mut()
        && back.tool == Tool::Remote
    {
        *back = panel;
    }
}

/// Ask before doing something. Cancel is selected, and goes back to the open panel.
pub fn ask(app: &mut AppState, question: Question, title: &str, lines: &[&str], action: &str) {
    let Some(back) = app.panel.take() else { return };
    let mut panel = Panel::new(Tool::Question, title)
        .button("Enter choose", ENTER)
        .button("Esc cancel", ESC);
    panel.notes = lines.iter().map(|l| (*l).to_string()).collect();
    panel.rows = vec![
        Row::new("no", "Cancel"),
        Row::new("yes", action).tone(Tone::Warning),
    ];
    app.tools.question = Some((question, back));
    app.show_panel(panel);
}

async fn answer(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
    id: &str,
) -> bool {
    let cancel = key.code == KeyCode::Esc || key.code == KeyCode::Char('q');
    if !cancel && key.code != KeyCode::Enter {
        return false;
    }
    let Some((question, back)) = app.tools.question.take() else {
        return false;
    };
    app.panel = Some(back);
    app.modal = ActiveModal::Panel;
    if !cancel && id == "yes" {
        match question {
            Question::DeleteProject(id) => projects::delete(app, backend, &id).await,
            Question::RemoveMcp(name) => mcp::remove(app, &name),
            Question::StartRemote { persistent, name } => {
                remote::start(app, persistent, name.as_deref())
            }
            Question::UnpairRemote(number) => remote::unpair(app, number),
            Question::UninstallPlugin(id) => plugins::uninstall(app, &id),
        }
    }
    true
}

/// The folder where agy and Google's other tools keep their files. None in the demo.
pub fn gemini_folder(app: &AppState) -> Option<PathBuf> {
    let settings = app.orch_settings_path.as_ref()?;
    Some(settings.parent()?.parent()?.to_path_buf())
}

/// Open a link in the browser, or copy it if there is none here.
pub fn open_link(app: &mut AppState, link: &str) {
    if crate::app::shell::open_link(link) {
        app.set_toast("Opened in your browser");
    } else {
        copy_to_clipboard(link);
        app.set_toast("No browser here · the link is copied");
    }
}

/// `file:///a%20b` → `/a b`
pub fn path_of_uri(uri: &str) -> PathBuf {
    let raw = uri.strip_prefix("file://").unwrap_or(uri).as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = (raw[i] == b'%')
            .then(|| raw.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        bytes.push(hex.unwrap_or(raw[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8_lossy(&bytes).into_owned();
    // `file:///C:/x` on Windows
    let drive = path.as_bytes().get(2) == Some(&b':') && path.starts_with('/');
    PathBuf::from(if drive { &path[1..] } else { &path })
}

/// `/a b` → `file:///a%20b`
pub fn uri_of_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut out = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:@!$&'()*+,;=".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The text to look for changed, in a tool that searches by itself.
pub fn filter_changed(app: &mut AppState) {
    if app
        .panel
        .as_ref()
        .is_some_and(|p| p.tool == Tool::CodeSearch)
    {
        code_search::search(app);
    }
}

/// For tests: none of the user's files, and nothing runs in the background, so neither agy nor the
/// browser is started.
#[cfg(test)]
fn test_app() -> AppState {
    let mut app = AppState::new(crate::config::Config::default(), "/tmp".to_string());
    app.config_save_path = None;
    app.last_model_path = None;
    app.favorites_path = None;
    app.orch_settings_path = None;
    app.usage_cache_path = None;
    app.agy_settings = crate::app::agy_settings::AgySettings::load(None, None);
    assert!(app.ui_tx.is_none());
    app
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_survive_as_uris() {
        for path in ["/home/me/a b/ü%20.md", "/x", "C:/Users/me/a.md"] {
            assert_eq!(path_of_uri(&uri_of_path(path)), PathBuf::from(path));
        }
        assert_eq!(uri_of_path("/a b"), "file:///a%20b");
        assert_eq!(uri_of_path(r"C:\a"), "file:///C:/a");
    }
}
