//! Sending messages to agy, holding them while it works, and opening another conversation.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::acp::AcpBackend;
use crate::acp::protocol::PromptAttachment;
use crate::app::actions::restore_session_model;
use crate::app::commands::split_command;
use crate::app::editing;
use crate::app::image_store::save_session_prompt_images;
use crate::app::requests;
use crate::app::run_command::{new_session, report_error};
use crate::app::state::{ActiveModal, AppState, Confirm, Job, Turn, cap_shell_context};
use crate::app::tools::projects;
use crate::ui::clipboard::{ImageAttachment, MediaAttachment, MediaKind};

/// A message from the user that is not sent yet.
#[derive(Debug, Clone, Default)]
pub struct Prompt {
    pub text: String,
    pub images: Vec<ImageAttachment>,
    pub media: Vec<MediaAttachment>,
    /// Only for this message.
    pub model: Option<String>,
}

impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

/// A conversation to open instead of the one on screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    New,
    Session {
        id: String,
        cwd: String,
        title: String,
    },
    /// A new conversation in one of agy's projects.
    Project(Value),
}

impl AppState {
    /// Put messages that cannot be sent back into the editor, before what is there.
    pub fn give_back(&mut self, prompts: Vec<Prompt>) {
        if prompts.is_empty() {
            return;
        }
        let mut texts = Vec::new();
        let mut images = Vec::new();
        let mut media = Vec::new();
        for prompt in prompts {
            images.extend(prompt.images);
            media.extend(prompt.media);
            match prompt.model {
                Some(model) => texts.push(format!("/model {model} {}", prompt.text)),
                None if prompt.text.is_empty() => {}
                None => texts.push(prompt.text),
            }
        }
        if self.composer.has_text() {
            texts.push(self.composer.text());
        }
        images.append(&mut self.composer.images);
        media.append(&mut self.composer.media);
        self.composer.set_text(&texts.join("\n\n"));
        self.composer.images = images;
        self.composer.media = media;
        editing::move_to_end(&mut self.composer);
        self.sync_draft_images();
    }

    /// `text` starts with a command that agy knows.
    fn is_agy_command(&self, text: &str) -> bool {
        split_command(text)
            .is_some_and(|(name, _)| self.available_commands.iter().any(|c| c.name == name))
    }
}

/// Send a message, or hold it until agy is done.
pub async fn send_or_hold(app: &mut AppState, backend: &Arc<dyn AcpBackend>, prompt: Prompt) {
    if app.connecting {
        app.queued.push(prompt);
        app.set_toast("Starting agy… message queued");
        return;
    }
    let hold = !app.queued.is_empty()
        || prompt.model.is_some()
        || app.agy_settings.text("queuedMessages") == "queue";
    if app.streaming && hold {
        app.queued.push(prompt);
    } else {
        send(app, backend, prompt).await;
    }
}

pub async fn send(app: &mut AppState, backend: &Arc<dyn AcpBackend>, prompt: Prompt) {
    let Some(sid) = app.session_id.clone() else {
        // The message stays in the editor until agy is back
        app.give_back(vec![prompt]);
        app.job = Some(Job::Reconnect);
        return;
    };
    let mut switched_model = false;
    if let Some(model) = prompt
        .model
        .clone()
        .filter(|m| app.current_model_id.as_ref() != Some(m))
    {
        if let Err(e) = backend.set_model(&sid, &model).await {
            app.give_back(vec![prompt]);
            report_error(app, "Not sent", &e);
            return;
        }
        app.model_back = app.current_model_id.replace(model);
        switched_model = true;
    }
    // agy only sees a command at the very start
    let context = if app.is_agy_command(&prompt.text) {
        String::new()
    } else {
        std::mem::take(&mut app.shell_context)
    };
    let sent = format!("{context}{}", prompt.text);
    let mut attachments: Vec<PromptAttachment> = prompt
        .images
        .iter()
        .map(|img| PromptAttachment::Image {
            mime_type: img.mime_type.clone(),
            data_base64: img.data_base64.clone(),
        })
        .collect();
    for m in &prompt.media {
        let encoded = STANDARD.encode(&m.bytes);
        match m.kind {
            MediaKind::Image => attachments.push(PromptAttachment::Image {
                mime_type: m.mime_type.clone(),
                data_base64: encoded,
            }),
            MediaKind::Audio => attachments.push(PromptAttachment::Audio {
                mime_type: m.mime_type.clone(),
                data_base64: encoded,
            }),
            MediaKind::Video | MediaKind::Pdf => attachments.push(PromptAttachment::Resource {
                uri: m.uri.clone(),
                mime_type: m.mime_type.clone(),
                blob_base64: encoded,
            }),
        }
    }
    app.push_user_turn_with_attachments(
        prompt.text.clone(),
        prompt.images.clone(),
        prompt.media.clone(),
    );
    app.begin_prompt();
    if let Err(e) = backend
        .start_prompt_with_attachments(&sid, &sent, &attachments)
        .await
    {
        app.end_prompt();
        if matches!(app.turns.last(), Some(Turn::User { .. })) {
            app.turns.pop();
            app.prompt_count -= 1;
        }
        if switched_model {
            restore_model(app, backend).await;
        }
        app.shell_context = cap_shell_context(context + &app.shell_context);
        app.give_back(vec![prompt]);
        report_error(app, "Send failed", &e);
    } else {
        if !prompt.images.is_empty() {
            let dir = app.session_images_dir.clone();
            let prompt_idx = app.prompt_count;
            let imgs = prompt.images.clone();
            if app.ui_tx.is_some() && dir.is_some() {
                let sid = sid.clone();
                tokio::task::spawn_blocking(move || {
                    save_session_prompt_images(dir.as_deref(), &sid, prompt_idx, &imgs);
                });
            } else {
                save_session_prompt_images(dir.as_deref(), &sid, prompt_idx, &imgs);
            }
        }
        app.in_flight_prompts.push_back(prompt);
    }
}

/// agy may be done: go back to the user's model, and send what was held.
pub async fn send_queued(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    if app.connecting || app.streaming || app.agent_lost.is_some() {
        return;
    }
    restore_model(app, backend).await;
    if app.queued.is_empty() {
        return;
    }
    // Plain messages go together. A command only works alone, and so does another model.
    let alone = |p: &Prompt| p.model.is_some() || p.text.starts_with('/');
    let count = if alone(&app.queued[0]) {
        1
    } else {
        let plain = app.queued.iter().position(alone);
        plain.unwrap_or(app.queued.len())
    };
    let mut together = Prompt::default();
    let mut texts = Vec::new();
    for prompt in app.queued.drain(..count) {
        together.images.extend(prompt.images);
        together.media.extend(prompt.media);
        together.model = prompt.model;
        texts.push(prompt.text);
    }
    texts.retain(|t| !t.is_empty());
    together.text = texts.join("\n\n");
    send(app, backend, together).await;
}

async fn restore_model(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let (Some(model), Some(sid)) = (app.model_back.take(), app.session_id.clone()) else {
        return;
    };
    match backend.set_model(&sid, &model).await {
        Ok(()) => app.current_model_id = Some(model),
        Err(e) => report_error(app, "Still on the other model", &e),
    }
}

/// `/model <model> <message>`: the model and the message, if the text starts with a full model name.
pub fn split_model(app: &AppState, arg: &str) -> Option<(String, String)> {
    let names = app
        .models
        .iter()
        .flat_map(|m| [(&m.model_id, &m.model_id), (&m.name, &m.model_id)]);
    names
        .filter_map(|(name, id)| {
            let head = arg.get(..name.len())?;
            let rest = &arg[name.len()..];
            let matches = head.eq_ignore_ascii_case(name) && rest.starts_with(char::is_whitespace);
            (matches && !rest.trim().is_empty()).then(|| (name.len(), id, rest.trim()))
        })
        .max_by_key(|(len, ..)| *len)
        .map(|(_, id, rest)| (id.clone(), rest.to_string()))
}

/// Run a job, but ask first if it would stop agy.
pub fn job_or_ask(app: &mut AppState, job: Job) {
    if !app.streaming {
        app.job = Some(job);
        return;
    }
    app.ask(Confirm {
        title: "agy is still working".to_string(),
        lines: vec!["This stops it. What it did so far stays.".to_string()],
        action: "stop it and go on".to_string(),
        job: Some(job),
        text: None,
    });
}

pub async fn open_or_ask(app: &mut AppState, backend: &Arc<dyn AcpBackend>, open: Open) {
    if app.streaming {
        job_or_ask(app, Job::Open(open));
    } else {
        open_now(app, backend, open).await;
    }
}

pub async fn open_now(app: &mut AppState, backend: &Arc<dyn AcpBackend>, open: Open) {
    leave_session(app, backend).await;
    match open {
        Open::New => new_session(app, backend).await,
        Open::Project(project) => projects::start_in(app, backend, &project).await,
        Open::Session { id, cwd, title } => match backend.load_session(&id, &cwd).await {
            Ok(init) => {
                // The history follows as events; keep the resumed session's model & prompt cache.
                app.apply_session_init(init, true);
                restore_session_model(app, backend).await;
                app.session_title = title.clone();
                if Path::new(&cwd).is_dir() {
                    app.set_workspace(cwd);
                }
                app.modal = ActiveModal::None;
                app.set_toast(format!("Resumed: {title}"));
            }
            Err(e) => report_error(app, "Resume failed", &e),
        },
    }
}

/// Stop agy's work in the conversation on screen, so nothing goes on where nobody sees it.
pub async fn leave_session(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    let waiting = app.drop_requests(Some(&sid));
    requests::decline(backend, waiting).await;
    let held = std::mem::take(&mut app.queued);
    app.give_back(held);
    if app.streaming {
        let _ = backend.cancel(&sid).await;
        app.stop_working();
        restore_model(app, backend).await;
        let close = backend.close_session(&sid);
        let _ = tokio::time::timeout(Duration::from_secs(3), close).await;
        app.opened_sessions.remove(&sid);
    }
}
