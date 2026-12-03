use anyhow::Result;
use async_trait::async_trait;

use crate::acp::protocol::{
    InitializeResult, PermissionDecision, PermissionRequest, PromptImage, PromptResult,
    SessionStateInit, SessionSummary, SessionUpdate,
};

#[derive(Debug, Clone)]
pub enum BackendEvent {
    SessionUpdate {
        session_id: String,
        update: SessionUpdate,
    },
    PermissionRequested(PermissionRequest),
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
}
