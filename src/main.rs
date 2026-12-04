use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use xagy::acp::{AcpBackend, BackendEvent, MockAcpBackend, StdioAcpBackend};
use xagy::app::actions::{
    handle_key_event, handle_mouse_input, handle_paste_event, prefetch_usage, restore_last_model,
};
use xagy::app::files::index_workspace_files;
use xagy::app::state::{AppState, UiAsyncEvent};
use xagy::app::vim::VimMode;
use xagy::config::{Config, ThemeMode, VisualizerMode};
use xagy::theme::AccentWatcher;
use xagy::ui;
use xagy::ui::clipboard::{supports_kitty_graphics, write_kitty_clear, write_kitty_image};

#[derive(Debug, Parser)]
#[command(
    name = "xagy",
    version,
    about = "Structured, ultra-readable Terminal TUI client for Google Antigravity CLI (agy) over ACP"
)]
struct Cli {
    /// Run with an offline scripted demo backend (no `agy` subprocess required)
    #[arg(long)]
    demo: bool,

    /// Resume an existing ACP session ID on startup
    #[arg(long, value_name = "SESSION_ID")]
    session: Option<String>,

    /// Working directory for the ACP session (defaults to current directory)
    #[arg(long, value_name = "DIR")]
    cwd: Option<PathBuf>,

    /// Override theme tier (dark, ansi, watcher)
    #[arg(long, value_enum)]
    theme: Option<ThemeMode>,

    /// Accepted for old scripts; has no effect
    #[arg(long, value_enum, hide = true)]
    visualizer: Option<VisualizerMode>,

    /// Start with the right sidebar closed
    #[arg(long)]
    no_sidebar: bool,

    /// Override ACP backend binary (defaults to `agy`)
    #[arg(long, value_name = "CMD")]
    backend_cmd: Option<String>,

    /// Pass --dangerously-skip-permissions to the agent (for this run only)
    #[arg(long)]
    dangerously_skip_permissions: bool,

    /// Run `agy acp` in sandbox mode
    #[arg(long)]
    sandbox: bool,

    /// Disable glass transparency (use solid deep-space void background)
    #[arg(long)]
    solid: bool,

    /// Render a headless snapshot frame to stdout for visual inspection and exit
    #[arg(long)]
    snapshot: bool,

    /// Snapshot viewport width
    #[arg(long, default_value_t = 130)]
    width: u16,

    /// Snapshot viewport height
    #[arg(long, default_value_t = 36)]
    height: u16,

    /// Write default config to ~/.config/xagy/config.toml and exit
    #[arg(long)]
    init_config: bool,

    /// Run a live headless ACP handshake smoke test (initialize -> list -> new -> close) and exit
    #[arg(long)]
    smoke_test: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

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
        return Ok(());
    }

    let mut config = Config::load()?;
    let file_config = config.clone();
    if let Some(mode) = cli.theme {
        config.theme.mode = mode;
    }
    if let Some(viz) = cli.visualizer {
        config.ui.visualizer = viz;
    }
    if cli.no_sidebar {
        config.ui.sidebar_open = false;
    }
    if cli.solid {
        config.theme.glass = false;
    }
    if let Some(cmd) = cli.backend_cmd {
        config.backend.command = cmd;
    }
    if cli.dangerously_skip_permissions {
        config.backend.dangerously_skip_permissions = true;
    }
    if cli.sandbox {
        config.backend.sandbox = true;
    }

    let cwd = cli
        .cwd
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let cwd_str = cwd.to_string_lossy().to_string();

    let (backend_tx, mut backend_rx) = mpsc::unbounded_channel::<BackendEvent>();

    if cli.smoke_test {
        let backend = StdioAcpBackend::spawn(&config.backend, backend_tx).await?;
        let init = backend.initialize().await?;
        let sessions = backend.list_sessions(&cwd_str).await?;
        let new_s = backend.new_session(&cwd_str).await?;
        backend.close_session(&new_s.session_id).await?;
        println!(
            "SMOKE_TEST_OK agent={} proto={} sessions={} new_session={}",
            init.agent_info
                .as_ref()
                .map_or("unknown", |a| a.name.as_str()),
            init.protocol_version,
            sessions.len(),
            new_s.session_id
        );
        return Ok(());
    }

    let backend: Arc<dyn AcpBackend> = if cli.demo || cli.snapshot {
        Arc::new(MockAcpBackend::new(backend_tx))
    } else {
        Arc::new(StdioAcpBackend::spawn(&config.backend, backend_tx).await?)
    };

    let init_res = backend
        .initialize()
        .await
        .context("ACP initialize handshake failed")?;

    let mut app = AppState::new(config.clone(), cwd_str.clone());
    app.config_before_flags = Some((file_config, config));
    app.is_demo = cli.demo || cli.snapshot;
    app.kitty_graphics = !cli.snapshot && supports_kitty_graphics();
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<UiAsyncEvent>();
    app.ui_tx = Some(ui_tx);
    if let Some(info) = init_res.agent_info {
        app.agent_name = info.name;
    }

    if cli.demo {
        let sess = backend.load_session("demo-session-001", &cwd_str).await?;
        app.apply_session_init(sess, false);
        app.session_title = "Demo: Structured ACP TUI".to_string();
        while let Ok(ev) = backend_rx.try_recv() {
            app.handle_backend_event(ev);
        }
    } else if cli.snapshot {
        let sess = backend.new_session(&cwd_str).await?;
        app.apply_session_init(sess, true);
    } else if let Some(sid) = cli.session {
        let sess = backend.load_session(&sid, &cwd_str).await?;
        app.apply_session_init(sess, false);
    } else {
        let sess = backend.new_session(&cwd_str).await?;
        app.apply_session_init(sess, true);
        if !cli.demo && !cli.snapshot {
            restore_last_model(&mut app, &backend).await;
        }
    }

    if !cli.snapshot {
        prefetch_usage(&mut app);
    }

    if cli.snapshot {
        for _ in 0..45 {
            app.visualizer.tick(1.0 / 30.0);
        }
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
        return Ok(());
    }

    // Background workspace file indexer for @file fuzzy picker
    let (files_tx, mut files_rx) = mpsc::unbounded_channel::<Vec<String>>();
    let index_root = cwd.clone();
    tokio::task::spawn_blocking(move || {
        let files = index_workspace_files(&index_root, 8000);
        let _ = files_tx.send(files);
    });

    // Terminal setup with panic-safe cleanup
    install_panic_hook();
    let mut terminal = setup_terminal()?;

    let res = run_event_loop(
        &mut terminal,
        &mut app,
        &backend,
        &mut backend_rx,
        &mut files_rx,
        &mut ui_rx,
    )
    .await;

    restore_terminal(&mut terminal)?;
    res
}

async fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    backend_rx: &mut mpsc::UnboundedReceiver<BackendEvent>,
    files_rx: &mut mpsc::UnboundedReceiver<Vec<String>>,
    ui_rx: &mut mpsc::UnboundedReceiver<UiAsyncEvent>,
) -> Result<()> {
    let (theme_tx, mut theme_rx) = mpsc::unbounded_channel::<()>();
    let mut _accent_watcher =
        AccentWatcher::start(&app.config.theme.resolved_watcher_path(), theme_tx.clone());
    let mut reader = EventStream::new();
    let mut last_tick = Instant::now();
    let mut dirty = true;
    let mut last_kitty_keys: Vec<(u32, ratatui::layout::Rect)> = Vec::new();
    let mut kitty_resized = false;
    let mut last_cursor: Option<VimMode> = None;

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
            if app.kitty_graphics {
                let cur_keys: Vec<(u32, ratatui::layout::Rect)> = app
                    .kitty_placements
                    .iter()
                    .map(|p| (p.id, p.rect))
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
            let _ = io::stdout().write_all(b"\x1b[?2026l");
            let _ = io::stdout().flush();
            draw_res?;
            dirty = false;
        }

        if app.should_quit {
            break;
        }

        let animating = app.is_animating();
        let tick_sleep = if animating {
            tokio::time::sleep(Duration::from_millis(36))
        } else if let Some(rem) = app.toast_remaining() {
            // One-shot wake when toast expires instead of 28 FPS spin
            tokio::time::sleep(rem + Duration::from_millis(16))
        } else {
            // Zero-CPU idle: no cursor blink or background redraws
            tokio::time::sleep(Duration::from_secs(300))
        };
        tokio::pin!(tick_sleep);

        tokio::select! {
            maybe_ev = reader.next() => {
                match maybe_ev {
                    Some(Ok(Event::Key(key))) => {
                        handle_key_event(app, backend, key).await;
                        dirty = true;
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        handle_mouse_input(app, backend, mouse).await;
                        dirty = true;
                    }
                    Some(Ok(Event::Paste(text))) => {
                        handle_paste_event(app, &text);
                        dirty = true;
                    }
                    Some(Ok(Event::Resize(_, _))) => {
                        app.render_dirty = true;
                        kitty_resized = true;
                        dirty = true;
                    }
                    Some(Err(_)) | None => break,
                    _ => {}
                }
            }
            Some(bev) = backend_rx.recv() => {
                app.handle_backend_event(bev);
                while let Ok(more) = backend_rx.try_recv() {
                    app.handle_backend_event(more);
                }
                dirty = true;
            }
            Some(files) = files_rx.recv() => {
                app.workspace_files = files;
                dirty = true;
            }
            Some(()) = theme_rx.recv() => {
                while theme_rx.try_recv().is_ok() {}
                if app.config.theme.mode == ThemeMode::Watcher {
                    app.reload_theme();
                    app.set_toast("Reloaded watcher accent theme");
                    dirty = true;
                }
            }
            Some(uiev) = ui_rx.recv() => {
                app.handle_ui_async_event(uiev);
                dirty = true;
            }
            _ = &mut tick_sleep => {
                let now = Instant::now();
                let dt = now.duration_since(last_tick).as_secs_f32().min(0.1);
                last_tick = now;
                if app.is_animating() {
                    app.spinner_tick = app.spinner_tick.wrapping_add(1);
                    app.visualizer.tick(dt);
                    dirty = true;
                }
                if app.toast.take_if(|t| t.expires_at <= now).is_some() {
                    dirty = true;
                }
            }
        }
    }

    Ok(())
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    let _ = execute!(
        stdout,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;
    Ok(terminal)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    let _ = write_kitty_clear(&mut io::stdout());
    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        SetCursorStyle::DefaultUserShape
    );
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableBracketedPaste,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    Ok(())
}

fn install_panic_hook() {
    let orig = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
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
            DisableBracketedPaste,
            DisableMouseCapture
        );
        orig(info);
    }));
}
