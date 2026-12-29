//! `/artifact`: read the plans and other documents agy wrote, comment on them and approve them.

use std::collections::HashMap;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::acp::AcpBackend;
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::run_command::report_error;
use crate::app::send::send_or_hold;
use crate::app::session_list::time_ago;
use crate::app::state::{AppState, Job, Turn};
use crate::app::tools::{Tool, path_of_uri};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Artifact {
    uri: String,
    name: String,
    summary: String,
    updated: String,
    content: String,
    /// agy waits for the user's opinion.
    wants_review: bool,
}

#[derive(Debug, Clone)]
struct Comment {
    /// The line it is about. None: the whole document.
    line: Option<String>,
    text: String,
}

#[derive(Debug, Default)]
pub struct Artifacts {
    all: Vec<Artifact>,
    shown: Option<String>,
    /// Not sent yet, by document.
    comments: HashMap<String, Vec<Comment>>,
    /// Version of each document the user has answered or was told about.
    reviewed: HashMap<String, String>,
    announced: HashMap<String, String>,
    /// Show raw ```mermaid source instead of Unicode diagrams.
    raw_mermaid: bool,
}

fn parse(answer: &Value) -> Vec<Artifact> {
    let mut all: Vec<Artifact> = answer["artifactSnapshots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["artifactMetadata"]["userFacing"] != json!(false))
        .map(|a| {
            let text = |v: &Value| v.as_str().unwrap_or("").to_string();
            let meta = &a["artifactMetadata"];
            let updated = match text(&meta["updatedAt"]) {
                t if t.is_empty() => text(&a["lastEdited"]),
                t => t,
            };
            Artifact {
                uri: text(&a["artifactAbsoluteUri"]),
                name: text(&a["artifactName"]),
                summary: text(&meta["summary"]),
                updated,
                content: text(&a["content"]),
                wants_review: meta["requestFeedback"] == json!(true),
            }
        })
        .filter(|a| !a.uri.is_empty())
        .collect();
    all.sort_by(|a, b| b.updated.cmp(&a.updated));
    all
}

impl Artifacts {
    pub fn count(&self) -> usize {
        self.all.len()
    }

    fn waiting(&self, a: &Artifact) -> bool {
        a.wants_review && self.reviewed.get(&a.uri) != Some(&a.updated)
    }
}

pub async fn open(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(id) = app.session_id.clone() else {
        return;
    };
    match backend
        .api("GetArtifactSnapshots", json!({ "cascadeId": id }))
        .await
    {
        Ok(answer) => app.tools.artifacts.all = parse(&answer),
        Err(e) => {
            report_error(app, "Cannot read them", &e);
            return;
        }
    }
    let waiting: Vec<String> = app
        .tools
        .artifacts
        .all
        .iter()
        .filter(|a| app.tools.artifacts.waiting(a))
        .map(|a| a.uri.clone())
        .collect();
    // Usually there is one plan to look at
    if let [only] = &waiting[..] {
        show(app, only);
    } else {
        list(app);
    }
}

/// After agy is done: say so if it wrote something that needs an answer.
pub fn announce(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(id) = app.session_id.clone().filter(|_| !app.is_demo) else {
        return;
    };
    let backend = Arc::clone(backend);
    app.spawn(async move {
        let request = json!({ "cascadeId": id });
        let answer = backend.api("GetArtifactSnapshots", request).await.ok()?;
        Some(move |app: &mut AppState| {
            if app.session_id.as_ref() != Some(&id) {
                return;
            }
            for a in parse(&answer) {
                let state = &mut app.tools.artifacts;
                if state.waiting(&a) && state.announced.get(&a.uri) != Some(&a.updated) {
                    state.announced.insert(a.uri.clone(), a.updated.clone());
                    let text = format!(
                        "agy wrote {}. Type /artifact to read and answer it.",
                        a.name
                    );
                    app.turns.push(Turn::Notice(text));
                    app.render_dirty = true;
                }
            }
        })
    });
}

fn list(app: &mut AppState) {
    let state = &app.tools.artifacts;
    let mut panel = Panel::new(Tool::Artifacts, "Plans and other documents")
        .button("Enter read", super::ENTER)
        .button("Esc close", super::ESC);
    panel.empty =
        "agy has not written any in this conversation. Ask it for a plan to get one.".to_string();
    panel.rows = state
        .all
        .iter()
        .map(|a| {
            let title = if a.summary.is_empty() {
                a.name.clone()
            } else {
                format!("{}: {}", a.name, a.summary)
            };
            let row = Row::new(&a.uri, title).detail(time_ago(&a.updated));
            if state.waiting(a) {
                row.mark("●").tone(Tone::Warning)
            } else {
                row.mark(" ")
            }
        })
        .collect();
    app.show_panel(panel);
}

fn show(app: &mut AppState, uri: &str) {
    let state = &app.tools.artifacts;
    let Some(a) = state.all.iter().find(|a| a.uri == uri) else {
        return;
    };
    let comments = state.comments.get(uri).map_or(&[][..], Vec::as_slice);
    let mut panel = Panel::new(Tool::Artifact, a.name.clone());
    if comments.is_empty() {
        panel = panel.button("a approve", letter('a'));
    } else {
        let send = format!("s send {}", plural(comments.len(), "comment"));
        panel = panel
            .button(&send, letter('s'))
            .button("a approve", letter('a'));
    }
    let has_mermaid = a
        .content
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case("```mermaid"));
    panel = panel
        .button("c comment on line", letter('c'))
        .button("C on all", letter('C'));
    if has_mermaid {
        let lbl = if state.raw_mermaid {
            "m diagrams"
        } else {
            "m raw mermaid"
        };
        panel = panel.button(lbl, letter('m'));
    }
    panel = panel
        .button("e edit", letter('e'))
        .button("Esc back", super::ESC);
    for c in comments.iter().filter(|c| c.line.is_none()) {
        panel.rows.push(Row::note(format!("  » {}", c.text)));
    }
    let mut in_mermaid = false;
    let mut mermaid_buf: Vec<&str> = Vec::new();
    let mut row_id = 0usize;
    for line in a.content.lines() {
        let trimmed = line.trim();
        if !state.raw_mermaid && !in_mermaid && trimmed.eq_ignore_ascii_case("```mermaid") {
            in_mermaid = true;
            mermaid_buf.clear();
            continue;
        }
        if in_mermaid {
            if trimmed.starts_with("```") {
                in_mermaid = false;
                let diagram =
                    crate::markdown::mermaid::render_mermaid_ascii(&mermaid_buf.join("\n"));
                for dline in diagram {
                    panel
                        .rows
                        .push(Row::new(row_id.to_string(), dline).tone(Tone::Accent));
                    row_id += 1;
                }
                mermaid_buf.clear();
            } else {
                mermaid_buf.push(line);
            }
            continue;
        }
        let row = Row::new(row_id.to_string(), line);
        row_id += 1;
        panel.rows.push(if line.starts_with('#') {
            row.tone(Tone::Accent)
        } else {
            row
        });
        for c in comments {
            if c.line.as_deref() == Some(line) {
                let mut note = Row::note(format!("  » {}", c.text));
                note.tone = Tone::Warning;
                panel.rows.push(note);
            }
        }
    }
    if in_mermaid && !mermaid_buf.is_empty() {
        for dline in crate::markdown::mermaid::render_mermaid_ascii(&mermaid_buf.join("\n")) {
            panel
                .rows
                .push(Row::new(row_id.to_string(), dline).tone(Tone::Accent));
            row_id += 1;
        }
    }
    panel.empty = "This document is empty".to_string();
    app.tools.artifacts.shown = Some(uri.to_string());
    app.show_panel(panel);
}

fn plural(n: usize, word: &str) -> String {
    match n {
        1 => format!("1 {word}"),
        n => format!("{n} {word}s"),
    }
}

/// The same text agy itself sends to the model.
fn review(uri: &str, approved: bool, comments: &[Comment]) -> String {
    let mut out = format!("Comments on artifact URI: {uri}\n\n");
    out.push_str(if approved {
        "The user has approved this document."
    } else {
        "The user has requested changes to this document."
    });
    for c in comments {
        match &c.line {
            Some(line) => {
                out.push_str(&format!("\n\nSelection:\n>{line}\n\nComment: {:?}", c.text))
            }
            None => out.push_str(&format!("\n\nArtifact level comment: {:?}", c.text)),
        }
    }
    out
}

async fn answer(app: &mut AppState, backend: &Arc<dyn AcpBackend>, approved: bool) {
    let state = &mut app.tools.artifacts;
    let Some(a) = state
        .shown
        .take()
        .and_then(|uri| state.all.iter().find(|a| a.uri == uri).cloned())
    else {
        return;
    };
    let comments = state.comments.remove(&a.uri).unwrap_or_default();
    state.reviewed.insert(a.uri.clone(), a.updated.clone());
    app.close_panel();
    let text = review(&a.uri, approved, &comments);
    send_or_hold(app, backend, text.into()).await;
}

pub async fn handle_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    tool: Tool,
    key: KeyEvent,
    id: Option<&str>,
) -> bool {
    if tool == Tool::Artifacts {
        if let (KeyCode::Enter, Some(uri)) = (key.code, id) {
            show(app, uri);
            return true;
        }
        return false;
    }
    let Some(uri) = app.tools.artifacts.shown.clone() else {
        return false;
    };
    match key.code {
        KeyCode::Char('c') | KeyCode::Enter => {
            let line = app
                .panel
                .as_ref()
                .and_then(|p| p.current())
                .map(|r| r.text.clone());
            if let (Some(line), Some(p)) = (line, app.panel.as_mut()) {
                p.ask(&format!("line {line}"), "Comment on this line", "");
            }
        }
        KeyCode::Char('C') => {
            if let Some(p) = app.panel.as_mut() {
                p.ask("all", "Comment on the document", "");
            }
        }
        KeyCode::Char('a') => answer(app, backend, true).await,
        KeyCode::Char('s') => {
            if app.tools.artifacts.comments.contains_key(&uri) {
                answer(app, backend, false).await;
            } else {
                app.set_toast("Write a comment first, with c or C");
            }
        }
        KeyCode::Char('m') => {
            app.tools.artifacts.raw_mermaid = !app.tools.artifacts.raw_mermaid;
            show(app, &uri);
        }
        KeyCode::Char('e') => app.job = Some(Job::Edit(path_of_uri(&uri), None)),
        KeyCode::Esc | KeyCode::Char('q') => list(app),
        _ => return false,
    }
    true
}

pub fn commented(app: &mut AppState, purpose: &str, text: &str) {
    let Some(uri) = app.tools.artifacts.shown.clone() else {
        return;
    };
    if !text.trim().is_empty() {
        let line = purpose.strip_prefix("line ").map(str::to_string);
        let text = text.trim().to_string();
        let all = app.tools.artifacts.comments.entry(uri.clone()).or_default();
        all.push(Comment { line, text });
    }
    show(app, &uri);
}

/// The editor was closed: read the document again.
pub fn reread(app: &mut AppState) {
    let state = &mut app.tools.artifacts;
    if let Some(uri) = state
        .shown
        .clone()
        .filter(|_| app.panel.as_ref().is_some_and(|p| p.tool == Tool::Artifact))
        && let Some(a) = state.all.iter_mut().find(|a| a.uri == uri)
        && let Ok(text) = std::fs::read_to_string(path_of_uri(&uri))
    {
        a.content = text;
        show(app, &uri);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_review_like_agy() {
        let comments = [
            Comment {
                line: Some("2. beta".into()),
                text: "use gamma instead".into(),
            },
            Comment {
                line: None,
                text: "too vague".into(),
            },
        ];
        assert_eq!(
            review("file:///p.md", false, &comments),
            "Comments on artifact URI: file:///p.md\n\n\
             The user has requested changes to this document.\n\n\
             Selection:\n>2. beta\n\nComment: \"use gamma instead\"\n\n\
             Artifact level comment: \"too vague\""
        );
    }
}
