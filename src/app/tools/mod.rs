//! Features with a panel of their own. Each file is one feature: `open` fills the panel and
//! `handle_key` does what its keys say.

use std::path::PathBuf;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::acp::AcpBackend;
use crate::app::panel::Input;
use crate::app::state::AppState;

pub mod artifacts;
pub mod code_search;
pub mod keybindings;
pub mod rename;
pub mod rewind;
pub mod status_items;
pub mod tasks;

pub const ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
pub const ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Artifact,
    Artifacts,
    CodeSearch,
    Keybindings,
    Rename,
    Rewind,
    RewindPreview,
    StatusLine,
    TaskOutput,
    Tasks,
    WindowTitle,
}

/// What the tools remember between keys.
#[derive(Debug, Default)]
pub struct ToolState {
    pub artifacts: artifacts::Artifacts,
    pub code_search: code_search::CodeSearch,
    pub rename: Option<rename::Rename>,
    pub rewind: rewind::Rewind,
    pub agy_tasks: Vec<tasks::AgyTask>,
    /// The task whose output is open.
    pub task_shown: String,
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
        Some(Tool::Rename) => rename::save(app, backend, &input.text).await,
        _ => {}
    }
}

pub fn input_cancelled(app: &mut AppState) {
    if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Rename) {
        rename::close(app);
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
