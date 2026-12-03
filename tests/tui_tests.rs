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
    let sess_screen = buffer_to_string(&term);
    assert!(sess_screen.contains("Resume Session"));
    assert!(sess_screen.contains("Demo: Structured ACP TUI"));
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
    assert!(
        !app.is_animating(),
        "idle welcome screen must not spin/blink cursor"
    );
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

#[tokio::test]
async fn model_picker_supports_arrow_quality_and_orchestrator_tiers_with_scrolling() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    assert_eq!(app.current_model_id.as_deref(), Some("gemini-4-neon-high"));

    // Open Model Picker via Alt+M
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::ModelPicker);
    assert_eq!(app.model_families.len(), 6);
    assert_eq!(app.model_picker_family, 0);

    // Right arrow on Gemini 4 Neon moves High -> XHigh
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    let mut term = Terminal::new(TestBackend::new(110, 16)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let s1 = buffer_to_string(&term);
    assert!(s1.contains("Gemini 4 Neon (XHigh)"));

    // Down arrow 3 times reaches Orchestrator (family index 3), scrolling cleanly even on 110x16
    for _ in 0..3 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
        )
        .await;
    }
    assert_eq!(app.model_picker_family, 3);
    assert!(app.model_families[3].is_orchestrator);

    // Right arrow twice selects Orchestrator (Argon)
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let s2 = buffer_to_string(&term);
    assert!(s2.contains("Orchestrator (Argon)"));

    // Down to the very last family (Claude Sonnet 5.5) and verify it renders in small viewport
    for _ in 0..2 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
        )
        .await;
    }
    assert_eq!(app.model_picker_family, 5);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("Claude Sonnet 5.5"));

    // Left arrow selects Low, Enter applies it
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("claude-sonnet-5-5-low")
    );
}

#[tokio::test]
async fn scrollbar_thumb_matches_top_and_bottom_and_clamps_cleanly() {
    let (mut app, backend, _rx) = setup_demo_app().await;

    // Render demo conversation on a short 90x18 terminal so it overflows vertically
    let mut term = Terminal::new(TestBackend::new(90, 18)).unwrap();
    app.conv_follow_tail = true;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(app.conv_max_scroll > 0);
    assert_eq!(app.conv_scroll, app.conv_max_scroll);

    // At the bottom, the scrollbar thumb '┃' MUST be on the very last row of the conversation pane
    // (row 0 = header, row 1 = hairline, rows 2..15 = conversation, rows 15..18 = composer)
    let buf = term.backend().buffer();
    assert_eq!(buf[(89, 14)].symbol(), "┃");

    // Scroll to the very top with Home -> thumb '┃' MUST be on the first row of the conversation pane (row 2)
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Home, KeyModifiers::NONE),
    )
    .await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.conv_scroll, 0);
    assert_eq!(term.backend().buffer()[(89, 2)].symbol(), "┃");

    // Pressing PageDown past the end clamps to conv_max_scroll and re-enables follow-tail
    for _ in 0..10 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
        )
        .await;
    }
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.conv_scroll, app.conv_max_scroll);
    assert!(app.conv_follow_tail);
    assert_eq!(term.backend().buffer()[(89, 14)].symbol(), "┃");
}

#[tokio::test]
async fn resume_command_shift_tab_and_searchable_model_picker_work() {
    let (mut app, backend, mut rx) = setup_demo_app().await;
    app.focus = Focus::Composer;

    // 1. Shift+Tab cycles agent mode Default -> Accept edits
    assert_eq!(app.current_mode_id.as_deref(), Some("default"));
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
    )
    .await;
    assert_eq!(app.current_mode_id.as_deref(), Some("accept-edits"));

    // 2. Typing "/resume" + Enter opens SessionSwitcher with past sessions first (not "+ New Session")
    for ch in ['/', 'r', 'e', 's', 'u', 'm', 'e'] {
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
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    assert_eq!(app.session_selected, 0);

    // Filter for "Contrast" and press Enter -> resumes demo-session-002
    for ch in ['C', 'o', 'n', 't', 'r', 'a', 's', 't'] {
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
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    while let Ok(ev) = rx.try_recv() {
        app.handle_backend_event(ev);
    }
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(app.session_id.as_deref(), Some("demo-session-002"));

    // 3. Open Model Picker via Alt+M, type "argon" to filter to Orchestrator & highlight Argon, Enter applies
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::ModelPicker);
    for ch in ['a', 'r', 'g', 'o', 'n'] {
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
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("gemini-pro-orchestrator-argon")
    );
}
