use std::sync::Arc;

use serde_json::Value;

use crate::acp::agy_api::AgyApi;
use anyhow::{Result, bail};
use async_trait::async_trait;

use crate::acp::protocol::{
    InitializeResult, PermissionDecision, PermissionRequest, PromptImage, PromptResult,
    QuestionAnswer, QuestionRequest, SessionStateInit, SessionSummary, SessionUpdate,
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
