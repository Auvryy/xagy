//! Permission requests and questions from agy: what they show and which keys answer them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::acp::AcpBackend;
use crate::acp::protocol::{
    PermissionDecision, PermissionRequest, QuestionAnswer, ToolContentBlock,
};
use crate::app::actions::interrupt;
use crate::app::panel::Tone;
use crate::app::run_command::report_error;
use crate::app::send::send_or_hold;
use crate::app::state::{ActiveModal, AgentRequest, AppState, extract_command_line};
use crate::app::tools::permissions::{always_allow, rule_for};
use crate::app::vim::VimMode;
use crate::diff::{DiffDocument, DiffLineKind};

/// Keys pressed within this time before a request were meant for something else.
const JUST_TYPED: Duration = Duration::from_millis(1500);
const GUARD: Duration = Duration::from_millis(700);

/// Keeps keys that were not meant for a request away from it.
#[derive(Debug, Default)]
pub struct Guard {
    /// The last key, and whether it was typed into the prompt.
    pub last_key: Option<(Instant, bool)>,
    until: Option<Instant>,
}

impl Guard {
    /// A request opens.
    pub fn start(&mut self) {
        let recent = self.last_key.is_some_and(|(t, _)| t.elapsed() < JUST_TYPED);
        self.until = recent.then(|| Instant::now() + GUARD);
    }

    pub fn active(&self) -> bool {
        self.until.is_some_and(|t| Instant::now() < t)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Option(String),
    /// Allow it now and save this rule.
    Always(String),
}

/// The rows of the dialog.
pub fn choices(request: &PermissionRequest) -> Vec<(String, Choice)> {
    let mut rows: Vec<_> = request
        .options
        .iter()
        .map(|o| (o.name.clone(), Choice::Option(o.option_id.clone())))
        .collect();
    // Only if agy does not offer something like it
    let has_always = request.options.iter().any(|o| o.kind == "allow_always");
    if !has_always
        && allow_option(request).is_some()
        && let Some(rule) = rule_for(request)
    {
        rows.push((format!("Always allow {rule}"), Choice::Always(rule)));
    }
    rows
}

fn allow_option(request: &PermissionRequest) -> Option<&String> {
    let allow = |kind: &str| request.options.iter().find(|o| o.kind == kind);
    allow("allow_once")
        .or_else(|| allow("allow_always"))
        .or_else(|| request.options.iter().find(|o| o.kind.is_empty()))
        .map(|o| &o.option_id)
}

fn deny(request: &PermissionRequest) -> PermissionDecision {
    let deny = |kind: &str| request.options.iter().find(|o| o.kind == kind);
    deny("reject_once").map_or(PermissionDecision::Cancelled, |o| {
        PermissionDecision::Selected(o.option_id.clone())
    })
}

/// What agy wants to do, in full.
pub fn describe(request: &PermissionRequest) -> (String, Vec<(String, Tone)>) {
    let Some(call) = &request.tool_call else {
        return ("agy asks for permission".to_string(), Vec::new());
    };
    let name = call.name.as_deref().unwrap_or("a tool");
    let title = match call.kind.as_deref() {
        Some("execute") => "agy wants to run a command".to_string(),
        Some("edit") => "agy wants to change a file".to_string(),
        Some("delete") => "agy wants to delete a file".to_string(),
        Some("read") => "agy wants to read".to_string(),
        _ => format!("agy wants to use {name}"),
    };
    let mut lines: Vec<(String, Tone)> = Vec::new();
    if let Some(ar) = request.auto_review() {
        let line = if ar.escalated {
            match ar.reason {
                Some(reason) => (format!("Auto-review escalated: {reason}"), Tone::Warning),
                None => ("Escalated by auto-review".to_string(), Tone::Warning),
            }
        } else {
            (format!("Auto-review: {}", ar.decision), Tone::Dim)
        };
        lines.push(line);
    }
    let input = call.raw_input.as_ref().or(call.args.as_ref());
    if let Some(command) = extract_command_line(call).filter(|_| call.locations.is_empty()) {
        lines.extend(command.lines().map(|l| (l.to_string(), Tone::Normal)));
        if let Some(cwd) = input.and_then(|i| i["Cwd"].as_str().or(i["cwd"].as_str())) {
            lines.push((format!("in {cwd}"), Tone::Dim));
        }
        return (title, lines);
    }
    if call.locations.is_empty() {
        let text = call.title.as_deref().unwrap_or(name);
        lines.extend(text.lines().map(|l| (l.to_string(), Tone::Normal)));
        if let Some(input) = input.filter(|i| i.as_object().is_some_and(|o| !o.is_empty())) {
            let json = serde_json::to_string_pretty(input).unwrap_or_default();
            lines.extend(json.lines().map(|l| (l.to_string(), Tone::Dim)));
        }
    }
    for place in &call.locations {
        lines.push((place.path.clone(), Tone::Normal));
    }
    for block in &call.content {
        let ToolContentBlock::Diff {
            path,
            old_text,
            new_text,
        } = block
        else {
            continue;
        };
        if !call.locations.iter().any(|l| l.path == *path) {
            lines.push((path.clone(), Tone::Normal));
        }
        let old = old_text.as_deref().unwrap_or("");
        for line in DiffDocument::from_texts(path.clone(), old, new_text).unified {
            let (mark, tone) = match line.kind {
                DiffLineKind::Add => ("+", Tone::Good),
                DiffLineKind::Delete => ("-", Tone::Bad),
                DiffLineKind::Context => (" ", Tone::Dim),
                DiffLineKind::HunkHeader => ("", Tone::Dim),
            };
            lines.push((format!("{mark}{}", line.text), tone));
        }
    }
    (title, lines)
}

/// A key while a request is open.
pub async fn handle_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if ctrl && key.code == KeyCode::Char('c') {
        // Turns the request down and stops agy, so nobody is stuck here
        turn_down(app, backend).await;
        if app.streaming {
            interrupt(app, backend).await;
        }
        return;
    }
    if app.request_guard.active() {
        // Still typing: the text goes where it was meant to go
        let typing = app.request_guard.last_key.is_some_and(|(_, typed)| typed);
        if typing {
            let inserts = !app.config.ui.vim_mode || app.composer.vim.mode == VimMode::Insert;
            match key.code {
                KeyCode::Char(c) if inserts && !ctrl && !alt => app.composer.insert_char(c),
                KeyCode::Backspace if inserts && !ctrl && !alt => app.composer.backspace(),
                _ => {}
            }
            app.request_guard.last_key = Some((Instant::now(), true));
            app.request_guard.start();
        }
        return;
    }
    match app.modal {
        ActiveModal::PermissionPrompt => permission_key(app, backend, key, ctrl || alt).await,
        _ => question_key(app, backend, key).await,
    }
}

async fn turn_down(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    if let Some(request) = app.pending_permission.clone() {
        answer(app, backend, &request, PermissionDecision::Cancelled).await;
    } else if let Some(q) = &app.question {
        let request = q.request.clone();
        let _ = backend
            .respond_question(&request, QuestionAnswer::Cancel)
            .await;
        app.request_answered();
    }
}

async fn answer(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    request: &PermissionRequest,
    decision: PermissionDecision,
) {
    if let Err(e) = backend.respond_permission(request, decision).await {
        report_error(app, "Answer failed", &e);
    }
    app.request_answered();
}

async fn permission_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
    with_modifier: bool,
) {
    let Some(request) = app.pending_permission.clone() else {
        app.modal = app.modal_behind;
        return;
    };
    if app.permission_amending {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc | KeyCode::Tab => {
                app.permission_amending = false;
            }
            KeyCode::Enter if shift || alt => {
                app.permission_amend_text.push('\n');
            }
            KeyCode::Enter if !with_modifier => {
                let feedback = app.permission_amend_text.trim().to_string();
                answer(app, backend, &request, deny(&request)).await;
                if !feedback.is_empty() {
                    let msg = format!("Rejected tool call with feedback:\n{feedback}");
                    send_or_hold(app, backend, msg.into()).await;
                }
            }
            KeyCode::Backspace if !with_modifier => {
                app.permission_amend_text.pop();
            }
            KeyCode::Char(c) if !with_modifier => {
                app.permission_amend_text.push(c);
            }
            _ => {}
        }
        return;
    }
    let rows = choices(&request);
    let last = rows.len().saturating_sub(1);
    let plain = !with_modifier && !key.modifiers.contains(KeyModifiers::SHIFT);
    let page = app.request_page.max(2) - 1;
    let chosen = match key.code {
        KeyCode::PageUp => {
            app.request_scroll = app.request_scroll.saturating_sub(page);
            None
        }
        KeyCode::PageDown => {
            app.request_scroll = app.request_scroll.saturating_add(page);
            None
        }
        // Other shortcuts, such as Ctrl+Y, are not an answer
        _ if with_modifier => None,
        KeyCode::Tab => {
            app.permission_amending = true;
            None
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.picker_selected = app.picker_selected.saturating_sub(1);
            None
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.picker_selected = (app.picker_selected + 1).min(last);
            None
        }
        KeyCode::Esc | KeyCode::Char('n') => {
            answer(app, backend, &request, deny(&request)).await;
            return;
        }
        KeyCode::Char('y') => allow_option(&request).map(|id| Choice::Option(id.clone())),
        KeyCode::Enter if plain => rows.get(app.picker_selected).map(|r| r.1.clone()),
        KeyCode::Char(d @ '1'..='9') => rows.get(d as usize - '1' as usize).map(|r| r.1.clone()),
        _ => None,
    };
    match chosen {
        Some(Choice::Option(id)) => {
            answer(app, backend, &request, PermissionDecision::Selected(id)).await;
        }
        Some(Choice::Always(rule)) => {
            always_allow(app, backend, &rule).await;
            if let Some(id) = allow_option(&request) {
                let decision = PermissionDecision::Selected(id.clone());
                answer(app, backend, &request, decision).await;
            }
        }
        None => {}
    }
}

async fn question_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let Some(question) = app.question.as_mut() else {
        app.modal = app.modal_behind;
        return;
    };
    if let Some(answer) = question.handle_key(key) {
        let request = question.request.clone();
        if let Err(e) = backend.respond_question(&request, answer).await {
            report_error(app, "Answer failed", &e);
        }
        app.request_answered();
    }
}

/// Tell agy that nobody will answer these.
pub async fn decline(backend: &Arc<dyn AcpBackend>, requests: Vec<AgentRequest>) {
    for request in requests {
        let _ = match request {
            AgentRequest::Permission(r) => {
                backend
                    .respond_permission(&r, PermissionDecision::Cancelled)
                    .await
            }
            AgentRequest::Question(r) => backend.respond_question(&r, QuestionAnswer::Cancel).await,
        };
    }
}
