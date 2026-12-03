use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

use xagy::acp::{AcpBackend, BackendEvent, MockAcpBackend};
use xagy::app::actions::handle_key_event;
use xagy::app::state::{ActiveModal, AppState, Focus, Turn};
use xagy::config::{Config, DiffStyle, ThemeMode, VisualizerMode};
use xagy::ui;

async fn setup_demo_app() -> (
    AppState,
    Arc<dyn AcpBackend>,
    mpsc::UnboundedReceiver<BackendEvent>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let backend: Arc<dyn AcpBackend> = Arc::new(MockAcpBackend::new(tx));
    let _ = backend.initialize().await.unwrap();
    let sess = backend
        .load_session("demo-session-001", "/tmp")
        .await
        .unwrap();

    let mut app = AppState::new(Config::default(), "/tmp".to_string());
    app.apply_session_init(sess, false);
    app.session_title = "Demo: Structured ACP TUI".to_string();
    app.workspace_files = vec![
        "Cargo.toml".to_string(),
        "src/acp/stdio.rs".to_string(),
        "src/theme/palette.rs".to_string(),
    ];

    while let Ok(ev) = rx.try_recv() {
        app.handle_backend_event(ev);
    }
    (app, backend, rx)
}

fn buffer_to_string(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[tokio::test]
async fn renders_all_viewport_sizes_and_key_interactions() {
    let (mut app, backend, _rx) = setup_demo_app().await;

    for (w, h) in [(80, 24), (140, 42), (200, 55)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
        let screen = buffer_to_string(&term);
        assert!(screen.contains("xagy"));
        assert!(screen.contains("Demo: Structured ACP TUI"));
    }

    // Verify true glass transparency (Color::Reset on all non-modal background cells)
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let buf = term.backend().buffer();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            assert_eq!(
                buf[(x, y)].bg,
                ratatui::style::Color::Reset,
                "expected transparent Color::Reset at ({x}, {y})"
            );
        }
    }
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .await;
    assert!(!app.palette.glass);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(
        term.backend().buffer()[(0, 0)].bg,
        ratatui::style::Color::Rgb(10, 12, 16)
    );
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
    )
    .await;
    assert!(app.palette.glass);

    // Jump up to YOU #1 using '[' from Conversation focus
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('['), KeyModifiers::NONE),
    )
    .await;
    let mut term_top = Terminal::new(TestBackend::new(140, 42)).unwrap();
    term_top.draw(|f| ui::draw(f, &mut app)).unwrap();
    let top_screen = buffer_to_string(&term_top);
    assert!(top_screen.contains("YOU #1"));
    assert!(top_screen.contains("AGY"));
    // Return to composer focus for the rest of the test
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
    )
    .await;

    // Sidebar is open by default on wide terminals
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let wide = buffer_to_string(&term);
    assert!(wide.contains("Tools (2)"));
    assert!(wide.contains("Files (1)"));
    assert!(wide.contains("[v] pulse"));

    // Toggle thinking block with Ctrl+T
    let was_expanded = match &app.turns[1] {
        Turn::Assistant {
            thinking_expanded, ..
        } => *thinking_expanded,
        _ => panic!("expected assistant turn"),
    };
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .await;
    let now_expanded = match &app.turns[1] {
        Turn::Assistant {
            thinking_expanded, ..
        } => *thinking_expanded,
        _ => panic!("expected assistant turn"),
    };
    assert_ne!(was_expanded, now_expanded);

    // Toggle sidebar off and back on with Tab (from Conversation focus)
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.focus, Focus::Conversation);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
    )
    .await;
    assert!(!app.sidebar_open);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
    )
    .await;
    assert!(app.sidebar_open);

    // Open Diff Inspector and toggle Unified <-> Split
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
    )
    .await;
    assert!(app.diff_inspector_open);
    assert_eq!(app.diff_style, DiffStyle::Unified);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("DIFF // src/acp/stdio.rs"));

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.diff_style, DiffStyle::Split);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    assert!(!app.diff_inspector_open);

    // Cycle visualizer: Mini -> Full -> Off -> Mini
    assert_eq!(app.visualizer_mode, VisualizerMode::Mini);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .await;
    assert_eq!(app.visualizer_mode, VisualizerMode::Full);
    assert_eq!(app.modal, ActiveModal::VisualizerFull);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.visualizer_mode, VisualizerMode::Off);
    assert_eq!(app.modal, ActiveModal::None);

    // Session switcher Ctrl+P
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("New Session"));
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;

    // Theme cycling across all 3 tiers
    assert_eq!(app.config.theme.mode, ThemeMode::Dark);
    app.cycle_theme_mode();
    assert_eq!(app.config.theme.mode, ThemeMode::Ansi);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    app.cycle_theme_mode();
    assert_eq!(app.config.theme.mode, ThemeMode::Watcher);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
}

#[tokio::test]
async fn composer_supports_multiline_and_file_picker() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Composer;

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('@'), KeyModifiers::NONE),
    )
    .await;
    assert!(app.composer.file_popup.active);
    for ch in ['s', 't', 'd', 'i', 'o'] {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
        )
        .await;
    }
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
    )
    .await;
    assert!(!app.composer.file_popup.active);
    assert!(app.composer.text().contains("@src/acp/stdio.rs"));

    // Shift+Enter inserts newline
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
    )
    .await;
    assert_eq!(app.composer.lines.len(), 2);
}

#[tokio::test]
async fn empty_session_renders_minimal_welcome_across_sizes() {
    let mut app = AppState::new(Config::default(), "/tmp".to_string());
    app.agent_name = "Antigravity ACP Server".to_string();
    for (w, h) in [(80, 24), (140, 42), (180, 50)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
        let screen = buffer_to_string(&term);
        assert!(screen.contains("x a g y"));
        assert!(screen.contains("structured acp client"));
        let buf = term.backend().buffer();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                assert_eq!(
                    buf[(x, y)].bg,
                    ratatui::style::Color::Reset,
                    "expected pure glass Color::Reset at ({x}, {y}) on {w}x{h}"
                );
            }
        }
    }
}
