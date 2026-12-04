//! `/remote-control`: use agy on this computer from another device.

use crossterm::event::{KeyCode, KeyEvent};

use crate::app::agy_data::run_agy;
use crate::app::panel::{Panel, Row};
use crate::app::state::AppState;
use crate::app::tools::{Question, Tool};

const PAGE: &str = "https://antigravity.google.com";

pub fn open(app: &mut AppState) {
    if app.is_demo {
        app.set_toast("Not available in the demo");
        return;
    }
    show(app, "Loading…");
    run(app, &["status"]);
}

fn run(app: &AppState, args: &[&str]) {
    let args: Vec<String> = std::iter::once("remote-control")
        .chain(args.iter().copied())
        .map(str::to_string)
        .collect();
    app.spawn(async move {
        let mut text = run_agy(&args, false).await.unwrap_or_else(|e| e);
        if args[1] != "status" {
            let status = ["remote-control", "status"].map(str::to_string);
            let now = run_agy(&status, false).await.unwrap_or_else(|e| e);
            text = format!("{text}\n{now}");
        }
        Some(move |app: &mut AppState| {
            if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Remote) {
                show(app, &text);
            }
        })
    });
}

fn show(app: &mut AppState, status: &str) {
    let mut panel = Panel::new(Tool::Remote, "Remote control")
        .button("Enter choose", super::ENTER)
        .button("Esc close", super::ESC);
    let on = status
        .lines()
        .rev()
        .find_map(|l| l.split_once("Daemon status:"))
        .is_some_and(|(_, s)| s.trim() == "active");
    let toggle = if on {
        Row::new("stop", "Turn it off")
    } else {
        Row::new("start", "Turn it on")
    };
    panel.rows = vec![toggle, Row::new("page", format!("Open {PAGE}"))];
    panel.rows.push(Row::heading("What agy says"));
    let lines = status.lines().filter(|l| !l.trim().is_empty());
    panel.rows.extend(lines.map(Row::note));
    panel.notes = vec![
        "Google's service connects your other devices to agy on this computer. They see your saved conversations.".to_string(),
    ];
    app.show_panel(panel);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: &str) -> bool {
    if key.code != KeyCode::Enter {
        return false;
    }
    match id {
        "stop" => {
            show(app, "Turning it off…");
            run(app, &["stop"]);
        }
        "start" => super::ask(
            app,
            Question::StartRemote,
            "Turn on remote control?",
            &[
                "Anyone signed in to your Google account can then use agy on this computer: run commands, and read and change files.",
                "It stays on until you turn it off here, or until this computer restarts.",
            ],
            "Turn it on",
        ),
        "page" => super::open_link(app, PAGE),
        _ => return false,
    }
    true
}

pub fn start(app: &mut AppState) {
    show(app, "Turning it on…");
    run(app, &["start", "--session"]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tools::{ENTER, test_app};

    #[test]
    fn turning_it_on_asks_first() {
        let mut app = test_app();
        show(&mut app, "Daemon status: inactive");
        assert_eq!(app.panel.as_ref().unwrap().rows[0].id, "start");
        assert!(handle_key(&mut app, ENTER, "start"));
        let panel = app.panel.as_ref().unwrap();
        assert_eq!(panel.tool, Tool::Question);
        assert_eq!(panel.current().unwrap().id, "no");

        // The newest status counts
        show(&mut app, "Daemon status: inactive\nDaemon status: active");
        assert_eq!(app.panel.as_ref().unwrap().rows[0].id, "stop");
    }
}
