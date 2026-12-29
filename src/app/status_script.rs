//! The user's own commands for the top line and the window title. They get what xagy knows as
//! JSON, with the field names agy uses, and print a line.

use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::app::agy_data::strip_ansi;
use crate::app::state::AppState;

const PAUSE: Duration = Duration::from_millis(300);
const LIMIT: Duration = Duration::from_secs(5);
/// Failures in a row after which a command is not run anymore.
const MAX_FAILURES: u32 = 30;

#[derive(Default)]
pub struct Script {
    /// The line it printed last.
    pub text: String,
    running: bool,
    started: Option<Instant>,
    /// Command and JSON of the last run.
    last: Option<(String, String)>,
    failures: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    StatusLine,
    Title,
}

impl Place {
    /// The command for it. Without one of xagy's own, the one set for agy.
    pub fn command(self, app: &AppState) -> String {
        let (own, key) = match self {
            Self::StatusLine => (&app.config.ui.status_command, "statusLine"),
            Self::Title => (&app.config.ui.title_command, "title"),
        };
        if !own.trim().is_empty() {
            return own.clone();
        }
        let agys = app.agy_settings.get(key);
        agys["command"].as_str().unwrap_or_default().to_string()
    }

    pub fn script(self, app: &mut AppState) -> &mut Script {
        match self {
            Self::StatusLine => &mut app.status_script,
            Self::Title => &mut app.title_script,
        }
    }

    fn used(self, app: &AppState) -> bool {
        let ids = match self {
            Self::StatusLine => &app.config.ui.status_line,
            Self::Title => &app.config.ui.window_title,
        };
        ids.iter().any(|id| id == "script")
    }
}

/// What the commands get on stdin.
pub(crate) fn facts(app: &AppState) -> Value {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (used, size) = (app.context_used, app.context_size);
    let percent = crate::app::status::context_used_percent(used, size);
    let effort = app
        .config_options
        .iter()
        .find(|o| o.id == "thought_level" || o.category.as_deref() == Some("thought_level"))
        .and_then(|o| o.current_value.clone());
    let display_name = app.current_model_label();
    let model_id = app
        .current_model_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .unwrap_or(&display_name);
    let planner_label = crate::app::status::planner_label(app);
    let mut model_obj = json!({
        "id": model_id,
        "display_name": display_name,
    });
    if let Some(eff) = effort {
        model_obj["effort"] = json!(eff);
    }
    if app
        .current_model_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
        && let Some(usage) = &app.usage_data
        && let Some(bucket_id) =
            usage.tightest_bucket_id_from(Some(&display_name), planner_label.as_deref(), now_secs)
    {
        model_obj["quota_bucket"] = json!(bucket_id);
    }
    let has_running_tool = app.tool_calls.iter().any(|t| {
        matches!(
            t.status,
            crate::app::state::ToolStatus::Pending | crate::app::state::ToolStatus::InProgress
        )
    });
    let agent_state = if app.connecting {
        "initializing"
    } else if app.needs_answer() {
        "reviewing"
    } else if app.streaming && has_running_tool {
        "tool_use"
    } else if app.streaming {
        "working"
    } else if app.unseen_turn_error.is_some() {
        "error"
    } else {
        "idle"
    };
    let sandbox_enabled =
        app.config.backend.sandbox || app.agy_settings.is_on("enableTerminalSandbox");
    let mut facts = json!({
        "product": "xagy",
        "version": env!("CARGO_PKG_VERSION"),
        "cwd": app.cwd,
        "workspace": { "current_dir": app.cwd, "project_dir": app.cwd },
        "session_id": app.session_id,
        "conversation_id": app.session_id,
        "conversation_title": app.session_title,
        "model": model_obj,
        "context_window": {
            "total_input_tokens": app.total_input_tokens,
            "total_output_tokens": app.total_output_tokens,
            "total_cached_read_tokens": app.total_cached_read_tokens,
            "total_thought_tokens": app.total_thought_tokens,
            "context_window_size": size,
            "used_percentage": percent,
            "remaining_percentage": (100.0 - percent).max(0.0),
        },
        "agent_state": agent_state,
        "cycle_mode": app.current_mode_id,
        "pending_input_count": app.queued.len(),
        "tool_confirmation_pending": app.needs_answer(),
        "task_count": app.running_tasks(),
        "terminal_width": app.screen.area.width,
        "sandbox": { "enabled": sandbox_enabled },
    });
    if size > 0 {
        facts["exceeds_200k_tokens"] = json!(used > 200_000);
    }
    let artifact_count = app.tools.artifacts.count();
    if artifact_count > 0 {
        facts["artifact_count"] = json!(artifact_count);
    }
    if let Some(vcs) = crate::app::status::vcs_kind(std::path::Path::new(&app.cwd)) {
        facts["vcs"] = json!({ "type": vcs });
    }
    if !app.tracked_agents.is_empty() {
        let subagents: Vec<Value> = app
            .tracked_agents
            .iter()
            .map(|a| {
                let st = match a.status {
                    crate::app::state::AgentStatus::Running => "running",
                    crate::app::state::AgentStatus::Waiting => "waiting",
                    crate::app::state::AgentStatus::Done => "completed",
                    crate::app::state::AgentStatus::Failed => "failed",
                };
                json!({
                    "name": a.name,
                    "role": a.kind.tag(),
                    "status": st,
                })
            })
            .collect();
        facts["subagents"] = Value::Array(subagents);
    }
    if let Some(usage) = &app.usage_data {
        let mut quota_map = serde_json::Map::new();
        for g in &usage.groups {
            for b in &g.buckets {
                if b.id.is_empty() {
                    continue;
                }
                let mut entry = serde_json::Map::new();
                if let Some(frac) = b.remaining_fraction {
                    entry.insert("remaining_fraction".to_string(), json!(frac));
                }
                if let Some(amt) = b.remaining_amount {
                    entry.insert("remaining_amount".to_string(), json!(amt));
                }
                if !b.reset_time.is_empty() {
                    entry.insert("reset_time".to_string(), json!(b.reset_time));
                    if let Some(secs) =
                        crate::app::agy_data::reset_in_seconds_from(&b.reset_time, now_secs)
                    {
                        entry.insert("reset_in_seconds".to_string(), json!(secs));
                    }
                }
                if b.disabled {
                    entry.insert("disabled".to_string(), json!(true));
                }
                quota_map.insert(b.id.clone(), Value::Object(entry));
            }
        }
        facts["quota"] = Value::Object(quota_map);
    }
    if app.config.ui.vim_mode {
        facts["vim"] = json!({ "mode": app.composer.vim.mode.label() });
    }
    facts
}

/// Run the commands whose input has changed. Called whenever the screen is drawn.
pub fn refresh(app: &mut AppState) {
    if app.ui_tx.is_none() || app.is_demo {
        return;
    }
    for place in [Place::StatusLine, Place::Title] {
        if place.used(app) {
            run(app, place);
        }
    }
}

fn run(app: &mut AppState, place: Place) {
    let command = place.command(app);
    let input = facts(app).to_string();
    let cwd = app.cwd.clone();
    let script = place.script(app);
    let now = Some((command, input));
    if script.last.as_ref().map(|l| &l.0) != now.as_ref().map(|n| &n.0) {
        *script = Script::default(); // another command
    }
    let wait = script
        .started
        .map_or(Duration::ZERO, |t| PAUSE.saturating_sub(t.elapsed()));
    if script.running || script.last == now || script.failures >= MAX_FAILURES {
        return;
    }
    let Some((command, input)) = now.clone() else {
        return;
    };
    if command.trim().is_empty() {
        return;
    }
    script.running = true;
    script.last = now;
    app.spawn(async move {
        tokio::time::sleep(wait).await;
        let result = tokio::time::timeout(LIMIT, output(&command, &input, &cwd)).await;
        let result = result.unwrap_or_else(|_| Err("it took longer than 5 seconds".to_string()));
        Some(move |app: &mut AppState| finished(app, place, &command, result))
    });
}

#[cfg(windows)]
fn shell(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("cmd");
    c.raw_arg(format!("/S /C \"{command}\""));
    c
}

#[cfg(not(windows))]
fn shell(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("sh");
    c.args(["-c", command]).process_group(0);
    c
}

async fn output(command: &str, input: &str, cwd: &str) -> Result<String, String> {
    let mut child = shell(command)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        // A command does not have to read it
        let _ = stdin.write_all(input.as_bytes()).await;
    }
    let out = child.wait_with_output().await.map_err(|e| e.to_string())?;
    let first = |bytes: &[u8]| {
        let text = strip_ansi(&String::from_utf8_lossy(bytes));
        let line = text.lines().find(|l| !l.trim().is_empty());
        line.unwrap_or_default().trim().to_string()
    };
    if out.status.success() {
        return Ok(first(&out.stdout));
    }
    Err(match first(&out.stderr) {
        e if e.is_empty() => out.status.to_string(),
        e => e,
    })
}

fn finished(app: &mut AppState, place: Place, command: &str, result: Result<String, String>) {
    let script = place.script(app);
    if script.last.as_ref().is_none_or(|l| l.0 != command) {
        return; // changed in the meantime
    }
    script.running = false;
    script.started = Some(Instant::now());
    match result {
        Ok(text) => {
            script.text = text;
            script.failures = 0;
        }
        Err(e) => {
            script.text.clear();
            script.failures += 1;
            if script.failures == 1 {
                let name = match place {
                    Place::StatusLine => "/statusline",
                    Place::Title => "/title",
                };
                app.set_toast(format!("The command of {name} failed: {e}"));
            }
        }
    }
    app.render_dirty = true;
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_command_gets_json_and_prints_a_line() {
        let run = |command: &'static str| output(command, r#"{"a":"b"}"#, "/");
        assert_eq!(run("cat").await, Ok(r#"{"a":"b"}"#.to_string()));
        assert_eq!(
            run(r"printf '\n\033[31mred\033[0m\nmore\n'").await,
            Ok("red".to_string())
        );
        assert_eq!(run("true").await, Ok(String::new()));
        assert_eq!(run("echo no >&2; exit 3").await, Err("no".to_string()));
    }

    #[test]
    fn facts_include_quota_bucket_reset_in_seconds_exceeds_200k_and_agent_state() {
        use crate::acp::protocol::ModelInfo;
        use crate::app::agy_data::{QuotaBucket, QuotaGroup, UsageData};

        let mut app = AppState::new(crate::config::Config::default(), "/tmp".to_string());
        app.models = vec![
            ModelInfo {
                model_id: "gemini-4-neon-high".to_string(),
                name: "Gemini 4 Neon (High)".to_string(),
            },
            ModelInfo {
                model_id: "custom-local".to_string(),
                name: "Local Custom".to_string(),
            },
        ];
        app.current_model_id = Some("gemini-4-neon-high".to_string());
        app.context_used = 250_000;
        app.context_size = 1_000_000;
        app.unseen_turn_error = Some("oops".to_string());
        app.usage_data = Some(UsageData {
            description: "Quota".to_string(),
            groups: vec![QuotaGroup {
                name: "Gemini Models".to_string(),
                description: "Gemini 4 Neon".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "gemini-disabled".to_string(),
                        name: "Disabled".to_string(),
                        description: String::new(),
                        window: "5h".to_string(),
                        remaining_fraction: Some(0.01),
                        remaining_amount: None,
                        reset_time: "2099-01-01T00:00:00Z".to_string(),
                        disabled: true,
                    },
                    QuotaBucket {
                        id: "gemini-5h".to_string(),
                        name: "5h".to_string(),
                        description: String::new(),
                        window: "5h".to_string(),
                        remaining_fraction: Some(0.30),
                        remaining_amount: None,
                        reset_time: "2099-01-01T00:00:00Z".to_string(),
                        disabled: false,
                    },
                ],
            }],
        });

        let payload = facts(&app);
        assert_eq!(payload["model"]["quota_bucket"], "gemini-5h");
        assert_eq!(payload["agent_state"], "error");
        assert_eq!(payload["exceeds_200k_tokens"], true);
        assert_eq!(payload["quota"]["gemini-disabled"]["disabled"], true);
        assert!(
            payload["quota"]["gemini-5h"]["reset_in_seconds"]
                .as_i64()
                .unwrap()
                > 0
        );

        // Custom/unmatched model omits model.quota_bucket.
        app.current_model_id = Some("custom-local".to_string());
        app.unseen_turn_error = None;
        app.connecting = true;
        let payload2 = facts(&app);
        assert!(payload2["model"].get("quota_bucket").is_none());
        assert_eq!(payload2["agent_state"], "initializing");
    }
}
