//! `/keybindings`: change xagy's shortcuts.

use crossterm::event::{KeyCode, KeyEvent};

use crate::app::keymap::{self, ACTIONS, Keys};
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::state::AppState;
use crate::app::tools::Tool;

pub fn open(app: &mut AppState) {
    let keys = &app.config.keys;
    let mut panel = Panel::new(Tool::Keybindings, "Keybindings")
        .button("Enter change", super::ENTER)
        .button("x no key", letter('x'))
        .button("r default", letter('r'))
        .button("/ search", letter('/'))
        .button("Esc close", super::ESC);
    if let Some(id) = &app.key_capture {
        let action = ACTIONS.iter().find(|a| a.id == id);
        let help = action.map_or("", |a| a.help);
        panel.notes = vec![format!("{help}: press the new key now. Esc cancels.")];
    }
    panel.rows = ACTIONS
        .iter()
        .map(|a| {
            let now = keymap::current(keys, a);
            let shown = match now.as_str() {
                "" => "no key".to_string(),
                name => keymap::display(name),
            };
            let row = Row::new(a.id, a.help).detail(shown);
            if now == a.default {
                row
            } else {
                row.tone(Tone::Accent)
            }
        })
        .collect();
    app.show_panel(panel);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: &str) -> bool {
    let Some(action) = ACTIONS.iter().find(|a| a.id == id) else {
        return false;
    };
    match key.code {
        KeyCode::Enter => {
            app.key_capture = Some(id.to_string());
            open(app);
        }
        KeyCode::Char('x') => save(app, id, Some("none".to_string())),
        KeyCode::Char('r') => {
            let default = keymap::parse(action.default);
            match default.map(|k| keymap::check(&app.config.keys, id, k)) {
                Some(Err(reason)) => app.set_toast(reason),
                _ => save(app, id, None),
            }
        }
        _ => return false,
    }
    true
}

/// The key pressed after Enter.
pub fn capture(app: &mut AppState, key: KeyEvent) {
    let Some(id) = app.key_capture.take() else {
        return;
    };
    if key.code == KeyCode::Esc {
        open(app);
        return;
    }
    match keymap::check(&app.config.keys, &id, key) {
        Ok(name) => {
            let is_default = ACTIONS.iter().any(|a| a.id == id && a.default == name);
            save(app, &id, (!is_default).then_some(name));
        }
        Err(reason) => {
            app.set_toast(reason);
            open(app);
        }
    }
}

fn save(app: &mut AppState, id: &str, key: Option<String>) {
    let keys: &mut Keys = &mut app.config.keys;
    match key {
        Some(name) => keys.insert(id.to_string(), name.into()),
        None => keys.remove(id),
    };
    app.save_config();
    open(app);
}
