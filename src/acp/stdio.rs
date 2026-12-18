use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::acp::agy_api::{AgyApi, TOKEN_VARIABLE, new_token};
use crate::acp::backend::{AcpBackend, BackendEvent};
use crate::acp::protocol::{
    InitializeResult, PermissionDecision, PermissionRequest, PermissionRequestParams,
    PromptAttachment, PromptImage, PromptResult, QuestionAnswer, QuestionRequest,
    SessionListResult, SessionStateInit, SessionSummary, SessionUpdateNotification,
};
use crate::app::agy_data::resolve_command;
use crate::app::models::agy_settings_path;
use crate::config::BackendConfig;

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub struct StdioAcpBackend {
    writer_tx: mpsc::UnboundedSender<String>,
    pending: PendingMap,
    /// Set once the process is gone, so later requests fail instead of waiting forever.
    closed: Arc<AtomicBool>,
    extra_dirs: Mutex<Vec<String>>,
    unused: Mutex<HashSet<String>>,
    server: Option<Arc<AgyApi>>,
    next_id: AtomicU64,
    event_tx: mpsc::UnboundedSender<BackendEvent>,
    child: Mutex<Child>,
}

/// The next line, even if it is not valid text. None at the end.
async fn next_line(from: &mut (impl AsyncBufRead + Unpin)) -> Option<String> {
    let mut line = Vec::new();
    match from.read_until(b'\n', &mut line).await {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(String::from_utf8_lossy(&line).into_owned()),
    }
}

/// How long agy may take. Without a limit a hanging agy would freeze xagy.
fn time_limit(method: &str) -> Duration {
    Duration::from_secs(match method {
        "session/new" | "session/load" | "session/fork" | "session/resume" => 60,
        "authenticate" => 600,
        "initialize" => 60,
        _ => 15,
    })
}

impl StdioAcpBackend {
    pub async fn spawn(
        cfg: &BackendConfig,
        event_tx: mpsc::UnboundedSender<BackendEvent>,
    ) -> Result<Self> {
        let mut cmd = Command::new(resolve_command(&cfg.command));
        cmd.args(&cfg.args);
        if cfg.dangerously_skip_permissions
            && !cfg
                .args
                .iter()
                .any(|a| a == "--dangerously-skip-permissions")
        {
            cmd.arg("--dangerously-skip-permissions");
        }
        if cfg.sandbox && !cfg.args.iter().any(|a| a == "--sandbox") {
            cmd.arg("--sandbox");
        }

        let token = new_token()?;
        cmd.env(TOKEN_VARIABLE, &token);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        // Ctrl+C in a program that xagy opens must not reach agy
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP

        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn ACP backend `{}`", cfg.command))?;

        let folder = agy_settings_path().and_then(|p| Some(p.parent()?.join("log")));
        let server = child
            .id()
            .zip(folder)
            .map(|(pid, folder)| Arc::new(AgyApi::new(token, &cfg.args, folder, pid)));
        let stdin = child.stdin.take().context("missing ACP child stdin")?;
        let stdout = child.stdout.take().context("missing ACP child stdout")?;
        let stderr = child.stderr.take().context("missing ACP child stderr")?;

        let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<String>();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let closed = Arc::new(AtomicBool::new(false));

        // Writer task
        tokio::spawn(async move {
            let mut stdin = stdin;
            // An empty line asks to close stdin, which ends agy
            while let Some(line) = writer_rx.recv().await.filter(|l| !l.is_empty()) {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if stdin.write_all(b"\n").await.is_err() {
                    break;
                }
                if stdin.flush().await.is_err() {
                    break;
                }
            }
        });

        // Stderr reader task
        let stderr_tx = event_tx.clone();
        tokio::spawn(async move {
            let mut stderr = BufReader::new(stderr);
            while let Some(line) = next_line(&mut stderr).await {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty() {
                    let _ = stderr_tx.send(BackendEvent::StderrLine(trimmed));
                }
            }
        });

        // Stdout JSON-RPC reader task
        let pending_reader = Arc::clone(&pending);
        let closed_reader = Arc::clone(&closed);
        let reply_tx = writer_tx.clone();
        let ev_tx = event_tx.clone();
        tokio::spawn(async move {
            let mut stdout = BufReader::new(stdout);
            while let Some(line) = next_line(&mut stdout).await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };

                let has_method = val.get("method").and_then(Value::as_str).is_some();
                let has_id = val.get("id").is_some() && !val["id"].is_null();

                if has_method && has_id {
                    let params = val.get("params").cloned().unwrap_or(Value::Null);
                    let event = match val["method"].as_str() {
                        Some("session/request_permission") => {
                            serde_json::from_value::<PermissionRequestParams>(params)
                                .ok()
                                .map(|parsed| {
                                    BackendEvent::PermissionRequested(PermissionRequest {
                                        rpc_id: val["id"].clone(),
                                        session_id: parsed.session_id,
                                        tool_call: parsed.tool_call,
                                        options: parsed.options,
                                        meta: parsed.meta,
                                    })
                                })
                        }
                        Some("elicitation/create") => {
                            QuestionRequest::parse(val["id"].clone(), &params)
                                .map(BackendEvent::QuestionAsked)
                        }
                        _ => None,
                    };
                    if let Some(event) = event {
                        let _ = ev_tx.send(event);
                    } else {
                        // Answer anyway: agy would wait for a reply that never comes
                        let reply = json!({
                            "jsonrpc": "2.0",
                            "id": val["id"],
                            "error": { "code": -32601, "message": "Not supported by xagy" }
                        });
                        let _ = reply_tx.send(reply.to_string());
                    }
                    continue;
                }

                if has_method && !has_id {
                    // Notification
                    if val["method"].as_str() == Some("session/update")
                        && let Some(params) = val.get("params").cloned()
                        && let Ok(notif) =
                            serde_json::from_value::<SessionUpdateNotification>(params)
                    {
                        let _ = ev_tx.send(BackendEvent::SessionUpdate {
                            session_id: notif.session_id,
                            update: notif.update,
                        });
                    }
                    continue;
                }

                if has_id && let Some(id) = val.get("id").and_then(Value::as_u64) {
                    let tx = pending_reader.lock().await.remove(&id);
                    if let Some(tx) = tx {
                        if let Some(err) = val.get("error") {
                            let msg = err
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown JSON-RPC error")
                                .to_string();
                            let _ = tx.send(Err(msg));
                        } else {
                            let _ = tx.send(Ok(val.get("result").cloned().unwrap_or(Value::Null)));
                        }
                    }
                }
            }

            // Fail any remaining pending calls
            let mut map = pending_reader.lock().await;
            closed_reader.store(true, Ordering::SeqCst);
            for (_, tx) in map.drain() {
                let _ = tx.send(Err("agy is not running".to_string()));
            }
            let _ = ev_tx.send(BackendEvent::Disconnected("agy stopped".to_string()));
        });

        Ok(Self {
            writer_tx,
            pending,
            closed,
            extra_dirs: Mutex::new(Vec::new()),
            unused: Mutex::default(),
            server,
            next_id: AtomicU64::new(1),
            event_tx,
            child: Mutex::new(child),
        })
    }

    /// Register a request and get the channel its answer arrives on.
    async fn expect_response(&self) -> Result<(u64, oneshot::Receiver<Result<Value, String>>)> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let mut map = self.pending.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Err(anyhow!("agy is not running"));
        }
        map.insert(id, tx);
        Ok((id, rx))
    }

    async fn open_session(
        &self,
        method: &str,
        session_id: Option<&str>,
        cwd: &str,
    ) -> Result<SessionStateInit> {
        let mut params = json!({ "cwd": cwd, "mcpServers": [] });
        if let Some(id) = session_id {
            params["sessionId"] = json!(id);
        }
        let dirs = self.extra_dirs.lock().await.clone();
        if !dirs.is_empty() {
            params["additionalDirectories"] = json!(dirs);
        }
        let mut res = self.request(method, params).await?;
        // `session/resume` and `session/load` may leave the id out
        if let (Some(id), Some(obj)) = (session_id, res.as_object_mut()) {
            obj.entry("sessionId").or_insert_with(|| json!(id));
        }
        Ok(serde_json::from_value(res)?)
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let (id, rx) = self.expect_response().await?;

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let serialized = serde_json::to_string(&payload)?;
        if self.writer_tx.send(serialized).is_err() {
            self.pending.lock().await.remove(&id);
            return Err(anyhow!("failed to write to ACP stdin"));
        }

        let limit = time_limit(method);
        let Ok(res) = tokio::time::timeout(limit, rx).await else {
            self.pending.lock().await.remove(&id);
            return Err(anyhow!(
                "agy gave no answer for {} seconds. /reconnect restarts it",
                limit.as_secs()
            ));
        };
        let res = res.map_err(|_| anyhow!("agy stopped before it answered"))?;
        res.map_err(|e| anyhow!("{method} failed: {e}"))
    }

    fn send_raw(&self, payload: Value) -> Result<()> {
        let serialized = serde_json::to_string(&payload)?;
        self.writer_tx
            .send(serialized)
            .map_err(|_| anyhow!("failed to write to ACP stdin"))
    }
}

#[async_trait]
impl AcpBackend for StdioAcpBackend {
    async fn initialize(&self) -> Result<InitializeResult> {
        let res = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {
                        "fs": { "readTextFile": false, "writeTextFile": false },
                        "terminal": false,
                        "auth": { "terminal": true },
                        "elicitation": { "form": {} }
                    },
                    "clientInfo": {
                        "name": "xagy",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
            .await?;
        Ok(serde_json::from_value(res)?)
    }

    async fn list_sessions(&self, cwd: &str) -> Result<Vec<SessionSummary>> {
        let which = match cwd {
            "" => json!({}), // all
            cwd => json!({ "cwd": cwd }),
        };
        let res = self.request("session/list", which).await?;
        let parsed: SessionListResult = serde_json::from_value(res)?;
        Ok(parsed.sessions)
    }

    async fn new_session(&self, cwd: &str) -> Result<SessionStateInit> {
        let opened = self.open_session("session/new", None, cwd).await?;
        self.unused.lock().await.insert(opened.session_id.clone());
        Ok(opened)
    }

    async fn load_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit> {
        self.open_session("session/load", Some(session_id), cwd)
            .await
    }

    async fn take_unused_sessions(&self, keep: Option<&str>) -> Vec<String> {
        let mut unused = self.unused.lock().await;
        let taken: Vec<String> = unused
            .iter()
            .filter(|id| Some(id.as_str()) != keep)
            .cloned()
            .collect();
        unused.retain(|id| Some(id.as_str()) == keep);
        taken
    }

    async fn api(&self, method: &str, request: Value) -> Result<Value> {
        let server = self.server.as_ref().context("agy is not running")?;
        server.call(method, &request).await
    }

    fn local_server(&self) -> Option<Arc<AgyApi>> {
        self.server.clone()
    }

    async fn add_unused_session(&self, session_id: &str) {
        self.unused.lock().await.insert(session_id.to_string());
    }

    async fn close_session(&self, session_id: &str) -> Result<()> {
        let _ = self
            .request("session/close", json!({ "sessionId": session_id }))
            .await?;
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
        self.unused.lock().await.remove(session_id);
        let (id, rx) = self.expect_response().await?;

        let mut blocks: Vec<Value> = attachments
            .iter()
            .map(|att| match att {
                PromptAttachment::Image {
                    mime_type,
                    data_base64,
                } => json!({
                    "type": "image",
                    "data": data_base64,
                    "mimeType": mime_type,
                }),
                PromptAttachment::Audio {
                    mime_type,
                    data_base64,
                } => json!({
                    "type": "audio",
                    "data": data_base64,
                    "mimeType": mime_type,
                }),
                PromptAttachment::Resource {
                    uri,
                    mime_type,
                    blob_base64,
                } => json!({
                    "type": "resource",
                    "resource": {
                        "uri": uri,
                        "mimeType": mime_type,
                        "blob": blob_base64,
                    }
                }),
            })
            .collect();
        if !text.is_empty() || blocks.is_empty() {
            blocks.push(json!({ "type": "text", "text": text }));
        }

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": blocks
            }
        });
        let serialized = serde_json::to_string(&payload)?;
        if self.writer_tx.send(serialized).is_err() {
            self.pending.lock().await.remove(&id);
            return Err(anyhow!("failed to write prompt to ACP stdin"));
        }

        let ev_tx = self.event_tx.clone();
        let sid = session_id.to_string();
        tokio::spawn(async move {
            let outcome = match rx.await {
                Ok(Ok(val)) => serde_json::from_value::<PromptResult>(val)
                    .map_err(|e| format!("failed to parse prompt result: {e}")),
                Ok(Err(e)) => Err(e),
                Err(_) => Err("prompt response channel closed".to_string()),
            };
            let _ = ev_tx.send(BackendEvent::PromptFinished {
                session_id: sid,
                result: outcome,
            });
        });

        Ok(())
    }

    async fn cancel(&self, session_id: &str) -> Result<()> {
        self.send_raw(json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": { "sessionId": session_id }
        }))
    }

    async fn set_model(&self, session_id: &str, model_id: &str) -> Result<()> {
        let _ = self
            .request(
                "session/set_model",
                json!({ "sessionId": session_id, "modelId": model_id }),
            )
            .await?;
        Ok(())
    }

    async fn set_mode(&self, session_id: &str, mode_id: &str) -> Result<()> {
        let _ = self
            .request(
                "session/set_mode",
                json!({ "sessionId": session_id, "modeId": mode_id }),
            )
            .await?;
        Ok(())
    }

    async fn set_config_option(
        &self,
        session_id: &str,
        config_id: &str,
        value: &str,
    ) -> Result<()> {
        let _ = self
            .request(
                "session/set_config_option",
                json!({ "sessionId": session_id, "configId": config_id, "value": value }),
            )
            .await?;
        Ok(())
    }

    async fn respond_permission(
        &self,
        request: &PermissionRequest,
        decision: PermissionDecision,
    ) -> Result<()> {
        let outcome = match decision {
            PermissionDecision::Selected(option_id) => {
                json!({ "outcome": "selected", "optionId": option_id })
            }
            PermissionDecision::Cancelled => json!({ "outcome": "cancelled" }),
        };
        self.send_raw(json!({
            "jsonrpc": "2.0",
            "id": request.rpc_id,
            "result": { "outcome": outcome }
        }))
    }

    async fn respond_question(
        &self,
        request: &QuestionRequest,
        answer: QuestionAnswer,
    ) -> Result<()> {
        let result = match answer {
            QuestionAnswer::Accept(content) => json!({ "action": "accept", "content": content }),
            QuestionAnswer::Cancel => json!({ "action": "cancel" }),
        };
        self.send_raw(json!({ "jsonrpc": "2.0", "id": request.rpc_id, "result": result }))
    }

    async fn set_extra_dirs(&self, dirs: Vec<String>) {
        *self.extra_dirs.lock().await = dirs;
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
        let mut params = json!({ "sessionId": session_id, "cwd": cwd, "mcpServers": [] });
        let dirs = self.extra_dirs.lock().await.clone();
        if !dirs.is_empty() {
            params["additionalDirectories"] = json!(dirs);
        }
        if let Some(mid) = message_id.filter(|m| !m.is_empty()) {
            params["_meta"] = json!({
                "jetbrains": {
                    "air": {
                        "fork": {
                            "messageId": mid
                        }
                    }
                }
            });
        }
        let res = self.request("session/fork", params).await?;
        Ok(serde_json::from_value(res)?)
    }

    async fn shutdown(&self) {
        let _ = self.writer_tx.send(String::new());
        let mut child = self.child.lock().await;
        let pid = child.id();
        if tokio::time::timeout(Duration::from_secs(2), child.wait())
            .await
            .is_err()
        {
            let _ = child.start_kill();
        }
        // What agy started and did not stop itself
        #[cfg(unix)]
        if let Some(pid) = pid.and_then(|p| i32::try_from(p).ok()) {
            // SAFETY: only sends a signal, to the group that was made for agy.
            #[allow(unsafe_code)]
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
        }
        #[cfg(not(unix))]
        let _ = pid;
    }

    async fn resume_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit> {
        self.open_session("session/resume", Some(session_id), cwd)
            .await
    }

    async fn authenticate(&self, method_id: &str) -> Result<()> {
        self.request("authenticate", json!({ "methodId": method_id }))
            .await
            .map(drop)
    }

    async fn logout(&self) -> Result<()> {
        self.request("logout", json!({})).await.map(drop)
    }
}
