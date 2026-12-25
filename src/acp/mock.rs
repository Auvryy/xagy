use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc};

use crate::acp::backend::{AcpBackend, BackendEvent};
use crate::acp::protocol::{
    AgentInfo, AvailableCommand, ConfigOption, ConfigOptionChoice, InitializeResult, ModeInfo,
    ModelInfo, ModelsState, ModesState, PermissionDecision, PermissionOption, PermissionRequest,
    PromptAttachment, PromptImage, PromptResult, QuestionAnswer, QuestionRequest, SessionStateInit,
    SessionSummary, SessionUpdate, TextChunk, TokenUsage, ToolCallData, ToolContentBlock,
    ToolLocation,
};

pub struct MockAcpBackend {
    event_tx: mpsc::UnboundedSender<BackendEvent>,
    cancelled: Arc<Mutex<bool>>,
    pub last_sent_images: Arc<Mutex<Vec<PromptImage>>>,
    pub last_sent_attachments: Arc<Mutex<Vec<PromptAttachment>>>,
    pub last_fork_message_id: Arc<Mutex<Option<String>>>,
    pub last_prompt: Arc<Mutex<String>>,
    pub answers: Arc<Mutex<Vec<QuestionAnswer>>>,
    /// What the local server answers, by method.
    pub api_answers: Mutex<HashMap<String, Value>>,
    pub api_calls: Mutex<Vec<(String, Value)>>,
}

impl MockAcpBackend {
    pub fn new(event_tx: mpsc::UnboundedSender<BackendEvent>) -> Self {
        Self {
            event_tx,
            cancelled: Arc::new(Mutex::new(false)),
            last_sent_images: Arc::new(Mutex::new(Vec::new())),
            last_sent_attachments: Arc::new(Mutex::new(Vec::new())),
            last_fork_message_id: Arc::new(Mutex::new(None)),
            last_prompt: Arc::default(),
            answers: Arc::default(),
            api_answers: Mutex::default(),
            api_calls: Mutex::default(),
        }
    }

    fn emit(&self, session_id: &str, update: SessionUpdate) {
        let _ = self.event_tx.send(BackendEvent::SessionUpdate {
            session_id: session_id.to_string(),
            update,
        });
    }

    pub fn seed_demo_conversation(&self, session_id: &str) {
        self.emit(
            session_id,
            SessionUpdate::AvailableCommandsUpdate {
                available_commands: vec![
                    AvailableCommand {
                        name: "plan".to_string(),
                        description: "Plan carefully before executing a task.".to_string(),
                    },
                    AvailableCommand {
                        name: "compact".to_string(),
                        description: "Summarize history to free up the context window.".to_string(),
                    },
                    AvailableCommand {
                        name: "goal".to_string(),
                        description: "Run until the specified goal is completely finished."
                            .to_string(),
                    },
                ],
            },
        );
        self.emit(
            session_id,
            SessionUpdate::SessionInfoUpdate {
                title: Some("Demo session".to_string()),
            },
        );
        self.emit(
            session_id,
            SessionUpdate::UserMessageChunk {
                content: TextChunk {
                    kind: Some("text".to_string()),
                    text: "Inspect `src/acp/stdio.rs` and add clean cancellation support."
                        .to_string(),
                },
            },
        );
        self.emit(
            session_id,
            SessionUpdate::AgentThoughtChunk {
                content: TextChunk {
                    kind: Some("text".to_string()),
                    text: "Reading the ACP stdio transport and checking how `session/cancel` \
                           is dispatched over JSON-RPC 2.0.\nWe should send a notification \
                           without blocking the UI event loop."
                        .to_string(),
                },
                message_id: Some("step-1".to_string()),
            },
        );
        self.emit(
            session_id,
            SessionUpdate::ToolCall(ToolCallData {
                tool_call_id: "demo_call_1".to_string(),
                name: Some("read_file".to_string()),
                args: Some(json!({ "Path": "src/acp/stdio.rs" })),
                status: Some("completed".to_string()),
                kind: Some("read".to_string()),
                title: Some("Read src/acp/stdio.rs".to_string()),
                locations: vec![ToolLocation {
                    path: "src/acp/stdio.rs".to_string(),
                    line: Some(1),
                }],
                raw_input: None,
                raw_output: Some(json!({ "lines": 180 })),
                content: vec![],
                meta: None,
            }),
        );
        self.emit(
            session_id,
            SessionUpdate::ToolCall(ToolCallData {
                tool_call_id: "demo_call_2".to_string(),
                name: Some("edit_file".to_string()),
                args: Some(json!({ "Path": "src/acp/stdio.rs" })),
                status: Some("completed".to_string()),
                kind: Some("edit".to_string()),
                title: Some("Edit src/acp/stdio.rs".to_string()),
                locations: vec![ToolLocation {
                    path: "src/acp/stdio.rs".to_string(),
                    line: Some(210),
                }],
                raw_input: None,
                raw_output: None,
                content: vec![ToolContentBlock::Diff {
                    path: "src/acp/stdio.rs".to_string(),
                    old_text: Some(
                        "async fn cancel(&self, _session_id: &str) -> Result<()> {\n    Ok(())\n}"
                            .to_string(),
                    ),
                    new_text: "async fn cancel(&self, session_id: &str) -> Result<()> {\n    \
                               self.send_raw(json!({\n        \"jsonrpc\": \"2.0\",\n        \
                               \"method\": \"session/cancel\",\n        \"params\": { \
                               \"sessionId\": session_id }\n    }))\n}"
                        .to_string(),
                }],
                meta: None,
            }),
        );
        self.emit(
            session_id,
            SessionUpdate::AgentMessageChunk {
                content: TextChunk {
                    kind: Some("text".to_string()),
                    text: "Implemented non-blocking `session/cancel` in `src/acp/stdio.rs`.\n\n\
                           ### What Changed\n\
                           - Dispatches `session/cancel` as a JSON-RPC notification.\n\
                           - Keeps the UI responsive while aborting in-flight turns.\n\n\
                           ```rust\n\
                           pub async fn cancel(&self, session_id: &str) -> anyhow::Result<()> {\n    \
                               self.send_raw(serde_json::json!({\n        \
                                   \"jsonrpc\": \"2.0\",\n        \
                                   \"method\": \"session/cancel\",\n        \
                                   \"params\": { \"sessionId\": session_id }\n    \
                               }))\n\
                           }\n\
                           ```\n\n\
                           Press `[Tab]` to toggle the sidebar, `[Enter]` or `[d]` on a file to \
                           open the Diff Inspector, and `[t]` to expand Thinking."
                        .to_string(),
                },
                message_id: Some("step-5".to_string()),
            },
        );
        self.emit(
            session_id,
            SessionUpdate::UsageUpdate {
                used: 18_420,
                size: 1_048_576,
            },
        );
    }
}

#[async_trait]
impl AcpBackend for MockAcpBackend {
    async fn initialize(&self) -> Result<InitializeResult> {
        Ok(InitializeResult {
            protocol_version: 1,
            agent_info: Some(AgentInfo {
                name: "xagy Demo ACP Server".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
            agent_capabilities: json!({
                "loadSession": true,
                "promptCapabilities": {
                    "image": true,
                    "audio": true,
                    "embeddedContext": true
                }
            }),
            auth_methods: vec![],
        })
    }

    async fn list_sessions(&self, cwd: &str) -> Result<Vec<SessionSummary>> {
        Ok(vec![
            SessionSummary {
                session_id: "demo-session-001".to_string(),
                cwd: cwd.to_string(),
                title: Some("Demo session".to_string()),
                updated_at: Some("2026-12-03T12:00:00Z".to_string()),
                meta: None,
            },
            SessionSummary {
                session_id: "demo-session-002".to_string(),
                cwd: cwd.to_string(),
                title: Some("Refactor Theme Contrast Clamping".to_string()),
                updated_at: Some("2026-12-02T18:30:00Z".to_string()),
                meta: None,
            },
        ])
    }

    async fn new_session(&self, _cwd: &str) -> Result<SessionStateInit> {
        Ok(SessionStateInit {
            session_id: "demo-session-001".to_string(),
            models: Some(ModelsState {
                current_model_id: Some("gemini-4-neon-high".to_string()),
                available_models: vec![
                    ModelInfo {
                        model_id: "gemini-4-neon-low".to_string(),
                        name: "Gemini 4 Neon (Low)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-neon-medium".to_string(),
                        name: "Gemini 4 Neon (Medium)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-neon-high".to_string(),
                        name: "Gemini 4 Neon (High)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-neon-xhigh".to_string(),
                        name: "Gemini 4 Neon (XHigh)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-carbon-low".to_string(),
                        name: "Gemini 4 Carbon (Low)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-carbon-medium".to_string(),
                        name: "Gemini 4 Carbon (Medium)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-carbon-high".to_string(),
                        name: "Gemini 4 Carbon (High)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-hydrogen-low".to_string(),
                        name: "Gemini 4 Hydrogen (Low)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-hydrogen-medium".to_string(),
                        name: "Gemini 4 Hydrogen (Medium)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-4-hydrogen-high".to_string(),
                        name: "Gemini 4 Hydrogen (High)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-pro-orchestrator-neon".to_string(),
                        name: "Orchestrator (Neon)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-pro-orchestrator".to_string(),
                        name: "Orchestrator (Carbon)".to_string(),
                    },
                    ModelInfo {
                        model_id: "gemini-pro-orchestrator-argon".to_string(),
                        name: "Orchestrator (Argon)".to_string(),
                    },
                    ModelInfo {
                        model_id: "claude-opus-5-5-low".to_string(),
                        name: "Claude Opus 5.5 (Low)".to_string(),
                    },
                    ModelInfo {
                        model_id: "claude-opus-5-5-medium".to_string(),
                        name: "Claude Opus 5.5 (Medium)".to_string(),
                    },
                    ModelInfo {
                        model_id: "claude-opus-5-5-high".to_string(),
                        name: "Claude Opus 5.5 (High)".to_string(),
                    },
                    ModelInfo {
                        model_id: "claude-sonnet-5-5-low".to_string(),
                        name: "Claude Sonnet 5.5 (Low)".to_string(),
                    },
                    ModelInfo {
                        model_id: "claude-sonnet-5-5-medium".to_string(),
                        name: "Claude Sonnet 5.5 (Medium)".to_string(),
                    },
                    ModelInfo {
                        model_id: "claude-sonnet-5-5-high".to_string(),
                        name: "Claude Sonnet 5.5 (High)".to_string(),
                    },
                ],
            }),
            modes: Some(ModesState {
                current_mode_id: Some("default".to_string()),
                available_modes: vec![
                    ModeInfo {
                        id: "default".to_string(),
                        name: "Default".to_string(),
                        description: Some("Ask before edits and commands.".to_string()),
                    },
                    ModeInfo {
                        id: "accept-edits".to_string(),
                        name: "Accept edits".to_string(),
                        description: Some(
                            "Approve workspace file edits automatically.".to_string(),
                        ),
                    },
                    ModeInfo {
                        id: "plan".to_string(),
                        name: "Plan".to_string(),
                        description: Some("Plan carefully before executing.".to_string()),
                    },
                ],
            }),
            config_options: vec![ConfigOption {
                id: "thought_level".to_string(),
                name: "Thinking Level".to_string(),
                category: Some("thought_level".to_string()),
                current_value: Some("high".to_string()),
                options: vec![
                    ConfigOptionChoice {
                        value: "low".to_string(),
                        name: "Low".to_string(),
                    },
                    ConfigOptionChoice {
                        value: "high".to_string(),
                        name: "High".to_string(),
                    },
                ],
            }],
        })
    }

    async fn load_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit> {
        let mut init = self.new_session(cwd).await?;
        init.session_id = session_id.to_string();
        self.seed_demo_conversation(session_id);
        Ok(init)
    }

    async fn api(&self, method: &str, request: Value) -> Result<Value> {
        self.api_calls
            .lock()
            .await
            .push((method.to_string(), request));
        match self.api_answers.lock().await.get(method) {
            Some(answer) => Ok(answer.clone()),
            None => bail!("not available in the demo"),
        }
    }

    async fn close_session(&self, _session_id: &str) -> Result<()> {
        Ok(())
    }

    async fn start_prompt(
        &self,
        session_id: &str,
        text: &str,
        images: &[PromptImage],
    ) -> Result<()> {
        let attachments: Vec<PromptAttachment> = images
            .iter()
            .map(|img| PromptAttachment::Image {
                mime_type: img.mime_type.clone(),
                data_base64: img.data_base64.clone(),
            })
            .collect();
        self.start_prompt_with_attachments(session_id, text, &attachments)
            .await
    }

    async fn start_prompt_with_attachments(
        &self,
        session_id: &str,
        text: &str,
        attachments: &[PromptAttachment],
    ) -> Result<()> {
        *self.cancelled.lock().await = false;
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
        *self.last_sent_images.lock().await = images.clone();
        *self.last_sent_attachments.lock().await = attachments.to_vec();
        *self.last_prompt.lock().await = text.to_string();
        let img_count = images.len();
        let media_count = attachments.len().saturating_sub(img_count);
        let tx = self.event_tx.clone();
        let sid = session_id.to_string();
        let prompt = text.to_string();
        let cancelled = Arc::clone(&self.cancelled);

        tokio::spawn(async move {
            let thoughts = [
                "Analyzing prompt structure and workspace context...\n",
                "Running quick verification command before preparing response.",
            ];
            for t in thoughts {
                if *cancelled.lock().await {
                    let _ = tx.send(BackendEvent::PromptFinished {
                        session_id: sid,
                        result: Ok(PromptResult {
                            stop_reason: Some("cancelled".to_string()),
                            usage: None,
                            meta: None,
                        }),
                    });
                    return;
                }
                let _ = tx.send(BackendEvent::SessionUpdate {
                    session_id: sid.clone(),
                    update: SessionUpdate::AgentThoughtChunk {
                        content: TextChunk {
                            kind: Some("text".to_string()),
                            text: t.to_string(),
                        },
                        message_id: None,
                    },
                });
                tokio::time::sleep(Duration::from_millis(60)).await;
            }

            // Emit a running shell command tool call, then complete it
            let _ = tx.send(BackendEvent::SessionUpdate {
                session_id: sid.clone(),
                update: SessionUpdate::ToolCall(ToolCallData {
                    tool_call_id: "demo_live_cmd".to_string(),
                    name: Some("run_command".to_string()),
                    args: Some(json!({ "CommandLine": "cargo test --quiet" })),
                    status: Some("in_progress".to_string()),
                    kind: Some("execute".to_string()),
                    title: Some("Run cargo test --quiet".to_string()),
                    ..Default::default()
                }),
            });
            tokio::time::sleep(Duration::from_millis(45)).await;
            let _ = tx.send(BackendEvent::SessionUpdate {
                session_id: sid.clone(),
                update: SessionUpdate::ToolCallUpdate(ToolCallData {
                    tool_call_id: "demo_live_cmd".to_string(),
                    status: Some("completed".to_string()),
                    content: vec![ToolContentBlock::Text {
                        text: "running 20 tests ... ok".to_string(),
                    }],
                    ..Default::default()
                }),
            });

            if prompt.to_lowercase().contains("permission") {
                let _ = tx.send(BackendEvent::PermissionRequested(PermissionRequest {
                    rpc_id: json!(999),
                    session_id: sid.clone(),
                    tool_call: Some(ToolCallData {
                        tool_call_id: "demo_perm_1".to_string(),
                        name: Some("run_command".to_string()),
                        args: Some(json!({ "CommandLine": "cargo test" })),
                        status: Some("in_progress".to_string()),
                        kind: Some("execute".to_string()),
                        title: Some("cargo test".to_string()),
                        ..Default::default()
                    }),
                    options: vec![
                        PermissionOption {
                            option_id: "allow_once".to_string(),
                            name: "Allow once".to_string(),
                            kind: "allow_once".to_string(),
                        },
                        PermissionOption {
                            option_id: "reject_once".to_string(),
                            name: "Reject".to_string(),
                            kind: "reject_once".to_string(),
                        },
                    ],
                    meta: None,
                }));
            }

            let img_note = match (img_count, media_count) {
                (0, 0) => String::new(),
                (i, 0) => format!(" (with {i} image attachment(s))"),
                (0, m) => format!(" (with {m} media attachment(s))"),
                (i, m) => format!(" (with {i} image + {m} media attachment(s))"),
            };
            let reply = format!(
                "Received your prompt{img_note}: **{}**\n\n```toml\n[theme]\nmode = \"dark\"\nglass = true\n```\n",
                prompt.trim()
            );
            for chunk in reply.as_bytes().chunks(18) {
                if *cancelled.lock().await {
                    break;
                }
                let s = String::from_utf8_lossy(chunk).to_string();
                let _ = tx.send(BackendEvent::SessionUpdate {
                    session_id: sid.clone(),
                    update: SessionUpdate::AgentMessageChunk {
                        content: TextChunk {
                            kind: Some("text".to_string()),
                            text: s,
                        },
                        message_id: Some("step-10".to_string()),
                    },
                });
                tokio::time::sleep(Duration::from_millis(25)).await;
            }

            let _ = tx.send(BackendEvent::SessionUpdate {
                session_id: sid.clone(),
                update: SessionUpdate::UsageUpdate {
                    used: 21_050,
                    size: 1_048_576,
                },
            });
            let stop_reason = if *cancelled.lock().await {
                "cancelled"
            } else {
                "end_turn"
            };
            let _ = tx.send(BackendEvent::PromptFinished {
                session_id: sid,
                result: Ok(PromptResult {
                    stop_reason: Some(stop_reason.to_string()),
                    usage: Some(TokenUsage {
                        input_tokens: 1200,
                        output_tokens: 64,
                        cached_read_tokens: 800,
                        cached_write_tokens: 0,
                        thought_tokens: 28,
                        total_tokens: 2092,
                    }),
                    meta: None,
                }),
            });
        });

        Ok(())
    }

    async fn cancel(&self, _session_id: &str) -> Result<()> {
        *self.cancelled.lock().await = true;
        Ok(())
    }

    async fn set_model(&self, _session_id: &str, _model_id: &str) -> Result<()> {
        Ok(())
    }

    async fn set_mode(&self, _session_id: &str, _mode_id: &str) -> Result<()> {
        Ok(())
    }

    async fn set_config_option(
        &self,
        _session_id: &str,
        _config_id: &str,
        _value: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn respond_permission(
        &self,
        _request: &PermissionRequest,
        _decision: PermissionDecision,
    ) -> Result<()> {
        Ok(())
    }

    async fn respond_question(
        &self,
        _request: &QuestionRequest,
        answer: QuestionAnswer,
    ) -> Result<()> {
        self.answers.lock().await.push(answer);
        Ok(())
    }

    async fn fork_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit> {
        self.fork_session_at(session_id, cwd, None).await
    }

    async fn fork_session_at(
        &self,
        session_id: &str,
        cwd: &str,
        message_id: Option<&str>,
    ) -> Result<SessionStateInit> {
        if message_id == Some("invalid") {
            bail!("fork point message \"invalid\" is not a message of this agent");
        }
        *self.last_fork_message_id.lock().await = message_id.map(str::to_string);
        let mut init = self.new_session(cwd).await?;
        init.session_id = format!("{session_id}-fork");
        Ok(init)
    }

    async fn resume_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit> {
        let mut init = self.new_session(cwd).await?;
        init.session_id = session_id.to_string();
        Ok(init)
    }
}
