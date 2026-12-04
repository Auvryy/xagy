//! Features with a panel of their own. Each file is one feature: `open` fills the panel and
//! `handle_key` does what its keys say.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::acp::AcpBackend;
use crate::app::panel::Input;
use crate::app::state::AppState;

pub mod code_search;
pub mod keybindings;
pub mod status_items;

pub const ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
pub const ESC: KeyEvent = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    CodeSearch,
    Keybindings,
    StatusLine,
    WindowTitle,
}

/// What the tools remember between keys.
#[derive(Debug, Default)]
pub struct ToolState {
    pub code_search: code_search::CodeSearch,
}

/// Returns false if the key means nothing here.
pub async fn handle_key(app: &mut AppState, _backend: &Arc<dyn AcpBackend>, key: KeyEvent) -> bool {
    let Some(panel) = &app.panel else {
        return false;
    };
    let tool = panel.tool;
    let row = panel.current().map(|r| r.id.clone());
    let id = row.as_deref();
    match (tool, id) {
        (Tool::CodeSearch, _) => code_search::handle_key(app, key, id),
        (Tool::Keybindings, Some(id)) => keybindings::handle_key(app, key, id),
        (Tool::StatusLine | Tool::WindowTitle, Some(id)) => {
            status_items::handle_key(app, tool, key, id)
        }
        _ => false,
    }
}

/// The text field was confirmed with Enter.
pub async fn submitted(_app: &mut AppState, _backend: &Arc<dyn AcpBackend>, _input: Input) {}

pub fn input_cancelled(_app: &mut AppState) {}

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
