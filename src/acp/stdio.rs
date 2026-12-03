use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::acp::backend::{AcpBackend, BackendEvent};
use crate::acp::protocol::{
    InitializeResult, PermissionDecision, PermissionRequest, PermissionRequestParams, PromptImage,
    PromptResult, SessionListResult, SessionStateInit, SessionSummary, SessionUpdateNotification,
};
use crate::config::BackendConfig;

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub struct StdioAcpBackend {
    writer_tx: mpsc::UnboundedSender<String>,
    pending: PendingMap,
    next_id: AtomicU64,
    event_tx: mpsc::UnboundedSender<BackendEvent>,
    _child: Arc<Mutex<Child>>,
}

impl StdioAcpBackend {
    pub async fn spawn(
        cfg: &BackendConfig,
        event_tx: mpsc::UnboundedSender<BackendEvent>,
    ) -> Result<Self> {
        let mut cmd = Command::new(&cfg.command);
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

        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn ACP backend `{}`", cfg.command))?;

        let stdin = child.stdin.take().context("missing ACP child stdin")?;
        let stdout = child.stdout.take().context("missing ACP child stdout")?;
        let stderr = child.stderr.take().context("missing ACP child stderr")?;

        let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<String>();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));

        // Writer task
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(line) = writer_rx.recv().await {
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
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty() {
                    let _ = stderr_tx.send(BackendEvent::StderrLine(trimmed));
                }
            }
        });

        // Stdout JSON-RPC reader task
        let pending_reader = Arc::clone(&pending);
        let ev_tx = event_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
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
                    // Server-to-client JSON-RPC request
                    if val["method"].as_str() == Some("session/request_permission")
                        && let Some(params) = val.get("params").cloned()
                        && let Ok(parsed) =
                            serde_json::from_value::<PermissionRequestParams>(params)
                    {
                        let _ = ev_tx.send(BackendEvent::PermissionRequested(PermissionRequest {
                            rpc_id: val["id"].clone(),
                            session_id: parsed.session_id,
                            tool_call: parsed.tool_call,
                            options: parsed.options,
                        }));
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
            for (_, tx) in map.drain() {
                let _ = tx.send(Err("ACP backend process disconnected".to_string()));
            }
            let _ = ev_tx.send(BackendEvent::Disconnected(
                "ACP backend process exited".to_string(),
            ));
        });

        Ok(Self {
            writer_tx,
            pending,
            next_id: AtomicU64::new(1),
            event_tx,
            _child: Arc::new(Mutex::new(child)),
        })
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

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

        let res = rx
            .await
            .map_err(|_| anyhow!("ACP response channel closed for {method}"))?;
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
                        "terminal": false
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
        let res = self.request("session/list", json!({ "cwd": cwd })).await?;
        let parsed: SessionListResult = serde_json::from_value(res)?;
        Ok(parsed.sessions)
    }

    async fn new_session(&self, cwd: &str) -> Result<SessionStateInit> {
        let res = self
            .request("session/new", json!({ "cwd": cwd, "mcpServers": [] }))
            .await?;
        Ok(serde_json::from_value(res)?)
    }

    async fn load_session(&self, session_id: &str, cwd: &str) -> Result<SessionStateInit> {
        let res = self
            .request(
                "session/load",
                json!({ "sessionId": session_id, "cwd": cwd, "mcpServers": [] }),
            )
            .await?;
        Ok(serde_json::from_value(res)?)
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
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

        let mut blocks: Vec<Value> = images
            .iter()
            .map(|img| {
                json!({
                    "type": "image",
                    "data": img.data_base64,
                    "mimeType": img.mime_type,
                })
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
}
