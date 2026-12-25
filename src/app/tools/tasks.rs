//! `/tasks`: commands that run now, the user's and agy's, with their output.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::acp::AcpBackend;
use crate::app::agy_data::strip_ansi;
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::run_command::report_error;
use crate::app::session_list::{unix_now, unix_seconds};
use crate::app::shell::{self, Output, ShellTask};
use crate::app::state::{ActiveModal, AppState, ToolCallRecord, ToolStatus, Turn};
use crate::app::tools::{Tool, path_of_uri};

/// A command that agy left running in the background.
#[derive(Debug, Clone, PartialEq)]
pub struct AgyTask {
    conversation: String,
    step: i64,
    command: String,
    started: String,
    log: String,
}

impl AgyTask {
    fn id(&self) -> String {
        format!("task:{}:{}", self.conversation, self.step)
    }

    fn running_for(&self) -> String {
        let start = unix_seconds(&self.started).unwrap_or_else(unix_now);
        duration(Duration::from_secs((unix_now() - start).max(0) as u64))
    }
}

fn agy_tasks(answer: &Value) -> Vec<AgyTask> {
    let tasks = answer["tasks"].as_array().into_iter().flatten();
    tasks
        .map(|t| {
            let text = |v: &Value| v.as_str().unwrap_or("").to_string();
            let task = &t["task"];
            AgyTask {
                conversation: text(&t["conversationId"]),
                step: task["stepIndex"].as_i64().unwrap_or(0),
                command: text(&task["description"]),
                started: text(&task["startTime"]),
                log: text(&task["logUri"]),
            }
        })
        .collect()
}

/// Ask agy for its tasks, again and again while they are on screen.
fn poll(app: &AppState, backend: &Arc<dyn AcpBackend>) {
    let backend = Arc::clone(backend);
    app.spawn(async move {
        let answer = backend.api("ListBackgroundTasks", json!({})).await;
        Some(move |app: &mut AppState| {
            app.tools.agy_tasks = answer.map(|a| agy_tasks(&a)).unwrap_or_default();
            refresh(app);
            let shown = app.modal == ActiveModal::Panel
                && app
                    .panel
                    .as_ref()
                    .is_some_and(|p| matches!(p.tool, Tool::Tasks | Tool::TaskOutput));
            if shown {
                app.spawn(async move {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    Some(move |app: &mut AppState| poll(app, &backend))
                });
            }
        })
    });
}

/// The end of a log file.
fn tail(path: &std::path::Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(256 * 1024)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_or_else(
        |_| String::new(),
        |b| strip_ansi(&String::from_utf8_lossy(&b)),
    )
}

/// Finished commands that stay in the list.
const KEEP: usize = 20;

pub fn duration(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..60 => format!("{s}s"),
        s @ 60..3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

/// Run a `!command`.
pub fn start(app: &mut AppState, command: &str) {
    let output = Output::default();
    let cwd = app.shell_cwd.clone();
    let previous = app.shell_previous_cwd.clone();
    app.next_shell_id += 1;
    let id = app.next_shell_id;
    let running = shell::start(command, &cwd, previous.as_deref(), &output);
    app.turns.push(Turn::Shell {
        id,
        command: command.to_string(),
        cwd: cwd.clone(),
        moved_to: None,
        output: None,
        ok: true,
    });
    app.conv_follow_tail = true;
    app.render_dirty = true;
    let pid = running.as_ref().ok().and_then(shell::Running::pid);
    app.shells.push(ShellTask {
        id,
        command: command.to_string(),
        cwd,
        started: std::time::Instant::now(),
        output: output.clone(),
        pid,
        took: None,
        ok: true,
        stopped: false,
        backgrounded: false,
    });
    match running {
        Ok(running) => {
            app.spawn(async move {
                let done = running.finish().await;
                Some(move |app: &mut AppState| app.shell_done(id, done))
            });
            watch(app, id);
        }
        Err(e) => {
            let output = e.to_string();
            app.shell_done(
                id,
                shell::ShellResult {
                    output,
                    ok: false,
                    cwd: None,
                },
            );
        }
    }
}

/// Show new output and the time while a command runs.
fn watch(app: &AppState, id: u64) {
    app.spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        Some(move |app: &mut AppState| {
            let Some(task) = app.shells.iter().find(|t| t.id == id) else {
                return;
            };
            if task.took.is_none() {
                app.render_dirty = true;
                refresh(app);
                watch(app, id);
            }
        })
    });
}

pub fn finished(app: &mut AppState, id: u64, ok: bool) {
    if let Some(task) = app.shells.iter_mut().find(|t| t.id == id) {
        task.took = Some(task.started.elapsed());
        task.ok = ok;
    }
    while app.shells.iter().filter(|t| t.took.is_some()).count() > KEEP {
        if let Some(i) = app.shells.iter().position(|t| t.took.is_some()) {
            app.shells.remove(i);
        }
    }
    refresh(app);
}

/// Move the newest active foreground `!` shell command into the background (`/tasks`).
/// Returns the command label if one was backgrounded.
pub fn background_latest(app: &mut AppState) -> Option<String> {
    let task = app
        .shells
        .iter_mut()
        .rev()
        .find(|t| t.took.is_none() && !t.backgrounded)?;
    task.backgrounded = true;
    let label: String = task
        .command
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(40)
        .collect();
    app.render_dirty = true;
    refresh(app);
    Some(label)
}

/// Stop everything, for when xagy ends.
pub fn stop_all(app: &mut AppState) {
    for task in app.shells.iter().filter(|t| t.took.is_none()) {
        shell::stop(task.pid);
    }
}

fn list(app: &AppState) -> Panel {
    let mut panel = Panel::new(Tool::Tasks, "Tasks")
        .button("Enter show output", super::ENTER)
        .button("x stop", letter('x'))
        .button("Esc close", super::ESC);
    panel.empty = "Nothing is running. Start a command with !, such as !npm run dev".to_string();
    let first_line = |text: &str| -> String {
        text.lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(160)
            .collect()
    };
    let mut add = |title: &str, rows: Vec<Row>| {
        if !rows.is_empty() {
            panel.rows.push(Row::heading(title));
            panel.rows.extend(rows);
        }
    };
    let yours = |running: bool| -> Vec<Row> {
        app.shells
            .iter()
            .rev()
            .filter(|t| t.took.is_none() == running)
            .map(|t| {
                let (mark, tone, time) = match t.took {
                    None if t.backgrounded => (
                        "●",
                        Tone::Accent,
                        format!("bg · {}", duration(t.started.elapsed())),
                    ),
                    None => ("●", Tone::Normal, duration(t.started.elapsed())),
                    Some(d) if t.stopped => ("■", Tone::Dim, format!("stopped, {}", duration(d))),
                    Some(d) if t.ok => ("✓", Tone::Dim, duration(d)),
                    Some(d) => ("✗", Tone::Bad, duration(d)),
                };
                Row::new(format!("shell:{}", t.id), first_line(&t.command))
                    .mark(mark)
                    .tone(tone)
                    .detail(time)
            })
            .collect()
    };
    add("Started by you", yours(true));
    let background = &app.tools.agy_tasks;
    let mut agents: Vec<Row> = background
        .iter()
        .map(|t| {
            Row::new(t.id(), first_line(&t.command))
                .mark("●")
                .detail(t.running_for())
        })
        .collect();
    let listed = |t: &ToolCallRecord| {
        let command = t.command_line.as_deref().unwrap_or("");
        background.iter().any(|b| b.command == command)
    };
    let calls = app
        .tool_calls
        .iter()
        .rev()
        .filter(|t| t.status == ToolStatus::InProgress && !listed(t))
        .map(|t| {
            let text = t.command_line.as_deref().unwrap_or(&t.title);
            Row::new(format!("agy:{}", t.id), first_line(text))
                .mark("●")
                .detail(duration(t.started_at.elapsed()))
        });
    agents.extend(calls);
    add("Started by agy", agents);
    add("Done", yours(false));
    panel
}

fn output(app: &AppState, id: &str) -> Panel {
    let mut panel = Panel::new(Tool::TaskOutput, "Output")
        .button("x stop", letter('x'))
        .button("Esc back", super::ESC);
    let mut text = String::new();
    if let Some(task) = shell_of(app, id) {
        text = task.output.text();
        panel.title = task.command.lines().next().unwrap_or("").to_string();
        let state = match task.took {
            None => format!("Running for {}", duration(task.started.elapsed())),
            Some(d) if task.stopped => format!("Stopped after {}", duration(d)),
            Some(d) if task.ok => format!("Done in {}", duration(d)),
            Some(d) => format!("Failed after {}", duration(d)),
        };
        panel.notes = vec![format!("{state} in {}", task.cwd)];
    } else if let Some(task) = app.tools.agy_tasks.iter().find(|t| t.id() == id) {
        text = tail(&path_of_uri(&task.log));
        panel.title = task.command.lines().next().unwrap_or("").to_string();
        panel.notes = vec![format!("Running for {}", task.running_for())];
    } else if let Some(call) = id
        .strip_prefix("agy:")
        .and_then(|id| app.tool_calls.iter().find(|t| t.id == id))
    {
        text.clone_from(&call.output_preview);
        panel.title = call.command_line.clone().unwrap_or(call.title.clone());
        panel.notes = vec![match call.duration_ms {
            None => format!("Running for {}", duration(call.started_at.elapsed())),
            Some(ms) => format!("Done in {}", duration(Duration::from_millis(ms))),
        }];
    }
    panel.empty = "No output yet".to_string();
    panel.rows = text
        .lines()
        .enumerate()
        .map(|(i, line)| Row::new(i.to_string(), line))
        .collect();
    panel
}

fn shell_of<'a>(app: &'a AppState, id: &str) -> Option<&'a ShellTask> {
    let id: u64 = id.strip_prefix("shell:")?.parse().ok()?;
    app.shells.iter().find(|t| t.id == id)
}

pub fn open(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    show_list(app);
    poll(app, backend);
}

fn show_list(app: &mut AppState) {
    let panel = list(app);
    app.show_panel(panel);
}

/// Bring the open list or output up to date.
pub fn refresh(app: &mut AppState) {
    let Some(open) = &app.panel else { return };
    match open.tool {
        Tool::Tasks => {
            let panel = list(app);
            app.refresh_panel(panel);
        }
        Tool::TaskOutput => {
            // Stay at the end, unless the user went up to read
            let at_end = open.selected + 1 >= open.rows.len();
            let id = app.tools.task_shown.clone();
            if id.starts_with("task:") && !app.tools.agy_tasks.iter().any(|t| t.id() == id) {
                // agy forgets a task when it ends. Its last output stays.
                if let Some(p) = app.panel.as_mut() {
                    p.notes = vec!["It has ended".to_string()];
                }
                return;
            }
            let panel = output(app, &id);
            app.refresh_panel(panel);
            if at_end && let Some(p) = app.panel.as_mut() {
                p.step(isize::MAX);
            }
        }
        _ => {}
    }
}

pub async fn handle_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    tool: Tool,
    key: KeyEvent,
    row: Option<&str>,
) -> bool {
    let shown = app.tools.task_shown.clone();
    let id = if tool == Tool::TaskOutput {
        shown.as_str()
    } else {
        match row {
            Some(id) => id,
            None => return false,
        }
    };
    match key.code {
        KeyCode::Enter if tool == Tool::Tasks => {
            app.tools.task_shown = id.to_string();
            let panel = output(app, id);
            app.show_panel(panel);
            if let Some(p) = app.panel.as_mut() {
                p.step(isize::MAX);
            }
        }
        KeyCode::Esc | KeyCode::Char('q') if tool == Tool::TaskOutput => show_list(app),
        KeyCode::Char('x') => {
            if let Some(task) = app.tools.agy_tasks.iter().find(|t| t.id() == id) {
                let request = json!({
                    "cascadeId": task.conversation,
                    "stepIndices": [task.step],
                });
                match backend.api("CancelCascadeSteps", request).await {
                    Ok(_) => app.set_toast("Stopping…"),
                    Err(e) => report_error(app, "Not stopped", &e),
                }
            } else if id.starts_with("agy:") {
                // agy has no way to stop one command, only the whole turn
                crate::app::actions::interrupt(app, backend).await;
                app.set_toast("Interrupted agy");
            } else if let Some(task) = shell_of(app, id) {
                if task.took.is_some() {
                    app.set_toast("It is already done");
                } else {
                    shell::stop(task.pid);
                    let id = task.id;
                    if let Some(t) = app.shells.iter_mut().find(|t| t.id == id) {
                        t.stopped = true;
                    }
                    app.set_toast("Stopping…");
                }
            }
            refresh(app);
        }
        _ => return false,
    }
    true
}
