//! What the slash commands in `commands.rs` do.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::acp::AcpBackend;
use crate::acp::protocol::is_sign_in_error;
use crate::app::actions::{
    open_diff_inspector, open_help, open_session_switcher, open_settings_modal, open_usage_modal,
    restore_last_model, send_prompt_text,
};
use crate::app::agy_data::{delete_in_background, run_agy, run_shell};
use crate::app::commands::{CommandKind, LocalCommand, split_args};
use crate::app::state::{
    ActiveModal, AppState, Btw, Confirm, Job, Turn, UiAsyncEvent, display_path,
};
use crate::app::tools::{Tool, code_search, keybindings, status_items};
use crate::ui::clipboard::copy_to_clipboard;

pub async fn execute(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    command: &LocalCommand,
    arg: &str,
) {
    if command.kind == CommandKind::InAgy {
        confirm_open_in_agy(app, command.name, command.help);
        return;
    }
    if command.kind == CommandKind::NeedsText && arg.is_empty() && command.name != "btw" {
        app.set_toast(format!("Type it like this: /{} <text>", command.name));
        return;
    }
    match command.name {
        "usage" => open_usage_modal(app),
        "settings" => open_settings_modal(app),
        "resume" => open_session_switcher(app, backend, arg).await,
        "model" => app.open_model_picker(arg),
        "effort" => set_effort(app, backend, arg).await,
        "mode" => open_mode(app, backend, arg).await,
        "new" => new_session(app, backend).await,
        "fork" => fork(app, backend).await,
        "btw" => btw(app, backend, arg).await,
        "add-dir" => add_dir(app, backend, arg).await,
        "copy" => copy_answer(app, arg),
        "diff" => show_diff(app),
        "context" => show_context(app),
        "thinking" => app.toggle_all_thinking(),
        "open" => app.job = Some(Job::Edit(expand_path(&app.shell_cwd, arg), None)),
        "mcp" => run_agy_command(app, "MCP servers", "mcp", "list", arg),
        "plugins" => run_agy_command(app, "Plugins", "plugin", "list", arg),
        "agents" => run_agy_command(app, "Agents", "agents", "", arg),
        "changelog" => run_agy_command(app, "What is new in agy", "changelog", "", arg),
        "skills" => {
            let mut lines: Vec<String> = Vec::new();
            for c in &app.available_commands {
                lines.extend([format!("/{}", c.name), format!("  {}", c.description)]);
            }
            app.open_info("Commands and skills from agy", lines);
        }
        "codesearch" => code_search::open(app, arg),
        "keybindings" => keybindings::open(app),
        "statusline" => status_items::open(app, Tool::StatusLine),
        "title" => status_items::open(app, Tool::WindowTitle),
        "theme" => app.open_theme_picker(),
        "glass" => app.toggle_glass(),
        "vim" => app.toggle_vim_mode(),
        "login" => app.job = Some(Job::Login),
        "logout" => app.ask(Confirm {
            title: "Sign out?".to_string(),
            lines: vec!["This signs out agy on this computer too.".to_string()],
            action: "sign out".to_string(),
            job: Job::Logout,
            text: None,
        }),
        "doctor" => app.job = Some(Job::Doctor),
        "reconnect" => app.job = Some(Job::Reconnect),
        "update" => app.job = Some(Job::UpdateAgy),
        "agy" => app.job = Some(Job::OpenAgy(None)),
        "help" => open_help(app),
        "quit" => app.should_quit = true,
        _ => {}
    }
}

/// For features that only exist on agy's own screen.
pub fn confirm_open_in_agy(app: &mut AppState, name: &str, help: &str) {
    app.ask(Confirm {
        title: format!("/{name}"),
        lines: vec![
            help.to_string(),
            String::new(),
            "This one only works on agy's own screen. xagy opens this conversation there."
                .to_string(),
            format!("Type /{name} in agy, then /exit to come back."),
        ],
        action: "open agy".to_string(),
        job: Job::OpenAgy(Some(name.to_string())),
        text: None,
    });
}

/// `/something` that neither xagy nor agy's command list knows. Sending it would waste a prompt.
pub fn confirm_unknown_command(app: &mut AppState, name: &str, text: String) {
    app.ask(Confirm {
        title: format!("/{name} is not known here"),
        lines: vec![
            "If it is a command of a newer agy, open agy and type it there.".to_string(),
            "Type /exit in agy to come back.".to_string(),
        ],
        action: "open agy".to_string(),
        job: Job::OpenAgy(Some(name.to_string())),
        text: Some(text),
    });
}

/// Show why something failed, or offer to fix it if xagy can.
pub fn report_error(app: &mut AppState, what: &str, error: &anyhow::Error) {
    let message = error.to_string();
    if is_sign_in_error(&message) {
        app.ask_to_sign_in();
    } else {
        app.set_toast(format!("{what}: {message}"));
    }
}

async fn new_session(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    // Where the user went with `!cd`
    let cwd = app.shell_cwd.clone();
    match backend.new_session(&cwd).await {
        Ok(init) => {
            app.set_workspace(cwd);
            app.apply_session_init(init, true);
            app.session_title = "New Session".to_string();
            restore_last_model(app, backend).await;
            apply_start_mode(app, backend).await;
            app.modal = ActiveModal::None;
            app.set_toast("Started new session");
        }
        Err(e) => report_error(app, "New session failed", &e),
    }
}

pub async fn start_new_session(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    new_session(app, backend).await;
}

/// agy always starts in its default mode over ACP, so apply the mode from its settings here. Only
/// if the user chose one: some modes ask less often.
pub async fn apply_start_mode(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let wanted = match (&app.start_mode, app.agy_settings.values.get("agentMode")) {
        (Some(m), _) => m.clone(),
        (None, Some(v)) => v.as_str().unwrap_or("").to_string(),
        (None, None) => return,
    };
    if !wanted.is_empty() {
        set_mode(app, backend, &wanted).await;
    }
}

async fn set_mode(app: &mut AppState, backend: &Arc<dyn AcpBackend>, id: &str) {
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    if !app.modes.iter().any(|m| m.id == id) {
        app.set_toast(format!("agy does not offer the mode {id}"));
        return;
    }
    match backend.set_mode(&sid, id).await {
        Ok(()) => app.current_mode_id = Some(id.to_string()),
        Err(e) => report_error(app, "Mode switch failed", &e),
    }
}

async fn open_mode(app: &mut AppState, backend: &Arc<dyn AcpBackend>, arg: &str) {
    if !arg.is_empty() {
        set_mode(app, backend, arg).await;
        return;
    }
    app.picker_selected = app
        .current_mode_id
        .as_ref()
        .and_then(|id| app.modes.iter().position(|m| &m.id == id))
        .unwrap_or(0);
    app.modal = ActiveModal::ModePicker;
}

pub async fn set_effort(app: &mut AppState, backend: &Arc<dyn AcpBackend>, level: &str) {
    if level.is_empty() {
        app.open_model_picker("");
        return;
    }
    let Some(option) = app
        .config_options
        .iter()
        .find(|o| o.id == "thought_level" || o.category.as_deref() == Some("thought_level"))
        .cloned()
    else {
        app.set_toast("This model has no thinking levels");
        return;
    };
    let Some(choice) = option
        .options
        .iter()
        .find(|c| c.value.eq_ignore_ascii_case(level) || c.name.eq_ignore_ascii_case(level))
    else {
        let all: Vec<&str> = option.options.iter().map(|c| c.value.as_str()).collect();
        app.set_toast(format!("Levels: {}", all.join(", ")));
        return;
    };
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    match backend
        .set_config_option(&sid, &option.id, &choice.value)
        .await
    {
        Ok(()) => app.set_toast(format!("Thinking level: {}", choice.name)),
        Err(e) => report_error(app, "Could not change it", &e),
    }
}

async fn fork(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    if app.streaming {
        app.set_toast("Wait until agy is done, then fork");
        return;
    }
    if !app.has_chat() {
        app.set_toast("Nothing to fork yet");
        return;
    }
    let model = app.current_model_id.clone();
    let mode = app.current_mode_id.clone();
    match backend.fork_session(&sid, &app.cwd).await {
        Ok(init) => {
            // A fork keeps the history on screen but starts with agy's default model and mode
            app.apply_session_init(init, false);
            if let (Some(new), Some(model)) = (app.session_id.clone(), model)
                && backend.set_model(&new, &model).await.is_ok()
            {
                app.current_model_id = Some(model);
            }
            if let Some(mode) = mode {
                set_mode(app, backend, &mode).await;
            }
            app.turns.push(Turn::Notice(
                "You are in a copy now. The original is in /resume.".to_string(),
            ));
            app.render_dirty = true;
        }
        Err(e) => report_error(app, "Fork failed", &e),
    }
}

async fn btw(app: &mut AppState, backend: &Arc<dyn AcpBackend>, question: &str) {
    if question.is_empty() {
        if app.btw.is_some() {
            app.show_btw();
        } else {
            app.set_toast("Type it like this: /btw <question>");
        }
        return;
    }
    if app.btw.as_ref().is_some_and(|b| !b.done) {
        app.set_toast("The last side question is not answered yet");
        app.show_btw();
        return;
    }
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    // An empty conversation cannot be forked, but then there is nothing to copy either
    let side = if !app.has_chat() {
        backend.new_session(&app.cwd).await
    } else {
        backend.fork_session(&sid, &app.cwd).await
    };
    let side = match side {
        Ok(init) => init.session_id,
        Err(e) => {
            report_error(app, "Side question failed", &e);
            return;
        }
    };
    if let Some(model) = app.current_model_id.clone() {
        let _ = backend.set_model(&side, &model).await;
    }
    app.btw = Some(Btw {
        session_id: side.clone(),
        question: question.to_string(),
        answer: String::new(),
        done: false,
    });
    app.show_btw();
    let prompt = format!(
        "Side question. Answer it briefly. Do not change any files and do not continue earlier \
         work.\n\n{question}"
    );
    if let Err(e) = backend.start_prompt(&side, &prompt, &[]).await {
        app.btw = None;
        app.modal = ActiveModal::None;
        report_error(app, "Side question failed", &e);
    }
}

fn expand_path(cwd: &str, arg: &str) -> PathBuf {
    let arg = arg.trim().trim_matches(['"', '\'']).trim_start_matches('@');
    if let Some(rest) = arg.strip_prefix("~/").or_else(|| arg.strip_prefix("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    if arg == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(arg));
    }
    Path::new(cwd).join(arg)
}

async fn add_dir(app: &mut AppState, backend: &Arc<dyn AcpBackend>, arg: &str) {
    if app.streaming {
        app.set_toast("Wait until agy is done, then add the folder");
        return;
    }
    let Ok(dir) = expand_path(&app.shell_cwd, arg).canonicalize() else {
        app.set_toast(format!("No such folder: {arg}"));
        return;
    };
    if !dir.is_dir() {
        app.set_toast(format!("Not a folder: {arg}"));
        return;
    }
    let dir = dir.to_string_lossy().into_owned();
    if app.extra_dirs.contains(&dir) {
        app.set_toast("That folder is already added");
        return;
    }
    let mut dirs = app.extra_dirs.clone();
    dirs.push(dir.clone());
    backend.set_extra_dirs(dirs.clone()).await;
    let (model, mode) = (app.current_model_id.clone(), app.current_mode_id.clone());
    let opened = match app.session_id.clone() {
        // agy reads the folders when a session is opened, so open this one again
        Some(sid) if app.has_chat() => {
            let _ = backend.close_session(&sid).await;
            backend.resume_session(&sid, &app.cwd).await
        }
        _ => backend.new_session(&app.cwd).await,
    };
    match opened {
        Ok(init) => {
            app.extra_dirs = dirs;
            app.apply_session_init(init, false);
            if let (Some(sid), Some(model)) = (app.session_id.clone(), model)
                && backend.set_model(&sid, &model).await.is_ok()
            {
                app.current_model_id = Some(model);
            }
            if let Some(mode) = mode {
                set_mode(app, backend, &mode).await;
            }
            app.set_toast(format!("Added {dir}"));
        }
        Err(e) => {
            backend.set_extra_dirs(app.extra_dirs.clone()).await;
            report_error(app, "Could not add the folder", &e);
            app.job = Some(Job::Reconnect);
        }
    }
}

fn copy_answer(app: &mut AppState, arg: &str) {
    let text = if arg == "btw" {
        app.btw.as_ref().map(|b| b.answer.clone())
    } else {
        let n = arg.parse::<usize>().unwrap_or(1).max(1);
        app.turns
            .iter()
            .rev()
            .filter_map(|t| match t {
                Turn::Assistant { text, .. } if !text.trim().is_empty() => Some(text.clone()),
                _ => None,
            })
            .nth(n - 1)
    };
    match text {
        Some(t) => {
            copy_to_clipboard(t.trim());
            app.last_copied_text = Some(t.trim().to_string());
            app.set_toast(format!(
                "Copied answer ({} lines)",
                t.trim().lines().count()
            ));
        }
        None => app.set_toast("There is no such answer to copy"),
    }
}

fn show_diff(app: &mut AppState) {
    if !app.changed_files.is_empty() {
        open_diff_inspector(app);
        return;
    }
    app.open_info("Uncommitted changes", vec!["Loading…".to_string()]);
    let cwd = app.shell_cwd.clone();
    spawn_info(app, "Uncommitted changes", async move {
        let res = run_shell("git --no-pager diff HEAD --stat --patch", &cwd, None).await;
        if res.ok && res.output.is_empty() {
            "No changes".to_string()
        } else {
            res.output
        }
    });
}

fn show_context(app: &mut AppState) {
    let size = app.context_size.max(1);
    let percent = app.context_used as f64 / size as f64 * 100.0;
    let filled = ((percent / 100.0 * 40.0).round() as usize).min(40);
    let mut lines = vec![
        format!(
            "{}{}  {percent:.0}%",
            "█".repeat(filled),
            "░".repeat(40 - filled)
        ),
        String::new(),
        format!("{} of {size} tokens used", app.context_used),
        format!("{} output tokens in this run", app.total_output_tokens),
    ];
    if percent >= 60.0 {
        lines.extend([String::new(), "Use /compact to free up space.".to_string()]);
    }
    if !app.extra_dirs.is_empty() {
        lines.extend([String::new(), "Added folders:".to_string()]);
        lines.extend(app.extra_dirs.iter().map(|d| format!("  {d}")));
    }
    app.open_info("Context", lines);
}

/// `/mcp` lists, `/mcp enable x` runs `agy mcp enable x`.
fn run_agy_command(app: &mut AppState, title: &str, sub: &str, default: &str, arg: &str) {
    let mut args = vec![sub.to_string()];
    args.extend(split_args(if arg.is_empty() { default } else { arg }));
    app.open_info(title, vec!["Loading…".to_string()]);
    let is_demo = app.is_demo;
    spawn_info(app, title, async move {
        run_agy(&args, is_demo)
            .await
            .unwrap_or_else(|e| format!("Error: {e}"))
    });
}

fn spawn_info(
    app: &AppState,
    title: &str,
    work: impl std::future::Future<Output = String> + Send + 'static,
) {
    if let Some(tx) = app.ui_tx.clone() {
        let title = title.to_string();
        tokio::spawn(async move {
            let content = work.await;
            let _ = tx.send(UiAsyncEvent::InfoLoaded { title, content });
        });
    }
}

/// `!command`: run it here, show the output, and add it to the next prompt.
pub fn run_bang(app: &mut AppState, command: &str) {
    if app.shell_running {
        app.set_toast("A command is still running");
        return;
    }
    let Some(tx) = app.ui_tx.clone() else {
        return;
    };
    if !Path::new(&app.shell_cwd).is_dir() {
        app.shell_cwd = app.cwd.clone(); // the folder was deleted
    }
    app.shell_running = true;
    app.turns.push(Turn::Shell {
        command: command.to_string(),
        cwd: app.shell_cwd.clone(),
        moved_to: None,
        output: None,
        ok: true,
    });
    app.conv_follow_tail = true;
    app.render_dirty = true;
    let (command, cwd) = (command.to_string(), app.shell_cwd.clone());
    let previous = app.shell_previous_cwd.clone();
    tokio::spawn(async move {
        let done = run_shell(&command, &cwd, previous.as_deref()).await;
        let _ = tx.send(UiAsyncEvent::ShellDone(done));
    });
}

/// After `!cd`: before the first message agy moves along. Later it stays where it started,
/// because a conversation belongs to its folder.
pub async fn follow_cd(app: &mut AppState, backend: &Arc<dyn AcpBackend>, before: &str) {
    if app.shell_cwd == before || app.shell_cwd == app.cwd {
        return;
    }
    if app.has_chat() || app.streaming {
        let dir = display_path(&app.cwd, 40);
        app.set_toast(format!("agy stays in {dir} · /new starts here"));
        return;
    }
    let old = app.session_id.take();
    app.set_workspace(app.shell_cwd.clone());
    if app.agent_lost.is_some() {
        return; // the restart opens the new folder
    }
    let (model, mode) = (app.current_model_id.clone(), app.current_mode_id.clone());
    match backend.new_session(&app.cwd).await {
        Ok(init) => {
            if let Some(old) = old {
                let _ = backend.close_session(&old).await;
            }
            app.apply_session_init(init, false);
            if let (Some(sid), Some(model)) = (app.session_id.clone(), model)
                && backend.set_model(&sid, &model).await.is_ok()
            {
                app.current_model_id = Some(model);
            }
            if let Some(mode) = mode {
                set_mode(app, backend, &mode).await;
            }
        }
        // Without a session the next message reconnects in the new folder
        Err(e) => report_error(app, "agy could not move there", &e),
    }
}

/// Send the prompts that were held while agy worked.
pub async fn send_queued(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    if app.streaming || app.agent_lost.is_some() || app.queued.is_empty() {
        return;
    }
    let text = std::mem::take(&mut app.queued).join("\n\n");
    send_prompt_text(app, backend, text).await;
}

/// A side question is answered: close its session and take it out of the conversation list.
pub async fn finish_btw(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(id) = app.finished_btw.take() else {
        return;
    };
    let _ = backend.close_session(&id).await;
    if !app.is_demo {
        delete_in_background(&[id]);
    }
}

/// agy saves a conversation as soon as it is opened. Delete those xagy opened but nobody used,
/// except the one on screen.
pub async fn delete_unused_sessions(backend: &dyn AcpBackend, keep: Option<&str>) {
    let unused = backend.take_unused_sessions(keep).await;
    for id in &unused {
        let close = backend.close_session(id);
        let _ = tokio::time::timeout(Duration::from_secs(2), close).await;
    }
    delete_in_background(&unused);
}
