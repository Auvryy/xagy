use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, EventStream, KeyEventKind,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode,
    enable_raw_mode,
};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::{mpsc, oneshot};

use xagy::acp::protocol::{
    InitializeResult, SessionStateInit, SessionSummary, SessionUpdate, is_sign_in_error,
};
use xagy::acp::{AcpBackend, BackendEvent, MockAcpBackend, PendingAcpBackend};
use xagy::app::actions::{
    handle_key_event, handle_mouse_input, handle_paste_event, restore_last_model,
    restore_session_model,
};
use xagy::app::agy_data::{
    agy_program, clear_cached_usage, delete_in_background, find_on_path, remember_agy,
    resolve_command,
};
use xagy::app::agy_settings::AgySettings;
use xagy::app::commands::split_args;
use xagy::app::editing;
use xagy::app::files::full_path;
use xagy::app::image_store::{draft_images_root, session_images_root};
use xagy::app::models::{load_agy_orchestrator_settings, read_settings_model_name};
use xagy::app::notify;
use xagy::app::requests;
use xagy::app::run_command::{
    apply_effort, apply_start_mode, delete_unused_sessions, finish_btw, follow_cd,
};
use xagy::app::send::{leave_session, open_now, send_queued};
use xagy::app::session_list::unix_seconds;
use xagy::app::state::{ActiveModal, AppState, Job, Turn, UiAsyncEvent};
use xagy::app::status::window_title;
use xagy::app::tools::{artifacts, hooks, tasks};
use xagy::app::vim::{self, VimMode};
use xagy::config::{Config, ThemeMode};
use xagy::setup;
use xagy::theme::AccentWatcher;
use xagy::ui;
use xagy::ui::clipboard::{supports_kitty_graphics, write_kitty_clear, write_kitty_image};

#[derive(Debug, Parser)]
#[command(
    name = "xagy",
    version,
    about = "Alternative TUI for Antigravity CLI (agy) with side panels, a diff view, themes and vim mode"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Continue the most recent conversation in this folder
    #[arg(short = 'c', long = "continue", conflicts_with = "session")]
    continue_last: bool,

    /// Send this prompt right away
    #[arg(short = 'i', long, value_name = "TEXT")]
    prompt: Option<String>,

    /// Model for this run, by name or ID (see `agy models`)
    #[arg(long, value_name = "MODEL")]
    model: Option<String>,

    /// Thinking level for this run, such as low or high
    #[arg(long, value_name = "LEVEL")]
    effort: Option<String>,

    /// Agent mode for this run, such as default, accept-edits, auto or plan
    #[arg(long, value_name = "MODE")]
    mode: Option<String>,

    /// Custom agent to use (see `agy agents`)
    #[arg(long, value_name = "NAME")]
    agent: Option<String>,

    /// Add a folder to the workspace (repeatable)
    #[arg(long, value_name = "DIR")]
    add_dir: Vec<PathBuf>,

    /// Open a project by ID or name for this session
    #[arg(long, value_name = "PROJECT")]
    project: Option<String>,

    /// Create a new project for the current folder and start in it
    #[arg(long, value_name = "NAME")]
    new_project: Option<String>,

    /// Session-only settings override (JSON object or path to JSON file, never saved)
    #[arg(long, value_name = "JSON_OR_PATH")]
    settings: Option<String>,

    /// Start agy Remote Control on startup (login-scoped unless --remote-control-persist is set)
    #[arg(long)]
    remote_control: bool,

    /// Register Remote Control as a persistent OS service (survives logout/reboot)
    #[arg(long)]
    remote_control_persist: bool,

    /// Machine name shown in Antigravity Mobile and Web Remote Control
    #[arg(long, value_name = "NAME")]
    remote_control_name: Option<String>,

    /// Run cloud Remote Agents directly via agy
    #[arg(long)]
    remote_agent: bool,

    /// Launch agy local Web UI (--hub)
    #[arg(long)]
    hub: bool,

    /// Port for the local Web UI in --hub mode
    #[arg(long, value_name = "PORT")]
    hub_port: Option<u16>,

    /// Try xagy with made-up answers, without agy
    #[arg(long)]
    demo: bool,

    /// Resume a conversation by ID
    #[arg(
        short = 'r',
        long,
        visible_alias = "resume",
        visible_alias = "conversation",
        value_name = "SESSION_ID"
    )]
    session: Option<String>,

    /// Working folder (default: the current one)
    #[arg(long, value_name = "DIR")]
    cwd: Option<PathBuf>,

    /// Where the colors come from
    #[arg(long, value_enum)]
    theme: Option<ThemeMode>,

    /// Start with the side panels closed
    #[arg(long)]
    no_sidebar: bool,

    /// Program to start instead of `agy`
    #[arg(long, value_name = "CMD")]
    backend_cmd: Option<String>,

    /// Pass --dangerously-skip-permissions to the agent (for this run only)
    #[arg(long)]
    dangerously_skip_permissions: bool,

    /// Pass --sandbox to the agent
    #[arg(long)]
    sandbox: bool,

    /// Use a solid background instead of the terminal's own
    #[arg(long)]
    solid: bool,

    /// Solid background color for this run (preset name or #rrggbb)
    #[arg(long, value_name = "COLOR")]
    background: Option<String>,

    /// Print one frame of the demo as text and exit
    #[arg(long)]
    snapshot: bool,

    /// Width for --snapshot
    #[arg(long, default_value_t = 130)]
    width: u16,

    /// Height for --snapshot
    #[arg(long, default_value_t = 36)]
    height: u16,

    /// Create the config file with the defaults and exit
    #[arg(long)]
    init_config: bool,

    /// Check the connection to the agent without sending a prompt, and exit
    #[arg(long)]
    smoke_test: bool,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// Check for problems and how to fix them
    Doctor,
    /// Sign in to agy, or switch account
    Login {
        /// Sign in from the terminal without opening a browser
        #[arg(long)]
        no_browser: bool,
        /// Check whether you are signed in (exits 0 if signed in, 1 otherwise)
        #[arg(long)]
        status: bool,
    },
    /// Sign out of agy
    Logout,
    /// Pass through to `agy remote-control`
    #[command(name = "remote-control", disable_help_flag = true)]
    RemoteControl {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Pass through to `agy agentview`
    #[command(disable_help_flag = true)]
    Agentview {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Pass through to `agy server`
    #[command(disable_help_flag = true)]
    Server {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("\n{e:#}\n\nTo check for problems, run: xagy doctor");
            std::process::ExitCode::FAILURE
        }
    }
}

const OK: std::process::ExitCode = std::process::ExitCode::SUCCESS;

async fn run(cli: Cli) -> Result<std::process::ExitCode> {
    if cli.init_config {
        let path = Config::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if path.exists() {
            println!("Config already exists at {}", path.display());
        } else {
            fs::write(&path, Config::default_toml())?;
            println!("Wrote default config to {}", path.display());
        }
        return Ok(OK);
    }

    let mut config = match Config::load() {
        Ok(c) => c,
        // The doctor has to run with a broken config too, to repair it
        Err(_) if matches!(cli.command, Some(Command::Doctor)) => Config::default(),
        Err(e) => return Err(e),
    };
    let file_config = config.clone();
    if let Some(mode) = cli.theme {
        config.theme.mode = mode;
    }
    if cli.solid {
        config.theme.glass = false;
    }
    if let Some(ref bg) = cli.background {
        let Some(spec) = xagy::config::parse_background_spec(bg) else {
            anyhow::bail!(
                "Unknown background {bg:?}. Use a preset (auto, pitch-black, midnight, obsidian, slate, paper…) or #rrggbb hex."
            );
        };
        if config.theme.mode == ThemeMode::Ansi {
            config.theme.mode = ThemeMode::Dark;
        }
        config.theme.glass = false;
        config.theme.background = spec.canonical_string();
    }
    if let Some(ref cmd) = cli.backend_cmd {
        config.backend.command = cmd.clone();
    }
    if cli.dangerously_skip_permissions {
        config.backend.dangerously_skip_permissions = true;
    }
    if cli.sandbox {
        config.backend.sandbox = true;
    }

    if let Some(agent) = &cli.agent {
        config
            .backend
            .args
            .extend(["--agent".to_string(), agent.clone()]);
    }
    remember_agy(&config.backend.command);

    match cli.command {
        Some(Command::Doctor) => {
            let fine = setup::doctor(&config.backend).await;
            return Ok(if fine {
                OK
            } else {
                std::process::ExitCode::FAILURE
            });
        }
        Some(Command::Login { no_browser, status }) => {
            if status {
                let ok = setup::login_status(&config.backend).await?;
                return Ok(if ok {
                    OK
                } else {
                    std::process::ExitCode::FAILURE
                });
            }
            setup::login_with_options(&config.backend, no_browser).await?;
            return Ok(OK);
        }
        Some(Command::Logout) => {
            setup::logout(&config.backend).await?;
            println!("Signed out");
            return Ok(OK);
        }
        Some(Command::RemoteControl { args }) => {
            if cli.demo || cli.snapshot {
                anyhow::bail!("`xagy remote-control` cannot be combined with --demo or --snapshot");
            }
            let mut full = vec!["remote-control".to_string()];
            full.extend(args);
            return delegate_to_agy(&full, cli.cwd.as_deref()).await;
        }
        Some(Command::Agentview { args }) => {
            if cli.demo || cli.snapshot {
                anyhow::bail!("`xagy agentview` cannot be combined with --demo or --snapshot");
            }
            let mut full = vec!["agentview".to_string()];
            full.extend(args);
            return delegate_to_agy(&full, cli.cwd.as_deref()).await;
        }
        Some(Command::Server { args }) => {
            if cli.demo || cli.snapshot {
                anyhow::bail!("`xagy server` cannot be combined with --demo or --snapshot");
            }
            let mut full = vec!["server".to_string()];
            full.extend(args);
            return delegate_to_agy(&full, cli.cwd.as_deref()).await;
        }
        None => {}
    }

    if cli.hub_port.is_some() && !cli.hub {
        anyhow::bail!("--hub-port requires --hub");
    }
    if (cli.remote_agent || cli.hub) && !cli.demo && !cli.snapshot {
        if cli.remote_control_persist || cli.remote_control_name.is_some() {
            anyhow::bail!(
                "--remote-control-persist and --remote-control-name cannot be combined with --remote-agent or --hub"
            );
        }
        let args = build_agy_passthrough_args(&cli);
        return delegate_to_agy(&args, cli.cwd.as_deref()).await;
    }
    if let Some(ref raw) = cli.remote_control_name
        && !cli.demo
        && !cli.snapshot
    {
        xagy::app::tools::remote::validate_name(raw).map_err(|msg| anyhow::anyhow!("{msg}"))?;
    }

    let chosen_dir = cli.cwd.is_some();
    let find_dir = |dir: &std::path::Path| {
        full_path(dir).with_context(|| format!("No such folder: {}", dir.display()))
    };
    let session_settings_override = if let Some(spec) = &cli.settings {
        let raw = if spec.trim_start().starts_with('{') {
            spec.clone()
        } else {
            fs::read_to_string(spec)
                .with_context(|| format!("Could not read --settings file {spec}"))?
        };
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .with_context(|| "Invalid JSON passed to --settings (expected a JSON object)")?;
        let obj = parsed
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("--settings must be a JSON object"))?;
        Some(obj.clone())
    } else {
        None
    };

    let cwd = match cli.cwd {
        Some(dir) => find_dir(&dir)?,
        None => std::env::current_dir()?,
    };
    let mut extra_dirs = Vec::new();
    for dir in &cli.add_dir {
        extra_dirs.push(find_dir(dir)?.to_string_lossy().into_owned());
    }
    let cwd_str = cwd.to_string_lossy().to_string();

    if cli.smoke_test {
        let (backend, init, _rx) = setup::connect(&config.backend).await?;
        let sessions = backend.list_sessions(&cwd_str).await?;
        let new_s = backend.new_session(&cwd_str).await?;
        backend.close_session(&new_s.session_id).await?;
        delete_unused_sessions(&backend, None).await;
        println!(
            "SMOKE_TEST_OK agent={} proto={} sessions={} new_session={}",
            init.agent_info
                .as_ref()
                .map_or("unknown", |a| a.name.as_str()),
            init.protocol_version,
            sessions.len(),
            new_s.session_id
        );
        return Ok(OK);
    }

    let offline = cli.demo || cli.snapshot;
    let mut app = AppState::new(config.clone(), cwd_str.clone());
    app.sidebar_open &= !cli.no_sidebar;
    app.extra_dirs = extra_dirs.clone();
    app.start_mode = cli.mode;
    app.config_before_flags = Some((file_config, config));
    app.is_demo = offline;
    if app.is_demo {
        // The demo must not change anyone's real settings
        app.config_save_path = None;
        app.last_model_path = None;
        app.favorites_path = None;
        app.orch_settings_path = None;
        app.usage_cache_path = None;
        app.draft_images_dir = None;
        app.session_images_dir = None;
        app.agy_settings = AgySettings::load(None, None);
    }
    if let Some(overrides) = session_settings_override {
        for (k, v) in overrides {
            app.agy_settings.values.insert(k, v);
        }
    }
    app.kitty_graphics = !cli.snapshot && supports_kitty_graphics();
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<UiAsyncEvent>();
    app.ui_tx = Some(ui_tx);
    if !offline {
        if cli.remote_control || cli.remote_control_persist || cli.remote_control_name.is_some() {
            let persist = cli.remote_control_persist;
            let requested_name = cli.remote_control_name.clone();
            let rc_gen = app.remote_control_gen;
            let mut start_args = vec!["remote-control".to_string(), "start".to_string()];
            if !persist {
                start_args.push("--session".to_string());
            }
            if let Some(name) = requested_name.as_deref() {
                start_args.push("--name".to_string());
                start_args.push(name.trim().to_string());
            }
            app.spawn(async move {
                let start_res = xagy::app::agy_data::run_agy(&start_args, false).await;
                let (ok, msg, status_text) = match start_res {
                    Ok(out) => {
                        let status_args = ["remote-control", "status"].map(str::to_string);
                        let st = xagy::app::agy_data::run_agy(&status_args, false)
                            .await
                            .unwrap_or_default();
                        (true, out, st)
                    }
                    Err(e) => (false, e, String::new()),
                };
                Some(move |app: &mut AppState| {
                    if app.remote_control_gen != rc_gen {
                        return;
                    }
                    if ok {
                        let has_status = status_text.contains("Daemon status:");
                        if has_status {
                            let parsed = xagy::app::tools::remote::parse_status(&status_text);
                            app.remote_control_active = parsed.active;
                            if parsed.active {
                                app.remote_control_persistent = Some(persist);
                            }
                            if parsed.instance_name.is_some() || !parsed.active {
                                app.remote_control_name = parsed.instance_name;
                            }
                            if parsed.active {
                                let label = app.remote_control_name.as_deref().unwrap_or("active");
                                app.set_toast(format!("Remote Control ready ({label})"));
                            } else {
                                app.set_toast("Remote Control daemon is not active");
                            }
                        } else if let Some(line) = msg.lines().find(|l| !l.trim().is_empty()) {
                            app.set_toast(line.trim().to_string());
                        } else {
                            app.set_toast("Remote Control started (status unavailable)");
                        }
                    } else {
                        let first = msg
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("unknown error");
                        app.set_toast(format!("Remote Control failed: {}", first.trim()));
                    }
                })
            });
        } else {
            xagy::app::tools::remote::refresh_status_background(&app);
        }
    }

    let (mut backend, mut backend_rx, startup_rx, startup_handle, start_opts): (
        Arc<dyn AcpBackend>,
        _,
        _,
        _,
        _,
    ) = if offline {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mock = MockAcpBackend::new(tx);
        let init = mock.initialize().await?;
        if let Some(info) = init.agent_info {
            app.agent_name = info.name;
        }
        let backend: Arc<dyn AcpBackend> = Arc::new(mock);
        app.agy_server = backend.local_server();
        if cli.demo {
            let sess = backend.load_session("demo-session-001", &cwd_str).await?;
            app.apply_session_init(sess, false);
            app.session_title = "Demo session".to_string();
            while let Ok(ev) = rx.try_recv() {
                app.handle_backend_event(ev);
            }
            app.refresh_usage(0);
        } else {
            let sess = backend.new_session(&cwd_str).await?;
            app.apply_session_init(sess, true);
        }
        (backend, rx, None, None, StartOptions::default())
    } else {
        setup::check_command(&app.config.backend)?;
        app.connecting = true;
        app.draft_images_dir = draft_images_root();
        app.session_images_dir = session_images_root();
        app.orch_config = load_agy_orchestrator_settings(app.orch_settings_path.as_deref());
        app.load_cached_usage();
        app.load_draft_images();
        let (pending, rx) = PendingAcpBackend::new();
        let backend: Arc<dyn AcpBackend> = Arc::new(pending);
        let (startup_tx, startup_rx) = oneshot::channel();
        let backend_cfg = app.config.backend.clone();
        let task_cwd = cwd_str.clone();
        let task_session = cli.session;
        let task_continue = cli.continue_last;
        let handle = tokio::spawn(async move {
            let outcome = start_backend(
                &backend_cfg,
                extra_dirs,
                &task_cwd,
                chosen_dir,
                task_session,
                task_continue,
            )
            .await;
            let _ = startup_tx.send(outcome);
        });
        (
            backend,
            rx,
            Some(startup_rx),
            Some(AbortOnDrop(Some(handle))),
            StartOptions {
                model: cli.model,
                effort: cli.effort,
                project: cli.project,
                new_project: cli.new_project,
            },
        )
    };

    if cli.snapshot {
        let test_backend = ratatui::backend::TestBackend::new(cli.width, cli.height);
        let mut term = Terminal::new(test_backend)?;
        term.draw(|f| ui::draw(f, &mut app))?;
        let buf = term.backend().buffer();
        for y in 0..cli.height {
            let mut line = String::new();
            for x in 0..cli.width {
                line.push_str(buf[(x, y)].symbol());
            }
            println!("{line}");
        }
        return Ok(OK);
    }

    if let Some(text) = cli.prompt.filter(|t| !t.trim().is_empty()) {
        app.queued.push(text.into());
        if !app.connecting {
            while let Ok(ev) = backend_rx.try_recv() {
                app.handle_backend_event(ev);
            }
            send_queued(&mut app, &backend).await;
        }
    }

    app.index_files();

    // Terminal setup with panic-safe cleanup
    install_panic_hook();
    let mut terminal = setup_terminal()?;

    let res = run_event_loop(
        &mut terminal,
        &mut app,
        &mut backend,
        &mut backend_rx,
        &mut ui_rx,
        startup_rx,
        startup_handle,
        start_opts,
    )
    .await;

    tasks::stop_all(&mut app);
    // Before anything that can fail: the terminal may be gone
    delete_unused_sessions(backend.as_ref(), None).await;
    if !app.is_demo {
        delete_in_background(app.btw.take().map(|b| b.session_id).as_slice());
    }
    backend.shutdown().await;
    restore_terminal(&mut terminal)?;
    res?;
    if !app.is_demo
        && app.has_chat()
        && let Some(id) = &app.session_id
    {
        println!("Resume this conversation with: xagy -r {id}");
    }
    Ok(OK)
}

struct StartupReady {
    backend: Arc<dyn AcpBackend>,
    events: mpsc::UnboundedReceiver<BackendEvent>,
    init: InitializeResult,
    first: First,
}

enum StartupOutcome {
    Ready(Box<StartupReady>),
    NeedsSignIn,
    Failed(anyhow::Error),
}

#[derive(Default)]
struct StartOptions {
    model: Option<String>,
    effort: Option<String>,
    project: Option<String>,
    new_project: Option<String>,
}

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);

impl AbortOnDrop {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

async fn start_backend(
    cfg: &xagy::config::BackendConfig,
    extra_dirs: Vec<String>,
    cwd: &str,
    chosen_dir: bool,
    session: Option<String>,
    continue_last: bool,
) -> StartupOutcome {
    let (stdio, init, events) = match setup::connect(cfg).await {
        Ok(res) => res,
        Err(e) if is_sign_in_error(&format!("{e:#}")) => return StartupOutcome::NeedsSignIn,
        Err(e) => return StartupOutcome::Failed(e),
    };
    stdio.set_extra_dirs(extra_dirs).await;
    let backend: Arc<dyn AcpBackend> = Arc::new(stdio);
    match open_first_session(backend.as_ref(), cwd, chosen_dir, session, continue_last).await {
        Ok(first) => StartupOutcome::Ready(Box::new(StartupReady {
            backend,
            events,
            init,
            first,
        })),
        Err(e) if is_sign_in_error(&format!("{e:#}")) => StartupOutcome::NeedsSignIn,
        Err(e) => StartupOutcome::Failed(e),
    }
}

/// Model, thinking level and mode given on the command line. Not saved.
async fn apply_start_options(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    model: Option<String>,
    effort: Option<String>,
    is_new: bool,
) -> Result<()> {
    if let Some(wanted) = model {
        let found = app
            .models
            .iter()
            .find(|m| m.model_id == wanted || m.name.eq_ignore_ascii_case(&wanted))
            .map(|m| m.model_id.clone());
        let Some(id) = found else {
            let names: Vec<&str> = app.models.iter().map(|m| m.model_id.as_str()).collect();
            anyhow::bail!("Unknown model: {wanted}\nAvailable: {}", names.join(", "));
        };
        if let Some(sid) = app.session_id.clone() {
            backend.set_model(&sid, &id).await?;
            app.start_model = Some(id.clone());
            app.current_model_id = Some(id);
        }
    }
    if let Some(level) = effort {
        apply_effort(app, backend, &level, false).await;
    }
    if is_new || app.start_mode.is_some() {
        apply_start_mode(app, backend).await;
    }
    Ok(())
}

/// The first conversation on screen.
struct First {
    init: SessionStateInit,
    /// The past conversation it continues.
    past: Option<SessionSummary>,
    is_new: bool,
}

/// Open the conversation the user asked for, in its own folder if no other is given.
async fn open_first_session(
    backend: &dyn AcpBackend,
    cwd: &str,
    chosen_dir: bool,
    session: Option<String>,
    continue_last: bool,
) -> Result<First> {
    let wanted = match (session, continue_last) {
        (_, true) => backend
            .list_sessions(cwd)
            .await?
            .into_iter()
            .filter(|s| s.cwd == cwd)
            .max_by_key(|s| s.updated_at.as_deref().and_then(unix_seconds))
            .map(|s| (s.session_id.clone(), Some(s))),
        (Some(id), _) => {
            let list = backend.list_sessions("").await.unwrap_or_default();
            let past = list.into_iter().find(|s| s.session_id == id);
            Some((id, past))
        }
        (None, _) => None,
    };
    let Some((id, mut past)) = wanted else {
        return Ok(First {
            init: backend.new_session(cwd).await?,
            past: None,
            is_new: true,
        });
    };
    if let Some(past) = past.as_mut()
        && (chosen_dir || !std::path::Path::new(&past.cwd).is_dir())
    {
        past.cwd = cwd.to_string();
    }
    let dir = past.as_ref().map_or(cwd, |p| p.cwd.as_str());
    Ok(First {
        init: backend.load_session(&id, dir).await?,
        past,
        is_new: false,
    })
}

struct Connection {
    backend: Arc<dyn AcpBackend>,
    events: mpsc::UnboundedReceiver<BackendEvent>,
}

async fn connect(app: &AppState) -> Result<Connection> {
    let (backend, _init, events) = setup::connect(&app.config.backend).await?;
    backend.set_extra_dirs(app.extra_dirs.clone()).await;
    Ok(Connection {
        backend: Arc::new(backend),
        events,
    })
}

/// Start agy again and reopen a conversation, usually the one that was on screen.
async fn reconnect(
    app: &mut AppState,
    backend: &mut Arc<dyn AcpBackend>,
    backend_rx: &mut mpsc::UnboundedReceiver<BackendEvent>,
    other: Option<String>,
) -> Result<()> {
    if app.is_demo {
        return Ok(());
    }
    // Two agys must not write to the same conversation
    leave_session(app, backend).await;
    let (model, mode) = (app.current_model_id.clone(), app.current_mode_id.clone());
    let side = app.btw.take().map(|b| b.session_id);
    delete_unused_sessions(backend.as_ref(), None).await;
    backend.shutdown().await;
    app.agent_lost = Some("agy stopped".to_string());
    delete_in_background(side.as_slice());

    let conn = connect(app).await?;
    let wanted = other.or_else(|| app.session_id.clone().filter(|_| app.has_chat()));
    let (opened, problem) = match &wanted {
        Some(id) => match conn.backend.load_session(id, &app.cwd).await {
            Ok(init) => (init, None),
            Err(e) if is_sign_in_error(&e.to_string()) => return Err(e),
            // The chat stays on screen, but agy starts from nothing
            Err(e) => (conn.backend.new_session(&app.cwd).await?, Some(e)),
        },
        None => (conn.backend.new_session(&app.cwd).await?, None),
    };
    *backend = conn.backend;
    app.agy_server = backend.local_server();
    *backend_rx = conn.events;
    app.agent_lost = None;
    app.last_error = None;
    app.opened_sessions.clear();
    // The history follows as events
    app.apply_session_init(opened, problem.is_none());
    if let Some(e) = problem {
        app.turns.push(Turn::Notice(format!(
            "This is a new conversation now. agy could not open the old one again: {e}"
        )));
    }
    app.restore_choices(backend, model, mode).await;
    Ok(())
}

/// Run a program that takes over the terminal.
async fn run_in_terminal(program: PathBuf, args: &[String], cwd: &str) -> Result<()> {
    let name = program.display().to_string();
    tokio::process::Command::new(program)
        .args(args)
        .current_dir(cwd)
        .status()
        .await
        .with_context(|| format!("Could not start {name}"))?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EditorLaunch {
    Terminal { program: PathBuf, args: Vec<String> },
    Gui { program: PathBuf, args: Vec<String> },
    SystemOpener,
}

fn has_gui_display() -> bool {
    if cfg!(target_os = "macos") || cfg!(windows) {
        return true;
    }
    let has = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    has("WAYLAND_DISPLAY") || has("DISPLAY")
}

fn is_gui_opener(program: &std::path::Path) -> bool {
    let name = program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    matches!(
        name.as_str(),
        "code"
            | "code-insiders"
            | "codium"
            | "cursor"
            | "windsurf"
            | "antigravity"
            | "zed"
            | "zeditor"
            | "subl"
            | "kate"
            | "gedit"
            | "gnome-text-editor"
            | "notepad"
            | "notepad++"
            | "thunar"
            | "dolphin"
            | "nautilus"
            | "nemo"
            | "pcmanfm"
            | "pcmanfm-qt"
            | "caja"
            | "explorer"
            | "kitty"
            | "alacritty"
            | "wezterm"
            | "ghostty"
            | "foot"
            | "konsole"
            | "gnome-terminal"
            | "xfce4-terminal"
            | "wt"
    )
}

fn is_terminal_wrapper(program: &std::path::Path) -> bool {
    let name = program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    matches!(
        name.as_str(),
        "kitty" | "alacritty" | "wezterm" | "ghostty" | "foot" | "konsole"
    )
}

fn supports_wait_flag(program: &std::path::Path) -> bool {
    let name = program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    matches!(
        name.as_str(),
        "code"
            | "code-insiders"
            | "codium"
            | "cursor"
            | "windsurf"
            | "antigravity"
            | "zed"
            | "zeditor"
            | "subl"
    )
}

fn has_wait_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == "--wait" || a == "-w")
}

fn git_core_editor(cwd: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["config", "--get", "core.editor"])
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!val.is_empty()).then_some(val)
}

fn detect_default_editor() -> Option<String> {
    let candidates: &[&str] = if has_gui_display() {
        &[
            "antigravity",
            "code",
            "code-insiders",
            "cursor",
            "zed",
            "zeditor",
            "windsurf",
            "codium",
            "subl",
            "hx",
            "helix",
            "nvim",
            "vim",
            "nano",
            "micro",
            "emacs",
            "kate",
            "gedit",
            "gnome-text-editor",
            "notepad++",
            "vi",
            "notepad",
        ]
    } else {
        &["nvim", "vim", "nano", "hx", "helix", "micro", "emacs", "vi"]
    };
    candidates
        .iter()
        .find(|cmd| find_on_path(cmd).is_some())
        .map(|cmd| (*cmd).to_string())
}

fn resolve_command_launch(
    command: &str,
    file: &std::path::Path,
    line: Option<usize>,
    for_prompt_edit: bool,
) -> Result<EditorLaunch> {
    // A path with spaces, or a command with arguments
    let mut parts = if std::path::Path::new(command).is_file() {
        vec![command.to_string()]
    } else {
        split_args(command)
    };
    if parts.is_empty() {
        anyhow::bail!("No editor is set");
    }
    let program = resolve_command(&parts.remove(0));
    let gui = is_gui_opener(&program);
    let waited = has_wait_flag(&parts);
    if for_prompt_edit && gui && supports_wait_flag(&program) && !waited {
        parts.push("--wait".to_string());
    }
    let target_prog = if is_terminal_wrapper(&program) {
        parts
            .iter()
            .rev()
            .find(|a| !a.starts_with('-'))
            .map(PathBuf::from)
            .unwrap_or_else(|| program.clone())
    } else {
        program.clone()
    };
    parts.extend(editor_args(&target_prog, file, line));

    if !for_prompt_edit && gui && !waited && has_gui_display() {
        Ok(EditorLaunch::Gui {
            program,
            args: parts,
        })
    } else {
        Ok(EditorLaunch::Terminal {
            program,
            args: parts,
        })
    }
}

fn resolve_editor(
    app: &AppState,
    file: &std::path::Path,
    line: Option<usize>,
    for_prompt_edit: bool,
) -> Result<EditorLaunch> {
    let configured = app.agy_settings.text("editor");
    let command = Some(configured)
        .filter(|e| !e.is_empty() && e != "auto")
        .or_else(|| std::env::var("VISUAL").ok().filter(|e| !e.is_empty()))
        .or_else(|| std::env::var("EDITOR").ok().filter(|e| !e.is_empty()))
        .or_else(|| std::env::var("GIT_EDITOR").ok().filter(|e| !e.is_empty()))
        .or_else(|| git_core_editor(&app.cwd))
        .or_else(detect_default_editor);

    let Some(command) = command else {
        if !for_prompt_edit && has_gui_display() {
            return Ok(EditorLaunch::SystemOpener);
        }
        anyhow::bail!("No editor found. Set $EDITOR or configure editor in /settings.");
    };

    resolve_command_launch(&command, file, line, for_prompt_edit)
}

fn spawn_gui_editor(program: &std::path::Path, args: &[String], cwd: &str) -> Result<()> {
    let name = program.display().to_string();
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("Could not start {name}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

async fn run_editor_launch(
    app: &mut AppState,
    launch: EditorLaunch,
    file: &std::path::Path,
    for_prompt_edit: bool,
) -> Result<()> {
    let filename = file
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| file.display().to_string());
    match launch {
        EditorLaunch::Terminal { program, args } => {
            if let Err(err) = run_in_terminal(program, &args, &app.cwd).await {
                if !for_prompt_edit && xagy::app::shell::open_link(&file.to_string_lossy()) {
                    app.set_toast(format!("Opened {filename}"));
                    return Ok(());
                }
                return Err(err);
            }
        }
        EditorLaunch::Gui { program, args } => {
            let ed_name = program
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("editor")
                .to_string();
            if let Err(err) = spawn_gui_editor(&program, &args, &app.cwd) {
                if xagy::app::shell::open_link(&file.to_string_lossy()) {
                    app.set_toast(format!("Opened {filename}"));
                    return Ok(());
                }
                return Err(err);
            }
            app.set_toast(format!("Opened {filename} in {ed_name}"));
        }
        EditorLaunch::SystemOpener => {
            let target = file.to_string_lossy();
            if xagy::app::shell::open_link(&target) {
                app.set_toast(format!("Opened {filename}"));
            } else {
                anyhow::bail!("No editor found. Set $EDITOR or configure editor in /settings.");
            }
        }
    }
    Ok(())
}

async fn open_editor(
    app: &mut AppState,
    file: &std::path::Path,
    line: Option<usize>,
    for_prompt_edit: bool,
) -> Result<()> {
    let launch = resolve_editor(app, file, line, for_prompt_edit)?;
    run_editor_launch(app, launch, file, for_prompt_edit).await
}

/// The file for this editor, at the line if the editor is known to support it.
fn editor_args(
    program: &std::path::Path,
    file: &std::path::Path,
    line: Option<usize>,
) -> Vec<String> {
    let path = file.to_string_lossy().into_owned();
    let Some(line) = line else {
        return vec![path];
    };
    let name = program.file_stem().unwrap_or_default().to_string_lossy();
    match name.to_lowercase().as_str() {
        "vi" | "vim" | "nvim" | "view" | "nano" | "emacs" | "emacsclient" | "kak" | "micro"
        | "ne" | "joe" | "gedit" | "gnome-text-editor" => vec![format!("+{line}"), path],
        "hx" | "helix" | "zed" | "zeditor" | "subl" => vec![format!("{path}:{line}")],
        "kate" => vec!["-l".to_string(), line.to_string(), path],
        "notepad++" => vec![format!("-n{line}"), path],
        "code" | "code-insiders" | "codium" | "cursor" | "windsurf" | "antigravity" => {
            vec!["-g".to_string(), format!("{path}:{line}")]
        }
        _ => vec![path],
    }
}

/// Forward a subcommand or standalone mode directly to `agy` while preserving stdio & exit code.
async fn delegate_to_agy(
    args: &[String],
    cwd: Option<&std::path::Path>,
) -> Result<std::process::ExitCode> {
    let program = agy_program();
    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let status = cmd
        .status()
        .await
        .with_context(|| format!("Could not start {}", program.display()))?;
    let code = status.code().and_then(|c| u8::try_from(c).ok()).map_or(
        std::process::ExitCode::FAILURE,
        std::process::ExitCode::from,
    );
    Ok(code)
}

fn build_agy_passthrough_args(cli: &Cli) -> Vec<String> {
    let mut args = Vec::new();
    if cli.remote_agent {
        args.push("--remote-agent".to_string());
    }
    if cli.hub {
        args.push("--hub".to_string());
    }
    if let Some(port) = cli.hub_port {
        args.push("--hub-port".to_string());
        args.push(port.to_string());
    }
    if cli.continue_last {
        args.push("--continue".to_string());
    }
    if let Some(ref sid) = cli.session {
        args.push("--conversation".to_string());
        args.push(sid.clone());
    }
    if let Some(ref model) = cli.model {
        args.push("--model".to_string());
        args.push(model.clone());
    }
    if let Some(ref effort) = cli.effort {
        args.push("--effort".to_string());
        args.push(effort.clone());
    }
    if let Some(ref mode) = cli.mode {
        args.push("--mode".to_string());
        args.push(mode.clone());
    }
    if let Some(ref agent) = cli.agent {
        args.push("--agent".to_string());
        args.push(agent.clone());
    }
    if let Some(ref project) = cli.project {
        args.push("--project".to_string());
        args.push(project.clone());
    }
    if let Some(ref name) = cli.new_project {
        args.push("--new-project".to_string());
        args.push(name.clone());
    }
    if let Some(ref settings) = cli.settings {
        args.push("--settings".to_string());
        args.push(settings.clone());
    }
    for dir in &cli.add_dir {
        args.push("--add-dir".to_string());
        args.push(dir.to_string_lossy().into_owned());
    }
    if cli.remote_control {
        args.push("--remote-control".to_string());
    }
    if cli.sandbox {
        args.push("--sandbox".to_string());
    }
    if cli.dangerously_skip_permissions {
        args.push("--dangerously-skip-permissions".to_string());
    }
    if let Some(ref prompt) = cli.prompt {
        args.push("-i".to_string());
        args.push(prompt.clone());
    }
    args
}

fn is_truthy_flag_val(val: &str) -> bool {
    !matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "false" | "0" | "no" | "off"
    )
}

fn flag_takes_value(flag: &str) -> bool {
    matches!(
        flag,
        "-i" | "--prompt"
            | "--model"
            | "--effort"
            | "--mode"
            | "--agent"
            | "--project"
            | "--new-project"
            | "--settings"
            | "--add-dir"
            | "--remote-control-name"
            | "-r"
            | "--resume"
            | "--conversation"
            | "--cwd"
            | "--hub-port"
            | "--log-file"
            | "--output-format"
            | "--input-format"
            | "--json-schema"
            | "--print-timeout"
    )
}

fn is_standalone_agy_mode(extra_args: &[String]) -> bool {
    let mut i = 0;
    let mut saw_positional = false;
    while i < extra_args.len() {
        let arg = extra_args[i].as_str();
        if arg == "--" {
            break;
        }
        if arg == "--remote-agent" || arg == "--hub" || arg == "--hub-port" {
            return true;
        }
        if let Some(val) = arg.strip_prefix("--remote-agent=") {
            if is_truthy_flag_val(val) {
                return true;
            }
            i += 1;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--hub=") {
            if is_truthy_flag_val(val) {
                return true;
            }
            i += 1;
            continue;
        }
        if arg.starts_with("--hub-port=") {
            return true;
        }
        if flag_takes_value(arg) {
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            i += 1;
            continue;
        }
        if !saw_positional {
            saw_positional = true;
            if matches!(arg, "agentview" | "server" | "remote-control") {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn is_live_remote_control(extra_args: &[String]) -> bool {
    let mut i = 0;
    while i < extra_args.len() {
        let arg = extra_args[i].as_str();
        if arg == "--" {
            break;
        }
        if arg == "--remote-control" {
            return true;
        }
        if let Some(val) = arg.strip_prefix("--remote-control=") {
            if is_truthy_flag_val(val) {
                return true;
            }
            i += 1;
            continue;
        }
        if flag_takes_value(arg) {
            i += 2;
            continue;
        }
        i += 1;
    }
    false
}

/// Do a job that needs the normal terminal. xagy's screen is already closed.
async fn run_job(
    app: &mut AppState,
    backend: &mut Arc<dyn AcpBackend>,
    backend_rx: &mut mpsc::UnboundedReceiver<BackendEvent>,
    job: Job,
) -> Result<()> {
    let cfg = app.config.backend.clone();
    match job {
        Job::Reconnect => {
            reconnect(app, backend, backend_rx, None).await?;
            app.set_toast("agy is running");
        }
        Job::Open(open) => open_now(app, backend, open).await,
        Job::OpenAgy(extra_args) => {
            if app.is_demo {
                anyhow::bail!("Not available in the demo");
            }
            let standalone = is_standalone_agy_mode(&extra_args);
            let live_rc = !standalone && is_live_remote_control(&extra_args);
            leave_session(app, backend).await;
            let mut args = Vec::new();
            let chat = (!standalone)
                .then(|| app.session_id.clone().filter(|_| app.has_chat()))
                .flatten();
            let before = if standalone {
                Vec::new()
            } else {
                tokio::time::timeout(Duration::from_secs(3), backend.list_sessions(&app.cwd))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default()
            };
            if let Some(id) = &chat {
                // Only one program should write to a conversation
                let _ =
                    tokio::time::timeout(Duration::from_secs(3), backend.close_session(id)).await;
                app.opened_sessions.remove(id);
                args.extend(["--conversation".to_string(), id.clone()]);
            }
            if !standalone {
                for dir in &app.extra_dirs {
                    args.extend(["--add-dir".to_string(), dir.clone()]);
                }
            }
            args.extend(extra_args);
            let model_before = app
                .orch_settings_path
                .as_deref()
                .and_then(read_settings_model_name);
            if live_rc {
                println!(
                    "\nLive Remote Control is active. Open the /r/ link on Antigravity Mobile or web; /exit returns to xagy.\n"
                );
            } else {
                println!("\nThis is agy. /exit brings you back to xagy.\n");
            }
            let opened = run_in_terminal(agy_program(), &args, &app.cwd).await;
            println!("\nBack to xagy…");
            app.reload_agy_settings();
            let model_after = app
                .orch_settings_path
                .as_deref()
                .and_then(read_settings_model_name);
            let mut other = None;
            if !standalone && chat.is_none() {
                // Go on with the conversation that was started there
                let now =
                    tokio::time::timeout(Duration::from_secs(3), backend.list_sessions(&app.cwd))
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default();
                other = now
                    .into_iter()
                    .filter(|s| {
                        s.cwd == app.cwd && !before.iter().any(|b| b.session_id == s.session_id)
                    })
                    .max_by_key(|s| s.updated_at.as_deref().and_then(unix_seconds))
                    .map(|s| s.session_id);
            }
            reconnect(app, backend, backend_rx, other).await?;
            if model_after != model_before {
                app.start_model = None;
                restore_last_model(app, backend).await;
            } else if !standalone && chat.is_none() {
                restore_last_model(app, backend).await;
            }
            opened?;
        }
        Job::Login => {
            setup::login(&cfg).await?;
            reconnect(app, backend, backend_rx, None).await?;
            app.set_toast("Signed in");
            app.refresh_usage(0);
        }
        Job::Logout => {
            backend.logout().await?;
            app.usage_data = None;
            app.usage_fetched_at = None;
            app.usage_post_turn_refresh_at = None;
            app.usage_failed_at = None;
            app.usage_failures = 0;
            clear_cached_usage(app.usage_cache_path.as_deref());
            app.ask_to_sign_in();
        }
        Job::Doctor => {
            setup::doctor(&cfg).await;
            println!("\nPress Enter to go back to xagy.");
            let _ = io::stdin().read_line(&mut String::new());
            if app.agent_lost.is_some() || (!app.is_demo && app.session_id.is_none()) {
                reconnect(app, backend, backend_rx, None).await?;
            }
        }
        Job::UpdateAgy => {
            run_in_terminal(agy_program(), &["update".to_string()], &app.cwd).await?;
            reconnect(app, backend, backend_rx, None).await?;
            app.set_toast("agy was updated and restarted");
        }
        Job::Edit(path, line) => {
            open_editor(app, &path, line, false).await?;
            artifacts::reread(app);
            hooks::reread(app);
            app.reload_agy_settings();
        }
        Job::OpenWith {
            command,
            path,
            line,
        } => {
            let launch = resolve_command_launch(&command, &path, line, false)?;
            run_editor_launch(app, launch, &path, false).await?;
            artifacts::reread(app);
            hooks::reread(app);
            app.reload_agy_settings();
        }
        Job::OpenExternal {
            target,
            fallback_edit,
        } => {
            if xagy::app::shell::open_link(&target) {
                let lower = target.to_ascii_lowercase();
                let toast = if lower.starts_with("http://")
                    || lower.starts_with("https://")
                    || lower.starts_with("mailto:")
                {
                    "Opened in your browser".to_string()
                } else {
                    let p = std::path::Path::new(&target);
                    if p.is_dir() {
                        "Opened folder".to_string()
                    } else {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or(&target);
                        format!("Opened {name}")
                    }
                };
                app.set_toast(toast);
            } else if let Some((path, line)) = fallback_edit {
                open_editor(app, &path, line, false).await?;
                artifacts::reread(app);
                hooks::reread(app);
                app.reload_agy_settings();
            } else {
                xagy::ui::clipboard::copy_to_clipboard(&target);
                app.set_toast("No desktop opener here · copied link");
            }
        }
        Job::EditPrompt => {
            let file = std::env::temp_dir().join(format!("xagy-prompt-{}.md", std::process::id()));
            write_private(&file, &app.composer.text())?;
            let edited = open_editor(app, &file, None, true).await;
            let text = fs::read_to_string(&file);
            let _ = fs::remove_file(&file);
            edited?;
            let text = text?.replace("\r\n", "\n").replace('\r', "\n");
            if !app.config.ui.vim_mode {
                vim::checkpoint(&mut app.composer, None);
            }
            app.composer.set_text(text.trim_end_matches('\n'));
            editing::move_to_end(&mut app.composer);
        }
    }
    Ok(())
}

/// Other users of this computer must not read the prompt.
fn write_private(path: &std::path::Path, text: &str) -> Result<()> {
    let _ = fs::remove_file(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState,
    backend: &mut Arc<dyn AcpBackend>,
    backend_rx: &mut mpsc::UnboundedReceiver<BackendEvent>,
    ui_rx: &mut mpsc::UnboundedReceiver<UiAsyncEvent>,
    mut startup_rx: Option<oneshot::Receiver<StartupOutcome>>,
    mut startup_handle: Option<AbortOnDrop>,
    mut start_opts: StartOptions,
) -> Result<()> {
    let (theme_tx, mut theme_rx) = mpsc::unbounded_channel::<()>();
    let mut _accent_watcher =
        AccentWatcher::start(&app.config.theme.resolved_watcher_path(), theme_tx.clone());
    let mut reader = EventStream::new();
    let mut dirty = true;
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    let mut pending_draw = false;
    let deleting_unused = Arc::new(AtomicBool::new(false));
    let mut last_unused_cleanup = Instant::now() - Duration::from_secs(5);
    let mut last_kitty_keys: Vec<(u32, ratatui::layout::Rect, usize)> = Vec::new();
    let mut kitty_resized = false;
    let mut last_cursor: Option<VimMode> = None;
    let mut last_title = String::new();
    let osc94_on = xagy::app::notify::osc94_enabled();
    let mut last_osc94 = xagy::app::notify::Osc94State::Hidden;
    let osc7501_on = xagy::app::notify::osc7501_enabled();
    let mut last_osc7501: Option<xagy::app::notify::Osc7501Status> = None;
    let osc8_on = xagy::ui::links::osc8_enabled();
    let mut last_osc8_links: Vec<(String, ratatui::layout::Rect)> = Vec::new();
    // In a task of its own: xagy must also end while it waits for something
    let (closing_tx, mut closing) = mpsc::unbounded_channel::<()>();
    tokio::spawn(async move {
        terminal_closed().await;
        let _ = closing_tx.send(());
        tokio::time::sleep(Duration::from_secs(8)).await;
        restore_screen();
        std::process::exit(1);
    });

    loop {
        if app.theme_watcher_dirty {
            app.theme_watcher_dirty = false;
            _accent_watcher =
                AccentWatcher::start(&app.config.theme.resolved_watcher_path(), theme_tx.clone());
        }
        if dirty {
            // DEC Mode 2026 Synchronized Output prevents cursor strobe & tearing in Kitty
            let _ = io::stdout().write_all(b"\x1b[?2026h");
            let draw_res = terminal.draw(|f| ui::draw(f, app));
            if osc8_on && let Ok(completed) = &draw_res {
                let mut stdout = io::stdout();
                let _ = xagy::ui::links::sync_osc8_links(
                    &mut stdout,
                    completed.buffer,
                    &app.cwd,
                    &app.link_rects,
                    &mut last_osc8_links,
                );
            }
            if app.kitty_graphics {
                let cur_keys: Vec<(u32, ratatui::layout::Rect, usize)> = app
                    .kitty_placements
                    .iter()
                    .map(|p| (p.id, p.rect, p.badge))
                    .collect();
                if cur_keys != last_kitty_keys || (kitty_resized && !cur_keys.is_empty()) {
                    let mut stdout = io::stdout();
                    let _ = write_kitty_clear(&mut stdout);
                    for p in &app.kitty_placements {
                        let _ = write_kitty_image(&mut stdout, p.id, p.rect, &p.png_base64);
                    }
                    last_kitty_keys = cur_keys;
                }
                kitty_resized = false;
            }
            // Block cursor in vim NORMAL/VISUAL, bar in INSERT, the user's own shape otherwise
            let cursor = app.config.ui.vim_mode.then_some(app.composer.vim.mode);
            if cursor != last_cursor {
                let shape = match cursor {
                    None => SetCursorStyle::DefaultUserShape,
                    Some(VimMode::Insert) => SetCursorStyle::SteadyBar,
                    Some(_) => SetCursorStyle::SteadyBlock,
                };
                let _ = execute!(io::stdout(), shape);
                last_cursor = cursor;
            }
            let title = window_title(app);
            if title != last_title {
                let _ = execute!(io::stdout(), SetTitle(&title));
                last_title = title;
            }
            if osc94_on {
                let next_osc94 = xagy::app::notify::desired_osc94_state(app);
                if next_osc94 != last_osc94 {
                    let _ = io::stdout()
                        .write_all(xagy::app::notify::format_osc94(next_osc94).as_bytes());
                    last_osc94 = next_osc94;
                }
            }
            if osc7501_on {
                let next_osc7501 = xagy::app::notify::desired_osc7501_status(app);
                if last_osc7501.as_ref() != Some(&next_osc7501) {
                    let _ = io::stdout()
                        .write_all(xagy::app::notify::format_osc7501(&next_osc7501).as_bytes());
                    last_osc7501 = Some(next_osc7501);
                }
            }
            let _ = io::stdout().write_all(b"\x1b[?2026l");
            let _ = io::stdout().flush();
            draw_res?;
            dirty = false;
            last_draw = Instant::now();
            pending_draw = false;
        }

        if app.should_quit {
            break;
        }
        if !app.is_demo
            && !app.connecting
            && last_unused_cleanup.elapsed() >= Duration::from_millis(250)
            && deleting_unused
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            last_unused_cleanup = Instant::now();
            let guard = Arc::clone(&deleting_unused);
            let b = Arc::clone(backend);
            let keep = app.session_id.clone();
            tokio::spawn(async move {
                delete_unused_sessions(b.as_ref(), keep.as_deref()).await;
                guard.store(false, Ordering::SeqCst);
            });
        }

        if let Some(job) = app.job.take() {
            if matches!(job, Job::Login | Job::Doctor | Job::Reconnect) {
                startup_handle = None;
                startup_rx = None;
                app.connecting = false;
            }
            let is_quick_non_terminal = matches!(
                &job,
                Job::Edit(path, line)
                    if !matches!(
                        resolve_editor(app, path, *line, false),
                        Ok(EditorLaunch::Terminal { .. })
                    )
            ) || matches!(
                &job,
                Job::OpenWith {
                    command,
                    path,
                    line,
                } if !matches!(
                    resolve_command_launch(command, path, *line, false),
                    Ok(EditorLaunch::Terminal { .. })
                )
            ) || matches!(
                &job,
                Job::OpenExternal { fallback_edit, .. }
                    if has_gui_display() || fallback_edit.is_none()
            );
            let needs_terminal = !matches!(job, Job::Reconnect | Job::Logout | Job::Open(_))
                && !is_quick_non_terminal;
            // Stop reading keys first, or the other program would miss some
            drop(reader);
            if needs_terminal {
                restore_terminal(terminal)?;
            } else if !is_quick_non_terminal {
                app.set_toast("One moment…");
                terminal.draw(|f| ui::draw(f, app))?;
            }
            // Ctrl+C belongs to the other program. Without this it would also end xagy.
            let guard = tokio::spawn(async { while tokio::signal::ctrl_c().await.is_ok() {} });
            let result = run_job(app, backend, backend_rx, job).await;
            guard.abort();
            if needs_terminal {
                *terminal = setup_terminal()?;
                last_cursor = None;
                last_title.clear();
                last_kitty_keys.clear();
                last_osc8_links.clear();
                last_osc94 = xagy::app::notify::Osc94State::Hidden;
                last_osc7501 = None;
            }
            reader = EventStream::new();
            if let Err(e) = result {
                let text = format!("{e:#}");
                if is_sign_in_error(&text) {
                    app.ask_to_sign_in();
                } else {
                    app.turns.push(Turn::Notice(text));
                    app.conv_follow_tail = true;
                }
            } else {
                send_queued(app, backend).await;
            }
            app.focused = None;
            app.render_dirty = true;
            dirty = true;
            continue;
        }

        let now = Instant::now();
        let mut sleep_dur = if app.is_animating() {
            Duration::from_millis(36)
        } else {
            // Zero-CPU idle: no cursor blink or background redraws
            Duration::from_secs(300)
        };
        if let Some(rem) = app.toast_remaining() {
            // One-shot wake when toast expires instead of 28 FPS spin
            sleep_dur = sleep_dur.min(rem + Duration::from_millis(16));
        }
        if let Some(at) = app.usage_post_turn_refresh_at {
            sleep_dur =
                sleep_dur.min(at.saturating_duration_since(now) + Duration::from_millis(16));
        }
        if app.modal == ActiveModal::UsageModal {
            sleep_dur = sleep_dur.min(Duration::from_secs(1));
        }
        if pending_draw {
            let rem = Duration::from_millis(33).saturating_sub(last_draw.elapsed());
            sleep_dur = sleep_dur.min(rem);
        }
        if !app.usage_loading
            && let Some(interval) = app.usage_refresh_interval()
        {
            let rem = app.next_usage_refresh_delay(interval);
            sleep_dur = sleep_dur.min(rem + Duration::from_millis(16));
        }
        let tick_sleep = tokio::time::sleep(sleep_dur);
        tokio::pin!(tick_sleep);

        tokio::select! {
            maybe_ev = reader.next() => {
                match maybe_ev {
                    // Windows also reports when a key is released
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Release => {}
                    Some(Ok(Event::FocusGained)) => {
                        app.focused = Some(true);
                        if app.kitty_graphics
                            && (!app.kitty_placements.is_empty() || !last_kitty_keys.is_empty())
                        {
                            kitty_resized = true;
                            dirty = true;
                        }
                        if !app.connecting && app.wants_live_usage() {
                            app.refresh_usage(15);
                            if app.usage_loading {
                                dirty = true;
                            }
                        }
                    }
                    Some(Ok(Event::FocusLost)) => {
                        app.focused = Some(false);
                        if app.hovered_link.take().is_some() {
                            dirty = true;
                        }
                    }
                    Some(Ok(Event::Key(key))) => {
                        handle_key_event(app, backend, key).await;
                        if let Some(n) = app.notify.take() {
                            notify::deliver(&n, &app.config.notifications, app.kitty_graphics);
                        }
                        dirty = true;
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        let prev_hover = app.hovered_link.clone();
                        handle_mouse_input(app, backend, mouse).await;
                        if !matches!(mouse.kind, crossterm::event::MouseEventKind::Moved)
                            || app.hovered_link != prev_hover
                        {
                            dirty = true;
                        }
                    }
                    Some(Ok(Event::Paste(text))) => {
                        handle_paste_event(app, &text);
                        dirty = true;
                    }
                    Some(Ok(Event::Resize(_, _))) => {
                        app.render_dirty = true;
                        kitty_resized = true;
                        last_osc8_links.clear();
                        dirty = true;
                    }
                    Some(Err(_)) | None => break,
                }
            }
            res = async { startup_rx.as_mut().unwrap().await }, if startup_rx.is_some() => {
                startup_rx = None;
                if let Some(mut guard) = startup_handle.take() {
                    guard.disarm();
                }
                app.connecting = false;
                match res {
                    Ok(StartupOutcome::Ready(ready)) => {
                        let StartupReady {
                            backend: real,
                            events,
                            init,
                            first,
                        } = *ready;
                        *backend = real;
                        *backend_rx = events;
                        app.agy_server = backend.local_server();
                        if let Some(info) = init.agent_info {
                            app.agent_name = info.name;
                        }
                        let is_new = first.is_new;
                        app.apply_session_init(first.init, is_new);
                        if let Some(past) = first.past {
                            app.session_title = past.display_title().to_string();
                            app.set_workspace(past.cwd);
                            app.shell_previous_cwd = None;
                        }
                        app.usage_loading = false;
                        if app.wants_live_usage() || app.usage_data.is_none() {
                            app.refresh_usage_with_force(0, false);
                        }
                        if start_opts.model.is_none() {
                            if is_new {
                                restore_last_model(app, backend).await;
                            } else {
                                restore_session_model(app, backend).await;
                            }
                        }
                        let options = apply_start_options(
                            app,
                            backend,
                            start_opts.model.take(),
                            start_opts.effort.take(),
                            is_new,
                        )
                        .await;
                        if options.is_err() {
                            delete_unused_sessions(backend.as_ref(), None).await;
                        }
                        options?;
                        if let Some(new_name) = start_opts.new_project.take() {
                            xagy::app::tools::projects::create_and_start(app, backend, &new_name)
                                .await;
                        } else if let Some(proj) = start_opts.project.take() {
                            xagy::app::tools::projects::start_named(app, backend, &proj).await;
                        }
                        while let Ok(ev) = backend_rx.try_recv() {
                            app.handle_backend_event(ev);
                        }
                        send_queued(app, backend).await;
                        dirty = true;
                    }
                    Ok(StartupOutcome::NeedsSignIn) => {
                        app.usage_loading = false;
                        if io::stdin().is_terminal() {
                            app.job = Some(Job::Login);
                        } else {
                            anyhow::bail!("agy is not signed in. Run: xagy login");
                        }
                    }
                    Ok(StartupOutcome::Failed(e)) => return Err(e),
                    Err(_) => anyhow::bail!("Startup task stopped unexpectedly"),
                }
            }
            Some(bev) = backend_rx.recv() => {
                let is_urgent = |e: &BackendEvent| {
                    !matches!(
                        e,
                        BackendEvent::SessionUpdate {
                            update: SessionUpdate::AgentMessageChunk { .. }
                                | SessionUpdate::AgentThoughtChunk { .. }
                                | SessionUpdate::ToolCall(_)
                                | SessionUpdate::ToolCallUpdate(_)
                                | SessionUpdate::UsageUpdate { .. }
                                | SessionUpdate::Unknown,
                            ..
                        } | BackendEvent::StderrLine(_)
                    )
                };
                let worked = app.streaming;
                let mut urgent = is_urgent(&bev);
                app.handle_backend_event(bev);
                while let Ok(more) = backend_rx.try_recv() {
                    urgent |= is_urgent(&more);
                    app.handle_backend_event(more);
                }
                if worked && !app.streaming {
                    artifacts::announce(app, backend);
                }
                requests::decline(backend, std::mem::take(&mut app.stale_requests)).await;
                finish_btw(app, backend).await;
                send_queued(app, backend).await;
                if let Some(n) = app.notify.take() {
                    notify::deliver(&n, &app.config.notifications, app.kitty_graphics);
                }
                if urgent || !app.streaming || last_draw.elapsed() >= Duration::from_millis(33) {
                    dirty = true;
                    pending_draw = false;
                } else {
                    pending_draw = true;
                }
            }
            Some(()) = closing.recv() => app.should_quit = true,
            Some(()) = theme_rx.recv() => {
                while theme_rx.try_recv().is_ok() {}
                if app.config.theme.mode == ThemeMode::Watcher {
                    app.reload_theme();
                    app.set_toast("Reloaded watcher accent theme");
                    dirty = true;
                }
            }
            Some(uiev) = ui_rx.recv() => {
                let shell_cwd = app.shell_cwd.clone();
                app.handle_ui_async_event(uiev);
                follow_cd(app, backend, &shell_cwd).await;
                dirty = true;
            }
            _ = &mut tick_sleep => {
                let now = Instant::now();
                if app.is_animating() {
                    app.spinner_tick = app.spinner_tick.wrapping_add(1);
                    dirty = true;
                }
                if app.toast.take_if(|t| t.expires_at <= now).is_some() {
                    dirty = true;
                }
                if app.usage_post_turn_refresh_at.take_if(|t| *t <= now).is_some() {
                    app.refresh_usage(0);
                    dirty = true;
                }
                if !app.usage_loading
                    && let Some(interval) = app.usage_refresh_interval()
                    && app.next_usage_refresh_delay(interval).is_zero()
                {
                    app.refresh_usage_with_force(0, false);
                    dirty = true;
                }
                if app.modal == ActiveModal::UsageModal || pending_draw {
                    dirty = true;
                    pending_draw = false;
                }
            }
        }
    }

    Ok(())
}

/// Ends when the terminal window is closed or the system asks xagy to stop.
async fn terminal_closed() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let (Ok(mut hangup), Ok(mut terminate)) = (
            signal(SignalKind::hangup()),
            signal(SignalKind::terminate()),
        ) {
            tokio::select! {
                _ = hangup.recv() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    #[cfg(windows)]
    if let Ok(mut close) = tokio::signal::windows::ctrl_close() {
        close.recv().await;
        return;
    }
    std::future::pending().await
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture,
        EnableFocusChange
    )?;
    let _ = stdout.write_all(b"\x1b[22;0t"); // remember the window title
    let _ = execute!(
        stdout,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );
    let backend = CrosstermBackend::new(stdout);
    // Not `terminal.clear()`: it asks for the cursor position, and after a dropped EventStream
    // crossterm reports that as a timeout right away
    execute!(io::stdout(), Clear(ClearType::All))?;
    Ok(Terminal::new(backend)?)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    if xagy::app::notify::osc94_enabled() {
        let _ = io::stdout().write_all(
            xagy::app::notify::format_osc94(xagy::app::notify::Osc94State::Hidden).as_bytes(),
        );
    }
    if xagy::app::notify::osc7501_enabled() {
        let _ = io::stdout().write_all(
            xagy::app::notify::format_osc7501(&xagy::app::notify::Osc7501Status::Clear).as_bytes(),
        );
    }
    let _ = write_kitty_clear(&mut io::stdout());
    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        SetCursorStyle::DefaultUserShape
    );
    let _ = io::stdout().write_all(b"\x1b[23;0t");
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableFocusChange,
        DisableBracketedPaste,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    Ok(())
}

/// Give the terminal back without a `Terminal`, after a crash or while xagy hangs.
fn restore_screen() {
    if xagy::app::notify::osc94_enabled() {
        let _ = io::stdout().write_all(
            xagy::app::notify::format_osc94(xagy::app::notify::Osc94State::Hidden).as_bytes(),
        );
    }
    if xagy::app::notify::osc7501_enabled() {
        let _ = io::stdout().write_all(
            xagy::app::notify::format_osc7501(&xagy::app::notify::Osc7501Status::Clear).as_bytes(),
        );
    }
    let _ = write_kitty_clear(&mut io::stdout());
    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        SetCursorStyle::DefaultUserShape
    );
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        LeaveAlternateScreen,
        DisableFocusChange,
        DisableBracketedPaste,
        DisableMouseCapture
    );
}

fn install_panic_hook() {
    let orig = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_screen();
        orig(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_args_formats_line_numbers_across_editors() {
        let p = std::path::Path::new("/tmp/foo.rs");
        assert_eq!(
            editor_args(std::path::Path::new("nvim"), p, Some(42)),
            vec!["+42", "/tmp/foo.rs"]
        );
        assert_eq!(
            editor_args(std::path::Path::new("code"), p, Some(42)),
            vec!["-g", "/tmp/foo.rs:42"]
        );
        assert_eq!(
            editor_args(std::path::Path::new("zed"), p, Some(42)),
            vec!["/tmp/foo.rs:42"]
        );
        assert_eq!(
            editor_args(std::path::Path::new("kate"), p, Some(42)),
            vec!["-l", "42", "/tmp/foo.rs"]
        );
        assert_eq!(
            editor_args(std::path::Path::new("notepad++"), p, Some(42)),
            vec!["-n42", "/tmp/foo.rs"]
        );
    }

    #[test]
    fn resolve_editor_handles_terminal_vs_gui_and_prompt_wait() {
        let mut app = AppState::new(Config::default(), "/tmp".to_string());
        app.agy_settings = AgySettings::load(None, None);
        let file = std::path::Path::new("/tmp/test.rs");

        // Explicit terminal editor opens in terminal with +line.
        app.agy_settings
            .values
            .insert("editor".to_string(), serde_json::json!("nvim"));
        match resolve_editor(&app, file, Some(10), false).unwrap() {
            EditorLaunch::Terminal { args, .. } => {
                assert_eq!(args, vec!["+10", "/tmp/test.rs"]);
            }
            other => panic!("expected terminal launch, got {other:?}"),
        }

        // Explicit GUI editor adds --wait for prompt edits (`Alt+E`).
        app.agy_settings
            .values
            .insert("editor".to_string(), serde_json::json!("code"));
        match resolve_editor(&app, file, None, true).unwrap() {
            EditorLaunch::Terminal { args, .. } => {
                assert_eq!(args, vec!["--wait", "/tmp/test.rs"]);
            }
            other => panic!("expected blocking launch for prompt edit, got {other:?}"),
        }
    }

    #[test]
    fn classifies_standalone_and_live_remote_control_args() {
        let s = |xs: &[&str]| xs.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert!(is_standalone_agy_mode(&s(&["--remote-agent"])));
        assert!(is_standalone_agy_mode(&s(&["--remote-agent=true"])));
        assert!(!is_standalone_agy_mode(&s(&["--remote-agent=false"])));
        assert!(is_standalone_agy_mode(&s(&["--hub"])));
        assert!(is_standalone_agy_mode(&s(&["--hub-port", "5000"])));
        assert!(is_standalone_agy_mode(&s(&[
            "--model",
            "foo",
            "remote-control",
            "status"
        ])));
        assert!(!is_standalone_agy_mode(&s(&["-i", "--hub"])));
        assert!(!is_standalone_agy_mode(&s(&["--", "--remote-agent"])));

        assert!(is_live_remote_control(&s(&["--remote-control"])));
        assert!(is_live_remote_control(&s(&["--remote-control=true"])));
        assert!(!is_live_remote_control(&s(&["--remote-control=false"])));
        assert!(!is_live_remote_control(&s(&["-i", "--remote-control"])));
        assert!(!is_live_remote_control(&s(&["--", "--remote-control"])));
    }
}
