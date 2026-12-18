use std::sync::Arc;

use serde_json::Value;

use crate::acp::agy_api::AgyApi;
use anyhow::{Result, bail};
use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::acp::protocol::{
    InitializeResult, PermissionDecision, PermissionRequest, PromptAttachment, PromptImage,
    PromptResult, QuestionAnswer, QuestionRequest, SessionStateInit, SessionSummary, SessionUpdate,
};

#[derive(Debug, Clone)]
pub enum BackendEvent {
    SessionUpdate {
        session_id: String,
        update: SessionUpdate,
    },
    PermissionRequested(PermissionRequest),
    QuestionAsked(QuestionRequest),
    PromptFinished {
        session_id: String,
        result: Result<PromptResult, String>,
    },
    StderrLine(String),
    Disconnected(String),
}

/// Decoupled Agent Client Protocol (ACP) backend trait.
/// Any ACP-compatible agent (such as `agy acp` or third-party stdio agents) can implement this.
#[async_trait]
pub trait AcpBackend: Send + Sync {
    async fn initialize(&self) -> Result<InitializeResult>;

    async fn list_sessions(&self, cwd: &str) -> Result<Vec<SessionSummary>>;

    async fn new_session(&self, cwd: &str) -> Result<SessionStateInit>;

    async fn load_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit>;

    async fn close_session(&self, session_id: &str) -> Result<()>;

    /// Call a method of agy's local server.
    async fn api(&self, _method: &str, _request: Value) -> Result<Value> {
        bail!("this agent cannot do that")
    }

    /// agy's local server itself, for answers that come in parts.
    fn local_server(&self) -> Option<Arc<AgyApi>> {
        None
    }

    /// Treat a session that was made in another way like one from `new_session`.
    async fn add_unused_session(&self, _session_id: &str) {}

    /// Sessions this connection created and never sent a prompt to, except `keep`. agy keeps them
    /// on disk although they are empty. Each one is returned once.
    async fn take_unused_sessions(&self, _keep: Option<&str>) -> Vec<String> {
        Vec::new()
    }

    async fn start_prompt(
        &self,
        session_id: &str,
        text: &str,
        images: &[PromptImage],
    ) -> Result<()>;

    /// Send a prompt that may also carry audio or embedded media/PDF resources.
    async fn start_prompt_with_attachments(
        &self,
        session_id: &str,
        text: &str,
        attachments: &[PromptAttachment],
    ) -> Result<()> {
        let images: Vec<PromptImage> = attachments
            .iter()
            .filter_map(|a| match a {
                PromptAttachment::Image {
                    mime_type,
                    data_base64,
                } => Some(PromptImage {
                    mime_type: mime_type.clone(),
                    data_base64: data_base64.clone(),
                }),
                _ => None,
            })
            .collect();
        self.start_prompt(session_id, text, &images).await
    }

    async fn cancel(&self, session_id: &str) -> Result<()>;

    async fn set_model(&self, session_id: &str, model_id: &str) -> Result<()>;

    async fn set_mode(&self, session_id: &str, mode_id: &str) -> Result<()>;

    async fn set_config_option(&self, session_id: &str, config_id: &str, value: &str)
    -> Result<()>;

    async fn respond_permission(
        &self,
        request: &PermissionRequest,
        decision: PermissionDecision,
    ) -> Result<()>;

    async fn respond_question(
        &self,
        _request: &QuestionRequest,
        _answer: QuestionAnswer,
    ) -> Result<()> {
        bail!("this agent does not ask questions")
    }

    /// Extra workspace folders, sent with every session that is opened afterwards.
    async fn set_extra_dirs(&self, _dirs: Vec<String>) {}

    /// Copy a conversation into a new session.
    async fn fork_session(&self, _session_id: &str, _cwd: &str) -> Result<SessionStateInit> {
        bail!("this agent cannot fork conversations")
    }

    /// Copy a conversation into a new session, optionally branching after a specific agent `message_id`.
    async fn fork_session_at(
        &self,
        session_id: &str,
        cwd: &str,
        message_id: Option<&str>,
    ) -> Result<SessionStateInit> {
        match message_id.filter(|m| !m.is_empty()) {
            None => self.fork_session(session_id, cwd).await,
            Some(_) => bail!("this agent cannot fork at an earlier turn"),
        }
    }

    /// Reopen a session without replaying its history.
    async fn resume_session(&self, _session_id: &str, _cwd: &str) -> Result<SessionStateInit> {
        bail!("this agent cannot resume conversations")
    }

    /// End the agent, and give it time to clean up.
    async fn shutdown(&self) {}

    async fn authenticate(&self, _method_id: &str) -> Result<()> {
        bail!("this agent has no sign-in")
    }

    async fn logout(&self) -> Result<()> {
        bail!("this agent has no sign-out")
    }
}

/// Placeholder backend used while `agy` is still starting up in the background.
/// Retains `_event_tx` so `backend_rx.recv()` stays pending instead of busy-looping.
pub struct PendingAcpBackend {
    _event_tx: mpsc::UnboundedSender<BackendEvent>,
}

impl PendingAcpBackend {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<BackendEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { _event_tx: tx }, rx)
    }
}

#[async_trait]
impl AcpBackend for PendingAcpBackend {
    async fn initialize(&self) -> Result<InitializeResult> {
        bail!("Starting agy… one moment")
    }

    async fn list_sessions(&self, _cwd: &str) -> Result<Vec<SessionSummary>> {
        bail!("Starting agy… one moment")
    }

    async fn new_session(&self, _cwd: &str) -> Result<SessionStateInit> {
        bail!("Starting agy… one moment")
    }

    async fn load_session(&self, _session_id: &str, _cwd: &str) -> Result<SessionStateInit> {
        bail!("Starting agy… one moment")
    }

    async fn close_session(&self, _session_id: &str) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn start_prompt(
        &self,
        _session_id: &str,
        _text: &str,
        _images: &[PromptImage],
    ) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn start_prompt_with_attachments(
        &self,
        _session_id: &str,
        _text: &str,
        _attachments: &[PromptAttachment],
    ) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn fork_session_at(
        &self,
        _session_id: &str,
        _cwd: &str,
        _message_id: Option<&str>,
    ) -> Result<SessionStateInit> {
        bail!("Starting agy… one moment")
    }

    async fn cancel(&self, _session_id: &str) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn set_model(&self, _session_id: &str, _model_id: &str) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn set_mode(&self, _session_id: &str, _mode_id: &str) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn set_config_option(
        &self,
        _session_id: &str,
        _config_id: &str,
        _value: &str,
    ) -> Result<()> {
        bail!("Starting agy… one moment")
    }

    async fn respond_permission(
        &self,
        _request: &PermissionRequest,
        _decision: PermissionDecision,
    ) -> Result<()> {
        bail!("Starting agy… one moment")
    }
}
