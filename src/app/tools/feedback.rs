//! `/feedback`: report a problem on GitHub.

use crossterm::event::{KeyCode, KeyEvent};

use crate::app::agy_data::agy_version;
use crate::app::panel::{Panel, Row};
use crate::app::state::AppState;
use crate::app::tools::Tool;

const XAGY: &str = "https://github.com/Auvryy/xagy/issues/new";
const AGY: &str = "https://github.com/google-antigravity/antigravity-cli/issues/new";

pub fn open(app: &mut AppState, text: &str) {
    let mut panel = Panel::new(Tool::Feedback, "Report a problem")
        .button("Enter choose", super::ENTER)
        .button("Esc close", super::ESC);
    panel.notes = vec![
        "This opens a form on GitHub in your browser. You can change it before you send it. It is public, and nothing from your chat is added.".to_string(),
    ];
    panel.rows = vec![
        Row::new("xagy", "Something in xagy"),
        Row::new("agy", "Something in agy, its models or your account"),
    ];
    app.tools.feedback = text.to_string();
    app.show_panel(panel);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: &str) -> bool {
    if key.code != KeyCode::Enter {
        return false;
    }
    let text = app.tools.feedback.clone();
    if let Some(p) = app.panel.as_mut() {
        p.ask(id, "In one line, what is wrong", &text);
    }
    true
}

pub fn typed(app: &mut AppState, about: &str, text: &str) {
    let title = text.trim().to_string();
    if title.is_empty() {
        app.set_toast("Write a few words first");
        return;
    }
    let form = if about == "agy" { AGY } else { XAGY };
    app.close_panel();
    app.spawn(async move {
        let agy = agy_version().await;
        Some(move |app: &mut AppState| {
            let terminal = std::env::var("TERM_PROGRAM")
                .or_else(|_| std::env::var("TERM"))
                .unwrap_or_default();
            let body = format!(
                "What happened:\n\n\nWhat I expected:\n\n\nHow to see it again:\n1. \n\n\
                 xagy {}, {agy}, {} {}, {terminal}\n",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
            );
            let link = format!("{form}?title={}&body={}", encode(&title), encode(&body));
            super::open_link(app, &link);
        })
    });
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tools::{ENTER, test_app};

    #[test]
    fn a_report_needs_a_title_and_is_encoded() {
        let mut app = test_app();
        open(&mut app, "");
        assert!(handle_key(&mut app, ENTER, "xagy"));
        assert!(app.panel.as_ref().unwrap().input.is_some());
        typed(&mut app, "xagy", "  ");
        assert!(app.panel.is_some());
        typed(&mut app, "xagy", "It broke");
        assert!(app.panel.is_none());
        assert_eq!(encode("a b&c=é\n"), "a%20b%26c%3D%C3%A9%0A");
    }
}
