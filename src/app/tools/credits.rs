//! `/credits`: what is left of the AI credits, and whether agy may use them.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::app::agy_data::agy_answer;
use crate::app::agy_settings::write_settings;
use crate::app::panel::{Panel, Row, letter};
use crate::app::state::AppState;
use crate::app::tools::Tool;

pub fn open(app: &mut AppState) {
    if app.is_demo {
        app.set_toast("Not available in the demo");
        return;
    }
    show(app, None);
    let cwd = app.cwd.clone();
    app.spawn(async move {
        let answer = agy_answer("/credits", &cwd).await;
        Some(move |app: &mut AppState| {
            if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Credits) {
                show(app, Some(answer));
            }
        })
    });
}

fn show(app: &mut AppState, answer: Option<Result<Value, String>>) {
    if let Some(Ok(data)) = &answer {
        app.tools.credits = data.clone();
    }
    let mut panel = Panel::new(Tool::Credits, "AI credits")
        .button("Enter choose", super::ENTER)
        .button("Esc close", super::ESC);
    panel.notes = vec![
        match (&answer, app.tools.credits["remaining_credits"].as_f64()) {
            (Some(Err(e)), _) => format!("agy gave no answer: {e}"),
            (_, Some(left)) => format!("{left} credits left"),
            _ => "Loading…".to_string(),
        },
    ];
    let on = app.agy_settings.is_on("useG1Credits");
    panel.rows = vec![
        Row::new("use", "Use credits when the quota is used up").mark(if on { "✓" } else { " " }),
        Row::new("buy", "Open the page with plans and credits in the browser").mark(" "),
    ];
    app.show_panel(panel);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: &str) -> bool {
    if !matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) && key != letter('o') {
        return false;
    }
    if id == "buy" {
        let link = app.tools.credits["upgrade_uri"]
            .as_str()
            .unwrap_or("https://antigravity.google/g1-upgrade")
            .to_string();
        super::open_link(app, &link);
        return true;
    }
    let Some(path) = app.orch_settings_path.clone() else {
        return true;
    };
    let on = app.agy_settings.is_on("useG1Credits");
    if let Err(e) = write_settings(&path, &[("useG1Credits", json!(!on))]) {
        app.set_toast(format!("Not changed: {e}"));
    }
    app.reload_agy_settings();
    let data = app.tools.credits.clone();
    show(app, (!data.is_null()).then_some(Ok(data)));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tools::{ENTER, test_app};

    #[test]
    fn credits_are_shown_and_their_use_is_saved() {
        let dir = std::env::temp_dir().join(format!("xagy-credits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"editor":"nano"}"#).unwrap();
        let mut app = test_app();
        app.orch_settings_path = Some(file.clone());
        app.reload_agy_settings();

        show(&mut app, Some(Err("offline".to_string())));
        assert!(app.panel.as_ref().unwrap().notes[0].contains("offline"));
        show(&mut app, Some(Ok(json!({ "remaining_credits": 120 }))));
        assert_eq!(app.panel.as_ref().unwrap().notes[0], "120 credits left");

        let read =
            || -> Value { serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap() };
        assert!(handle_key(&mut app, ENTER, "use"));
        assert_eq!(read(), json!({ "editor": "nano", "useG1Credits": true }));
        assert_eq!(app.panel.as_ref().unwrap().rows[0].mark, "✓");
        handle_key(&mut app, ENTER, "use");
        assert_eq!(read()["useG1Credits"], false);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
