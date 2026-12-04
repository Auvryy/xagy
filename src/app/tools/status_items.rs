//! `/statusline` and `/title`: choose and order what is shown.

use crossterm::event::{KeyCode, KeyEvent};

use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::state::AppState;
use crate::app::status::{self, STATUS_ITEMS, TITLE_ITEMS};
use crate::app::status_script::{Place, Script};
use crate::app::tools::Tool;

fn chosen(app: &mut AppState, tool: Tool) -> &mut Vec<String> {
    match tool {
        Tool::WindowTitle => &mut app.config.ui.window_title,
        _ => &mut app.config.ui.status_line,
    }
}

pub fn open(app: &mut AppState, tool: Tool) {
    let (title, items) = match tool {
        Tool::WindowTitle => ("Window title", TITLE_ITEMS),
        _ => ("Status line", STATUS_ITEMS),
    };
    app.refresh_branch();
    let on = chosen(app, tool).clone();
    let preview = match tool {
        Tool::WindowTitle => status::window_title(app),
        _ => status::parts(app, &on, &app.status_script).join(" · "),
    };
    let mut panel = Panel::new(tool, title)
        .button("Enter show or hide", super::ENTER)
        .button("K move up", letter('K'))
        .button("J move down", letter('J'))
        .button("c your own command", letter('c'))
        .button("r default", letter('r'))
        .button("Esc close", super::ESC);
    panel.notes = vec![if preview.is_empty() {
        "Now: nothing".to_string()
    } else {
        format!("Now: {preview}")
    }];
    let find = |id: &str| items.iter().find(|(i, _)| *i == id);
    let shown = on.iter().filter_map(|id| find(id));
    let hidden = items.iter().filter(|(id, _)| !on.iter().any(|o| o == id));
    panel.rows = shown
        .map(|(id, help)| Row::new(*id, *help).mark("✓"))
        .chain(hidden.map(|(id, help)| Row::new(*id, *help).mark(" ").tone(Tone::Dim)))
        .collect();
    app.show_panel(panel);
}

fn place(tool: Tool) -> Place {
    match tool {
        Tool::WindowTitle => Place::Title,
        _ => Place::StatusLine,
    }
}

/// The user's own command. Empty takes the one set for agy, if any.
pub fn typed(app: &mut AppState, tool: Tool, text: &str) {
    let command = text.trim().to_string();
    let ui = &mut app.config.ui;
    match tool {
        Tool::WindowTitle => ui.title_command = command,
        _ => ui.status_command = command,
    }
    *place(tool).script(app) = Script::default();
    let has_command = !place(tool).command(app).is_empty();
    let on = chosen(app, tool);
    let shown = on.iter().any(|id| id == "script");
    if has_command && !shown {
        on.push("script".to_string());
    } else if !has_command {
        on.retain(|id| id != "script");
    }
    app.save_config();
    open(app, tool);
}

pub fn handle_key(app: &mut AppState, tool: Tool, key: KeyEvent, id: &str) -> bool {
    let no_command = id == "script" && place(tool).command(app).is_empty();
    if key.code == KeyCode::Char('c') || no_command && key.code == KeyCode::Enter {
        let now = place(tool).command(app);
        if let Some(panel) = app.panel.as_mut() {
            panel.ask("command", "Command", &now);
        }
        return true;
    }
    let on = chosen(app, tool);
    let at = on.iter().position(|o| o == id);
    match (key.code, at) {
        (KeyCode::Enter | KeyCode::Char(' '), Some(i)) => {
            on.remove(i);
        }
        (KeyCode::Enter | KeyCode::Char(' '), None) => on.push(id.to_string()),
        (KeyCode::Char('K'), Some(i)) if i > 0 => on.swap(i, i - 1),
        (KeyCode::Char('J'), Some(i)) if i + 1 < on.len() => on.swap(i, i + 1),
        (KeyCode::Char('K' | 'J'), _) => {}
        (KeyCode::Char('r'), _) => {
            let default = crate::config::UiConfig::default();
            *on = match tool {
                Tool::WindowTitle => default.window_title,
                _ => default.status_line,
            };
        }
        _ => return false,
    }
    app.save_config();
    open(app, tool);
    true
}
