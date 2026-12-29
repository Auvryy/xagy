//! What the slash commands in `commands.rs` do.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::acp::AcpBackend;
use crate::acp::protocol::is_sign_in_error;
use crate::app::actions::{
    open_diff_inspector, open_help, open_session_switcher, open_usage_modal, restore_last_model,
};
use crate::app::commands::{CommandKind, LocalCommand, closest, split_args};
use crate::app::files::full_path;
use crate::app::send::{Open, Prompt, job_or_ask, open_or_ask, send_or_hold, split_model};
use crate::app::state::{
    ActiveModal, AppState, Btw, Confirm, Job, Turn, UiAsyncEvent, display_path,
};
use crate::app::tools::{
    Tool, artifacts, code_search, credits, feedback, hooks, keybindings, mcp, permissions, plugins,
    projects, remote, rename, rewind, settings, status_items, tasks, voice,
};
use crate::app::{
    agy_data::{delete_in_background, run_agy},
    keymap,
};
use crate::ui::clipboard::{
    classify_media_extension, copy_to_clipboard, load_image_from_path, load_media_attachment,
};

pub async fn execute(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    command: &LocalCommand,
    arg: &str,
) {
    if command.kind == CommandKind::NeedsText && arg.is_empty() && command.name != "btw" {
        app.set_toast(format!("Type it like this: /{} <text>", command.name));
        return;
    }
    if app.connecting
        && matches!(
            command.name,
            "new"
                | "resume"
                | "fork"
                | "rename"
                | "rewind"
                | "artifact"
                | "voice"
                | "btw"
                | "add-dir"
                | "tasks"
                | "permissions"
                | "projects"
                | "reconnect"
                | "update"
                | "agy"
                | "remote-agent"
                | "remote-control"
                | "logout"
                | "model"
                | "mode"
                | "effort"
        )
    {
        app.set_toast("Starting agy… one moment");
        return;
    }
    match command.name {
        "usage" => open_usage_modal(app),
        "settings" => settings::open(app),
        "resume" => open_session_switcher(app, backend, arg).await,
        "voice" => voice::toggle(app, backend).await,
        "model" => match split_model(app, arg) {
            Some((model, text)) => {
                let images = std::mem::take(&mut app.composer.images);
                let media = std::mem::take(&mut app.composer.media);
                app.sync_draft_images();
                let prompt = Prompt {
                    text,
                    images,
                    media,
                    model: Some(model),
                };
                send_or_hold(app, backend, prompt).await;
            }
            None => app.open_model_picker(arg),
        },
        "effort" => set_effort(app, backend, arg).await,
        "mode" => open_mode(app, backend, arg).await,
        "new" => open_or_ask(app, backend, Open::New).await,
        "fork" => fork(app, backend, arg).await,
        "btw" => btw(app, backend, arg).await,
        "add-dir" => add_dir(app, backend, arg).await,
        "attach" => attach_file(app, arg),
        "copy" => copy_answer(app, arg),
        "diff" => show_diff(app),
        "context" => show_context(app),
        "thinking" => app.toggle_all_thinking(),
        "open" => app.job = Some(Job::Edit(expand_path(&app.shell_cwd, arg), None)),
        "mcp" => {
            if arg.trim().is_empty() {
                mcp::open(app);
            } else {
                run_agy_command(app, "MCP servers", "mcp", "list", arg);
            }
        }
        "plugins" => {
            if arg.trim().is_empty() {
                plugins::open(app);
            } else {
                run_agy_command(app, "Plugins", "plugin", "list", arg);
            }
        }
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
        "tasks" => tasks::open(app, backend),
        "rename" => rename::current(app, backend, arg).await,
        "rewind" => rewind::open(app, backend).await,
        "artifact" => artifacts::open(app, backend).await,
        "credits" => credits::open(app),
        "feedback" => feedback::open(app, arg),
        "hooks" => hooks::open(app),
        "permissions" => permissions::open(app, backend).await,
        "projects" => projects::open(app, backend).await,
        "remote-agent" => {
            let mut args = vec!["--remote-agent".to_string()];
            args.extend(split_args(arg));
            job_or_ask(app, Job::OpenAgy(args));
        }
        "remote-control" => remote::open_with_arg(app, arg),
        "keybindings" => keybindings::open(app),
        "statusline" => status_items::open(app, Tool::StatusLine),
        "title" => status_items::open(app, Tool::WindowTitle),
        "theme" => app.open_theme_picker(),
        "background" => {
            if arg.trim().is_empty() {
                app.open_theme_background_picker();
            } else if let Some(spec) = crate::config::parse_background_spec(arg) {
                if app.config.theme.mode == crate::config::ThemeMode::Ansi {
                    app.config.theme.mode = crate::config::ThemeMode::Dark;
                }
                app.config.theme.glass = false;
                app.config.theme.background = spec.canonical_string();
                app.reload_theme();
                app.save_config();
                app.set_toast(format!("Background: {}", spec.display_label()));
            } else {
                app.set_toast(
                    "Unknown background (use #rrggbb or preset: auto, black, midnight, obsidian, slate, paper…)",
                );
            }
        }
        "glass" => app.toggle_glass(),
        "vim" => app.toggle_vim_mode(),
        "login" => job_or_ask(app, Job::Login),
        "logout" => app.ask(Confirm {
            title: "Sign out?".to_string(),
            lines: vec!["This signs out agy on this computer too.".to_string()],
            action: "sign out".to_string(),
            job: Some(Job::Logout),
            text: None,
        }),
        "doctor" => app.job = Some(Job::Doctor),
        "reconnect" => job_or_ask(app, Job::Reconnect),
        "update" => job_or_ask(app, Job::UpdateAgy),
        "agy" => job_or_ask(app, Job::OpenAgy(split_args(arg))),
        "help" => open_help(app),
        "quit" => app.should_quit = true,
        _ => {}
    }
}

/// `/something` that neither xagy nor agy's command list knows. Sending it would waste a prompt.
pub fn confirm_unknown_command(app: &mut AppState, name: &str, text: String) {
    let mut lines = Vec::new();
    let known = app.all_slash_commands();
    let names: Vec<String> = known.into_iter().map(|c| c.name).collect();
    if let Some(close) = closest(name, &names) {
        lines.push(format!("Did you mean /{close}?"));
    }
    lines.push("Esc goes back to your text. Type / to see all commands.".to_string());
    app.ask(Confirm {
        title: format!("There is no /{name}"),
        lines,
        action: String::new(),
        job: None,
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

pub async fn new_session(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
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
    apply_effort(app, backend, level, true).await;
}

pub async fn apply_effort(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    level: &str,
    persist: bool,
) {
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
        Ok(()) => {
            // Update local thought_level & current_model_id if a matching `<base>-<value>` model exists.
            if let Some(opt) = app.config_options.iter_mut().find(|o| o.id == option.id) {
                opt.current_value = Some(choice.value.clone());
            }
            let base = app
                .config_options
                .iter()
                .find(|o| o.id == "model")
                .and_then(|o| o.current_value.as_deref())
                .map(str::to_string)
                .or_else(|| {
                    app.current_model_id.as_deref().map(|id| {
                        if let Some((b, suffix)) = id.rsplit_once('-')
                            && option
                                .options
                                .iter()
                                .any(|opt| opt.value.eq_ignore_ascii_case(suffix))
                        {
                            b.to_string()
                        } else {
                            id.to_string()
                        }
                    })
                });
            if let Some(base) = base {
                let candidate = format!("{base}-{}", choice.value);
                if let Some(found) = app
                    .models
                    .iter()
                    .find(|m| m.model_id.eq_ignore_ascii_case(&candidate))
                    .map(|m| m.model_id.clone())
                    && app.current_model_id.as_deref() != Some(found.as_str())
                {
                    app.current_model_id = Some(found);
                    if persist && app.model_back.is_none() {
                        app.save_current_model();
                    }
                }
            }
            app.set_toast(format!("Thinking level: {}", choice.name));
        }
        Err(e) => report_error(app, "Could not change it", &e),
    }
}

async fn fork(app: &mut AppState, backend: &Arc<dyn AcpBackend>, arg: &str) {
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
    let arg = arg.trim();
    if arg.is_empty() {
        let model = app.current_model_id.clone();
        let mode = app.current_mode_id.clone();
        match backend.fork_session(&sid, &app.cwd).await {
            Ok(init) => {
                // A fork keeps the history on screen but starts with agy's default model and mode
                app.apply_session_init(init, false);
                app.restore_choices(backend, model, mode).await;
                app.turns.push(Turn::Notice(
                    "You are in a copy now. The original is in /resume.".to_string(),
                ));
                app.render_dirty = true;
            }
            Err(e) => report_error(app, "Fork failed", &e),
        }
        return;
    }

    let turns = app.forkable_turns();
    if turns.is_empty() {
        app.set_toast("agy did not report turn IDs for this conversation yet");
        return;
    }
    if arg.eq_ignore_ascii_case("pick") || arg.eq_ignore_ascii_case("list") {
        let mut panel = crate::app::panel::Panel::new(Tool::Fork, "Fork after a turn")
            .button("Enter fork", crate::app::tools::ENTER)
            .button("Esc close", crate::app::tools::ESC);
        panel.rows = turns
            .iter()
            .enumerate()
            .map(|(i, (_, _, preview))| {
                crate::app::panel::Row::new(i.to_string(), preview.clone())
                    .mark(&(i + 1).to_string())
            })
            .collect();
        app.tools.fork_turns = turns;
        app.show_panel(panel);
        if let Some(p) = app.panel.as_mut() {
            p.step(isize::MAX);
        }
        return;
    }
    let Ok(n) = arg.parse::<usize>() else {
        app.set_toast("Use /fork, /fork pick, or /fork <turn-number>");
        return;
    };
    let Some((turn_idx, message_id, _)) = n.checked_sub(1).and_then(|i| turns.get(i)).cloned()
    else {
        app.set_toast(format!("Choose a turn from 1 to {}", turns.len()));
        return;
    };
    fork_at_turn(app, backend, turn_idx, &message_id, n).await;
}

pub async fn fork_at_selected(app: &mut AppState, backend: &Arc<dyn AcpBackend>, idx: usize) {
    let Some((turn_idx, message_id, _)) = app.tools.fork_turns.get(idx).cloned() else {
        return;
    };
    fork_at_turn(app, backend, turn_idx, &message_id, idx + 1).await;
}

async fn fork_at_turn(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    turn_idx: usize,
    message_id: &str,
    display_num: usize,
) {
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    let model = app.current_model_id.clone();
    let mode = app.current_mode_id.clone();
    match backend
        .fork_session_at(&sid, &app.cwd, Some(message_id))
        .await
    {
        Ok(init) => {
            app.apply_session_init(init, false);
            app.turns.truncate(turn_idx + 1);
            app.thinking_rows.retain(|k, _| *k <= turn_idx);
            app.chat_image_offsets.retain(|k, _| *k <= turn_idx);
            app.prompt_count = app
                .turns
                .iter()
                .filter(|t| matches!(t, Turn::User { .. }))
                .count();
            app.restore_choices(backend, model, mode).await;
            app.turns.push(Turn::Notice(format!(
                "Forked after turn #{display_num}. The original is in /resume."
            )));
            app.conv_follow_tail = true;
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
        model: app.current_model_label(),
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

fn attach_file(app: &mut AppState, arg: &str) {
    let trimmed = arg.trim().trim_matches(['"', '\'']);
    let path = if trimmed.starts_with("file://") {
        crate::app::tools::path_of_uri(trimmed)
    } else {
        expand_path(&app.shell_cwd, trimmed)
    };
    if !path.is_file() {
        app.set_toast(format!("File not found: {}", path.display()));
        return;
    }
    if classify_media_extension(&path).is_some() {
        let next_id = app.composer.next_media_id;
        match load_media_attachment(next_id, &path) {
            Ok(att) => {
                app.composer.next_media_id += 1;
                let msg = keymap::with_current_keys(
                    &app.config.keys,
                    &format!(
                        "Attached {} {} ({}) · Alt+X remove",
                        att.badge(),
                        att.name,
                        att.size_label()
                    ),
                );
                app.composer.media.push(att);
                app.set_toast(msg);
            }
            Err(e) => app.set_toast(e),
        }
        return;
    }
    let next_id = app.composer.next_image_id;
    match load_image_from_path(next_id, &path) {
        Ok(img) => {
            app.composer.next_image_id += 1;
            let msg = keymap::with_current_keys(
                &app.config.keys,
                &format!(
                    "Attached Img #{} ({}×{}) · Alt+P zoom · Alt+X remove",
                    img.id, img.width, img.height
                ),
            );
            app.composer.images.push(img);
            app.sync_draft_images();
            app.set_toast(msg);
        }
        Err(e) => app.set_toast(e),
    }
}

async fn add_dir(app: &mut AppState, backend: &Arc<dyn AcpBackend>, arg: &str) {
    if app.streaming {
        app.set_toast("Wait until agy is done, then add the folder");
        return;
    }
    let Ok(dir) = full_path(&expand_path(&app.shell_cwd, arg)) else {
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
            app.restore_choices(backend, model, mode).await;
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
    app.diff_mode = crate::app::state::DiffMode::AllChanges;
    app.diff_selected_file = 0;
    app.diff_scroll = 0;
    app.diff_filter_editing = false;
    app.diff_comment_editing = false;
    app.diff_inspector_open = true;
    app.focus = crate::app::state::Focus::DiffInspector;
    app.load_git_diff();
}

fn est_tokens(chars: usize) -> u64 {
    (chars as u64).div_ceil(4)
}

fn fmt_tok(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn show_context(app: &mut AppState) {
    let size = app.context_size;
    let ceiling = crate::app::status::context_effective_ceiling(size);
    let percent = crate::app::status::context_used_percent(app.context_used, size);
    let filled = ((percent / 100.0 * 40.0).round() as usize).min(40);
    let mut lines = if size == 0 {
        vec!["agy tells the size after the first answer.".to_string()]
    } else {
        let mut header = vec![
            format!(
                "{}{}  {percent:.0}%",
                "█".repeat(filled),
                "░".repeat(40 - filled)
            ),
            String::new(),
            format!("{} of {size} tokens used", app.context_used),
        ];
        if ceiling > 0 && ceiling < size {
            header.push(format!("Auto-compact ceiling: {ceiling} tokens"));
        }
        header.push(format!(
            "{} input · {} output tokens in this run",
            app.total_input_tokens, app.total_output_tokens
        ));
        header
    };
    if size > 0 && (app.total_cached_read_tokens > 0 || app.total_thought_tokens > 0) {
        let prompt_total = app
            .total_input_tokens
            .saturating_add(app.total_cached_read_tokens);
        let mut detail = Vec::new();
        if app.total_cached_read_tokens > 0 {
            if prompt_total > 0 {
                let hit = app.total_cached_read_tokens as f64 / prompt_total as f64 * 100.0;
                detail.push(format!(
                    "{} cached read ({hit:.0}% hit)",
                    app.total_cached_read_tokens
                ));
            } else {
                detail.push(format!("{} cached read", app.total_cached_read_tokens));
            }
        }
        if app.total_thought_tokens > 0 {
            detail.push(format!("{} thought", app.total_thought_tokens));
        }
        lines.push(detail.join(" · "));
    }

    // Per-category estimated breakdown (aligned with observed session content)
    if size > 0 && app.context_used > 0 {
        let mut user_chars = 0usize;
        let mut media_tokens = 0u64;
        let mut assistant_chars = 0usize;
        for turn in &app.turns {
            match turn {
                Turn::User {
                    text,
                    images,
                    media,
                    ..
                } => {
                    user_chars += text.len();
                    media_tokens += (images.len() as u64) * 258 + (media.len() as u64) * 512;
                }
                Turn::Assistant { text, thinking, .. } => {
                    assistant_chars += text.len() + thinking.len();
                }
                _ => {}
            }
        }
        let mut tool_chars = 0usize;
        for tc in &app.tool_calls {
            tool_chars += tc.title.len()
                + tc.output_preview.len()
                + tc.command_line.as_deref().map_or(0, str::len);
            for d in &tc.diffs {
                for l in &d.unified {
                    tool_chars += l.text.len();
                }
            }
        }
        let raw_user = est_tokens(user_chars) + media_tokens;
        let raw_assistant = est_tokens(assistant_chars);
        let raw_tools = est_tokens(tool_chars) + est_tokens(app.shell_context.len());
        let raw_visible = raw_user + raw_assistant + raw_tools;
        let (cat_user, cat_asst, cat_tools, cat_system) = if raw_visible <= app.context_used {
            (
                raw_user,
                raw_assistant,
                raw_tools,
                app.context_used - raw_visible,
            )
        } else {
            // Scale visible estimates proportionally when compacted or truncated
            let scale = app.context_used as f64 / raw_visible.max(1) as f64;
            let u = (raw_user as f64 * scale).round() as u64;
            let a = (raw_assistant as f64 * scale).round() as u64;
            let t = app.context_used.saturating_sub(u + a);
            (u, a, t, 0)
        };
        let denom = ceiling.max(size).max(1) as f64;
        let free = ceiling.max(size).saturating_sub(app.context_used);
        let row = |label: &str, tok: u64| {
            let pct = tok as f64 * 100.0 / denom;
            format!("  {label:<28} {:>8}  ({pct:>4.1}%)", fmt_tok(tok))
        };
        lines.push(String::new());
        lines.push("Estimated breakdown by category:".to_string());
        lines.push(row("System, tools & skills", cat_system));
        lines.push(row("User prompts & media", cat_user));
        lines.push(row("Assistant replies", cat_asst));
        lines.push(row("Tool calls & shell output", cat_tools));
        lines.push(row("Free space", free));
    }

    if !app.available_commands.is_empty() || !app.changed_files.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "Loaded: {} skills/commands · {} tool calls · {} changed files",
            app.available_commands.len(),
            app.tool_calls.len(),
            app.changed_files.len(),
        ));
        for f in app.changed_files.iter().take(6) {
            lines.push(format!(
                "  {} (+{} -{})",
                display_path(&f.path, 52),
                f.additions,
                f.deletions
            ));
        }
        if app.changed_files.len() > 6 {
            lines.push(format!("  … and {} more", app.changed_files.len() - 6));
        }
    }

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
    if !Path::new(&app.shell_cwd).is_dir() {
        app.shell_cwd = app.cwd.clone(); // the folder was deleted
    }
    tasks::start(app, command);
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
            app.restore_choices(backend, model, mode).await;
        }
        // Without a session the next message reconnects in the new folder
        Err(e) => report_error(app, "agy could not move there", &e),
    }
}

impl AppState {
    /// agy opens a conversation with its default model and mode. Choose the former ones again.
    pub async fn restore_choices(
        &mut self,
        backend: &Arc<dyn AcpBackend>,
        model: Option<String>,
        mode: Option<String>,
    ) {
        if let (Some(id), Some(model)) = (self.session_id.clone(), model)
            && backend.set_model(&id, &model).await.is_ok()
        {
            self.current_model_id = Some(model);
        }
        if let Some(mode) = mode.filter(|m| self.current_mode_id.as_ref() != Some(m)) {
            set_mode(self, backend, &mode).await;
        }
    }
}

/// A side question is answered: close its session and take it out of the conversation list.
pub async fn finish_btw(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(id) = app.finished_btw.take() else {
        return;
    };
    let backend = Arc::clone(backend);
    let is_demo = app.is_demo;
    tokio::spawn(async move {
        let close = backend.close_session(&id);
        let _ = tokio::time::timeout(Duration::from_secs(3), close).await;
        if !is_demo {
            delete_in_background(&[id]);
        }
    });
}

/// agy saves a conversation as soon as it is opened. Delete those xagy opened but nobody used,
/// except the one on screen.
pub async fn delete_unused_sessions(backend: &dyn AcpBackend, keep: Option<&str>) {
    let mut unused = backend.take_unused_sessions(keep).await;
    if unused.is_empty() {
        return;
    }
    // Another window may have used it. Only conversations with messages are listed.
    let list = backend.list_sessions("");
    match tokio::time::timeout(Duration::from_secs(5), list).await {
        Ok(Ok(used)) => unused.retain(|id| used.iter().all(|s| s.session_id != *id)),
        _ => {
            for id in unused {
                backend.add_unused_session(&id).await;
            }
            return;
        }
    }
    for id in &unused {
        let close = backend.close_session(id);
        let _ = tokio::time::timeout(Duration::from_secs(2), close).await;
    }
    delete_in_background(&unused);
}
