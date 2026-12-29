use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use xagy::acp::protocol::{SessionUpdate, ToolCallData, ToolContentBlock};
use xagy::acp::{AcpBackend, BackendEvent, MockAcpBackend};
use xagy::app::actions::{
    handle_key_event, handle_mouse_event, handle_mouse_input, handle_paste_event,
};
use xagy::app::agy_settings::AgySettings;
use xagy::app::models::ModelPickerFocus;
use xagy::app::state::{ActiveModal, AppState, Focus, Job, SidebarTab, ThemePickerPane, Turn};
use xagy::app::vim::VimMode;
use xagy::config::{Config, DiffStyle, ThemeMode, ThemePreset, WatcherSource};
use xagy::ui;
use xagy::ui::clipboard::decode_image_attachment;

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
    assert!(!app.sidebar_open);
    app.sidebar_open = true; // most tests look at the panels
    app.is_demo = true;
    app.orch_settings_path = None;
    app.agy_settings = AgySettings::load(None, None);
    app.last_model_path = None;
    app.favorites_path = None;
    app.config_save_path = None;
    app.usage_cache_path = None;
    app.draft_images_dir = None;
    app.session_images_dir = None;
    app.apply_session_init(sess, false);
    app.session_title = "Demo session".to_string();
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
        assert!(screen.contains("Gemini 4 Neon"));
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
        ratatui::style::Color::Rgb(20, 24, 34)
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

    // Sidebar is open by default on wide terminals with Thinking | Tools | Files tabs (no pulse)
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let wide = buffer_to_string(&term);
    assert!(wide.contains("Thinking"));
    assert!(wide.contains("Tools(2)"));
    assert!(wide.contains("Files(1)"));
    assert!(wide.contains("Live Activity"));
    assert!(!wide.contains("[v] pulse"));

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

    // DiffInspector Esc returns focus to Sidebar; 1/2/3 switches Thinking | Tools | Files tabs
    assert_eq!(app.focus, Focus::Sidebar);
    assert_eq!(app.sidebar_tab, SidebarTab::Thinking);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.sidebar_tab, SidebarTab::Tools);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.sidebar_tab, SidebarTab::Files);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.sidebar_tab, SidebarTab::Thinking);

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
    assert!(sess_screen.contains("Demo session"));
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;

    // Theme cycling across all 3 tiers
    assert_eq!(app.config.theme.mode, ThemeMode::Dark);
    app.config.theme.mode = ThemeMode::Ansi;
    app.reload_theme();
    assert!(app.palette.is_ansi);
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
    app.config_save_path = None;
    app.agent_name = "Antigravity ACP Server".to_string();
    assert!(
        !app.is_animating(),
        "idle welcome screen must not spin/blink cursor"
    );
    for (w, h) in [(80, 24), (140, 42), (180, 50)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
        let screen = buffer_to_string(&term);
        assert!(
            screen.matches(['▀', '▄', '█']).count() == 82,
            "logo missing on {w}x{h}"
        );
        assert!(screen.contains("an alternative TUI for agy"));
        let buf = term.backend().buffer();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                if buf[(x, y)].symbol() == "▀" {
                    continue; // logo pixels fill the whole cell
                }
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
    assert!(s1.contains("Effort"));
    assert!(s1.contains("xhigh"));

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

    // Right arrow enters PlannerModel, Right cycles Planner model, Esc returns to List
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
    assert!(s2.contains("Planner"));
    assert!(s2.contains("Executor"));
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;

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
    let last_conv_y = app.main_pane_rect.y + app.main_pane_rect.height - 1;
    let buf = term.backend().buffer();
    assert_eq!(buf[(89, last_conv_y)].symbol(), "┃");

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
    assert_eq!(term.backend().buffer()[(89, last_conv_y)].symbol(), "┃");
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

    // 3. Open Model Picker via Alt+M, type "argon" to filter to Orchestrator, Enter applies
    app.orch_settings_path = None;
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
    assert!(
        app.current_model_id
            .as_deref()
            .is_some_and(|id| id.contains("orchestrator"))
    );
}

#[tokio::test]
async fn composer_wraps_long_input_and_scrolls_cursor_into_view() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Composer;
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();

    // Type 250 characters into a single line
    for _ in 0..250 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        )
        .await;
    }

    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let cursor = term.get_cursor_position().unwrap();
    // Cursor must remain strictly inside the 80x24 terminal bounds
    assert!(
        cursor.x < 80,
        "cursor.x {} escaped terminal width",
        cursor.x
    );
    assert!(
        cursor.y < 24,
        "cursor.y {} escaped terminal height",
        cursor.y
    );
    // Composer height should have expanded for wrapped lines
    assert!(app.composer_rect.height >= 5);

    // Type another 400 characters so wrapped lines exceed 6 visible rows and auto-scroll
    for _ in 0..400 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE),
        )
        .await;
    }
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let cursor2 = term.get_cursor_position().unwrap();
    assert!(cursor2.x < 80);
    assert!(cursor2.y > app.composer_rect.y);
    assert!(cursor2.y < app.composer_rect.y + app.composer_rect.height - 1);
}

#[tokio::test]
async fn mouse_drag_highlights_and_auto_copies_without_sidebar_leak() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    app.sidebar_open = true;
    app.turns.push(Turn::Assistant {
        text: "UNIQUE_COPY_TARGET_LINE".to_string(),
        thinking: String::new(),
        thinking_expanded: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        streaming: false,
        message_id: None,
    });
    app.render_dirty = true;

    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    // Locate the row containing UNIQUE_COPY_TARGET_LINE in the main pane
    let mut target_y = None;
    let mut start_x = None;
    for y in app.main_pane_rect.y..app.main_pane_rect.y + app.main_pane_rect.height {
        let row_str: String = (app.main_pane_rect.left()..app.main_pane_rect.right())
            .map(|x| app.screen[(x, y)].symbol())
            .collect();
        if let Some(pos) = row_str.find("UNIQUE_COPY_TARGET_LINE") {
            target_y = Some(y);
            start_x = Some(app.main_pane_rect.x + pos as u16);
            break;
        }
    }
    let y = target_y.expect("target line must be rendered in main pane");
    let sx = start_x.unwrap();

    // Drag from start of target text all the way across into the sidebar (x = 105)
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sx,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
    );
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 105,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
    );
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    // Main pane cell is highlighted with REVERSED, sidebar divider/pane is NOT
    let main_cell = &term.backend().buffer()[(sx, y)];
    assert!(
        main_cell
            .modifier
            .contains(ratatui::style::Modifier::REVERSED)
    );
    let sidebar_cell = &term.backend().buffer()[(105, y)];
    assert!(
        !sidebar_cell
            .modifier
            .contains(ratatui::style::Modifier::REVERSED)
    );

    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 105,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
    );
    let copied = app.last_copied_text.as_deref().unwrap_or("");
    assert!(copied.contains("UNIQUE_COPY_TARGET_LINE"));
    assert!(!copied.contains("Tools"));
    assert!(!copied.contains('│'));
}

#[tokio::test]
async fn native_agy_model_picker_effort_slider_and_orchestrator_planner_executor() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy_modal_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");
    std::fs::write(&settings_path, r#"{"userPref":"keep-me"}"#).unwrap();
    app.orch_settings_path = Some(settings_path.clone());

    let mut term = Terminal::new(TestBackend::new(100, 32)).unwrap();

    // Open model picker (Gemini 4 Neon is index 0)
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::ModelPicker);
    assert_eq!(app.model_picker_focus, ModelPickerFocus::List);

    // Render normal model view and verify "Effort" slider + "(current)" appear
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let buf_text: String = (0..32)
        .map(|y| {
            (0..100)
                .map(|x| term.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(buf_text.contains("Effort"));
    assert!(buf_text.contains("(current)"));
    assert!(buf_text.contains("low"));
    assert!(buf_text.contains("medium"));

    // Navigate down to Orchestrator (index 3 in MockAcpBackend)
    for _ in 0..3 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
        )
        .await;
    }
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let orch_text: String = (0..32)
        .map(|y| {
            (0..100)
                .map(|x| term.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(orch_text.contains("Planner"));
    assert!(orch_text.contains("Executor"));

    // Tab enters PlannerModel, Right cycles Planner model, Tab -> PlannerEffort, Down -> ExecutorEffort
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.model_picker_focus, ModelPickerFocus::PlannerModel);
    let initial_planner = app.orch_config.planner.family.clone();
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    assert_ne!(app.orch_config.planner.family, initial_planner);

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.model_picker_focus, ModelPickerFocus::PlannerEffort);

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.model_picker_focus, ModelPickerFocus::ExecutorEffort);

    // Enter applies Orchestrator and persists settings.json without losing userPref
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);
    assert!(
        app.current_model_id
            .as_deref()
            .is_some_and(|id| id.contains("orchestrator"))
    );

    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).unwrap()).unwrap();
    assert_eq!(saved["userPref"], "keep-me");
    assert!(saved["orchestrator"]["planner"].as_str().is_some());
    // The executor was not changed, so agy keeps deciding
    assert!(saved["orchestrator"]["executor"].is_null());
    let _ = std::fs::remove_dir_all(&dir);
}

fn sample_png_bytes() -> Vec<u8> {
    use std::io::Cursor;
    let img = image::RgbImage::from_fn(8, 8, |x, y| {
        image::Rgb([(x * 30) as u8, (y * 30) as u8, 220])
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[tokio::test]
async fn image_attachment_inline_preview_modal_removal_and_acp_delivery() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    let backend: Arc<dyn AcpBackend> = mock.clone();
    let _ = backend.initialize().await.unwrap();
    let sess = backend
        .load_session("demo-session-001", "/tmp")
        .await
        .unwrap();
    let mut app = AppState::new(Config::default(), "/tmp".to_string());
    app.is_demo = true;
    app.orch_settings_path = None;
    app.last_model_path = None;
    app.config_save_path = None;
    app.apply_session_init(sess, false);
    while let Ok(ev) = rx.try_recv() {
        app.handle_backend_event(ev);
    }

    let png = sample_png_bytes();
    let img1 = decode_image_attachment(1, png.clone(), None).unwrap();
    let img2 = decode_image_attachment(2, png, None).unwrap();
    app.composer.images.push(img1);
    app.composer.images.push(img2);
    app.composer.next_image_id = 3;

    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("Attachments (2)"));
    assert!(screen.contains("Img #1"));
    assert!(screen.contains("Img #2"));
    assert!(screen.contains("[×]"));

    // Click `[×]` on the first image to remove it cleanly
    let (id, rect) = app.image_remove_rects[0];
    assert_eq!(id, 1);
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert_eq!(app.composer.images.len(), 1);
    assert_eq!(app.composer.images[0].id, 2);

    // Alt+P opens zoomed ImagePreview modal, Esc closes it
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::ImagePreview);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("Image Preview (1/1)"));
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);

    // Send prompt with remaining attached image (even with text) -> MockAcpBackend receives it
    app.composer.insert_str("inspect screenshot");
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert!(app.composer.images.is_empty());
    let sent = mock.last_sent_images.lock().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].mime_type, "image/png");

    // Re-attach an image and verify Alt+X and empty-text Backspace remove it
    app.composer
        .images
        .push(decode_image_attachment(3, sample_png_bytes(), None).unwrap());
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
    )
    .await;
    assert!(app.composer.images.is_empty());

    app.composer
        .images
        .push(decode_image_attachment(4, sample_png_bytes(), None).unwrap());
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
    )
    .await;
    assert!(app.composer.images.is_empty());
}

#[tokio::test]
async fn bracketed_paste_and_ctrl_shift_v_focus_composer_and_insert_text() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Conversation;
    handle_paste_event(&mut app, "line one\nline two");
    assert_eq!(app.focus, Focus::Composer);
    assert_eq!(app.composer.lines, vec!["line one", "line two"]);
}

#[tokio::test]
async fn modals_are_transparent_in_glass_mode_and_sidebar_shows_thinking_and_live_cmd() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    assert_eq!(app.palette.bg_elevated, ratatui::style::Color::Reset);
    assert_eq!(app.palette.bg_base, ratatui::style::Color::Reset);

    // Emit an in-progress shell command update to verify live Running pane & Thinking tab
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: "demo-session-001".to_string(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "live_cmd_99".to_string(),
            name: Some("run_command".to_string()),
            args: Some(serde_json::json!({ "CommandLine": "cargo clippy --all-targets" })),
            status: Some("in_progress".to_string()),
            kind: Some("execute".to_string()),
            title: Some("Run clippy".to_string()),
            content: vec![ToolContentBlock::Text {
                text: "Checking xagy v0.1.0...".to_string(),
            }],
            ..Default::default()
        }),
    });

    let mut term = Terminal::new(TestBackend::new(130, 36)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("Thinking"));
    assert!(screen.contains("Running (1)"));
    assert!(screen.contains("cargo clippy --all-targets"));
    assert!(screen.contains("Checking xagy"));
    // Real thinking from MockAcpBackend appears in Thinking tab
    assert!(screen.contains("session/cancel"));

    // Usage modal keeps transparent glass background in glass mode
    app.modal = ActiveModal::UsageModal;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let center = &term.backend().buffer()[(65, 18)];
    assert_eq!(center.bg, ratatui::style::Color::Reset);
}

#[tokio::test]
async fn usage_and_settings_modals_render_and_persist_agy_settings() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy_settings_modal_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");
    std::fs::write(
        &settings_path,
        r#"{"toolPermission":"request-review","customKeep":"yes"}"#,
    )
    .unwrap();
    app.orch_settings_path = Some(settings_path.clone());

    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();

    // Open /usage via Alt+U
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::UsageModal);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let usage_txt = buffer_to_string(&term);
    assert!(usage_txt.contains("Session Token Usage"));
    assert!(usage_txt.contains("Gemini Models"));
    assert!(usage_txt.contains("Weekly Limit"));

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;

    // Open /settings via Alt+S, move down to Tool Permission, press Right -> saves "proceed-in-sandbox"
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::Panel);
    let select = |app: &mut AppState, id: &str| {
        let panel = app.panel.as_mut().unwrap();
        panel.select_id(id);
        assert_eq!(panel.current().unwrap().id, id);
    };
    select(&mut app, "agy:toolPermission");
    press(&mut app, &backend, KeyCode::Right).await;
    assert_eq!(
        app.agy_settings.text("toolPermission"),
        "proceed-in-sandbox"
    );
    // Settings of agy's own screen would do nothing here
    let rows = &app.panel.as_ref().unwrap().rows;
    assert!(rows.iter().all(|r| r.id != "agy:altScreenMode"));

    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).unwrap()).unwrap();
    assert_eq!(saved["customKeep"], "yes");
    assert_eq!(saved["toolPermission"], "proceed-in-sandbox");
    // Nothing else may be written: agy's other defaults stay agy's own business
    assert_eq!(saved.as_object().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn kitty_graphics_placements_emit_for_inline_and_zoom_and_clear_on_other_modals() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.kitty_graphics = true;
    app.composer
        .images
        .push(decode_image_attachment(1, sample_png_bytes(), None).unwrap());

    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.kitty_placements.len(), 1);
    assert_eq!(app.kitty_placements[0].id, 1);
    assert!(app.kitty_placements[0].rect.width > 0);
    assert!(app.kitty_placements[0].rect.height > 0);

    // Zoomed modal emits a high-res zoomed placement
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT),
    )
    .await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.kitty_placements.len(), 1);
    assert_eq!(app.kitty_placements[0].id, 10_001);

    // Other modals clear Kitty placements so images never bleed over dialogs
    app.modal = ActiveModal::Help;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(app.kitty_placements.is_empty());
}

#[tokio::test]
async fn selection_hugs_text_without_trailing_white_and_copies_connected_line() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    app.sidebar_open = false;
    app.turns.clear();
    app.turns.push(Turn::Assistant {
        text: "Alpha `inline_code` beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega."
            .to_string(),
        thinking: String::new(),
        thinking_expanded: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        streaming: false,
        message_id: None,
    });
    app.render_dirty = true;

    let mut term = Terminal::new(TestBackend::new(72, 24)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    // Locate the first line ("Alpha inline_code ...") and second wrapped line ("...omega.")
    let mut y1 = None;
    let mut y2 = None;
    for y in app.main_pane_rect.y..app.main_pane_rect.y + app.main_pane_rect.height {
        let row: String = (0..72).map(|x| app.screen[(x, y)].symbol()).collect();
        if row.contains("Alpha inline_code") {
            y1 = Some(y);
        }
        if row.contains("omega.") {
            y2 = Some(y);
        }
    }
    let y1 = y1.expect("first wrapped line should render without double inline-code spaces");
    let y2 = y2.expect("second wrapped line should render");
    assert!(y2 > y1, "sentence should soft-wrap across multiple lines");

    // Drag from start of y1 all the way past the end of y2 (x = 70)
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: y1,
            modifiers: KeyModifiers::NONE,
        },
    );
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 70,
            row: y2,
            modifiers: KeyModifiers::NONE,
        },
    );
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    // Trailing blank cell far right of y2 must NOT be reversed-highlighted
    assert!(
        !term.backend().buffer()[(69, y2)]
            .modifier
            .contains(ratatui::style::Modifier::REVERSED)
    );

    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 70,
            row: y2,
            modifiers: KeyModifiers::NONE,
        },
    );

    let copied = app.last_copied_text.as_deref().unwrap_or("");
    assert!(
        !copied.contains('\n'),
        "wrapped prose must join into one line: {copied:?}"
    );
    assert!(!copied.starts_with(' '));
    assert!(
        !copied.contains("  "),
        "must not have double spaces: {copied:?}"
    );
    assert!(copied.contains("Alpha inline_code beta"));
    assert!(copied.ends_with("omega."));
}

#[tokio::test]
async fn conversation_hides_tool_checkmark_clutter_header_clean_and_composer_divided() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    let mut term = Terminal::new(TestBackend::new(130, 36)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    // Header (row 0) should NOT contain the long session title
    let header_row: String = (0..130)
        .map(|x| term.backend().buffer()[(x, 0)].symbol())
        .collect();
    assert!(header_row.contains("xagy"));
    assert!(!header_row.contains("Demo session"));

    // Main conversation pane should NOT show cluttered "✓ read_file" / "✓ edit_file" lines
    let conv_text: String = (app.main_pane_rect.y
        ..app.main_pane_rect.y + app.main_pane_rect.height)
        .map(|y| {
            (app.main_pane_rect.x..app.main_pane_rect.x + app.main_pane_rect.width)
                .map(|x| term.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!conv_text.contains("✓ read_file"));
    assert!(!conv_text.contains("✓ edit_file"));

    // Composer has a horizontal hairline '─' directly above the bottom key legend row
    let legend_y = app.composer_rect.y + app.composer_rect.height - 1;
    let divider_y = legend_y - 1;
    let legend_row: String = (0..130)
        .map(|x| term.backend().buffer()[(x, legend_y)].symbol())
        .collect();
    let divider_row: String = (0..130)
        .map(|x| term.backend().buffer()[(x, divider_y)].symbol())
        .collect();
    assert!(legend_row.contains("Enter send"));
    assert!(divider_row.chars().all(|c| c == '─'));
}

#[tokio::test]
async fn slash_commands_color_valid_vs_typo_in_composer_and_sent_chat() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Composer;
    app.composer.insert_str("/goal fix bug");
    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    // Locate the '/goal fix bug' line in the composer area
    let mut found_y = None;
    let mut g_x = None;
    for y in app.composer_rect.y..app.composer_rect.y + app.composer_rect.height {
        let row: String = (0..110)
            .map(|x| term.backend().buffer()[(x, y)].symbol())
            .collect();
        if let Some(pos) = row.find("/goal") {
            found_y = Some(y);
            g_x = Some(pos as u16);
            break;
        }
    }
    let y = found_y.expect("/goal should render in composer");
    let x = g_x.unwrap();
    let slash_cell = &term.backend().buffer()[(x, y)];
    assert_eq!(slash_cell.fg, app.palette.success);
    assert!(slash_cell.modifier.contains(ratatui::style::Modifier::BOLD));

    // Typo '/gola' highlights red + underlined
    app.composer.clear();
    app.composer.insert_str("/gola fix bug");
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let typo_cell = &term.backend().buffer()[(x, y)];
    assert_eq!(typo_cell.fg, app.palette.error);
    assert!(
        typo_cell
            .modifier
            .contains(ratatui::style::Modifier::UNDERLINED)
    );

    // Send '/goal verify everything' -> sent turn retains green highlight in conversation
    app.composer.clear();
    app.composer.insert_str("/goal verify everything");
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let mut chat_goal_fg = None;
    for cy in app.main_pane_rect.y..app.main_pane_rect.y + app.main_pane_rect.height {
        let row: String = (0..app.main_pane_rect.x + app.main_pane_rect.width)
            .map(|cx| term.backend().buffer()[(cx, cy)].symbol())
            .collect();
        if let Some(pos) = row.find("/goal verify") {
            chat_goal_fg = Some(term.backend().buffer()[(pos as u16, cy)].fg);
            break;
        }
    }
    assert_eq!(chat_goal_fg, Some(app.palette.success));
}

#[tokio::test]
async fn pasted_image_renders_in_main_chat_and_zoom_modal_deletes_without_getting_stuck() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.kitty_graphics = true;
    let img = decode_image_attachment(7, sample_png_bytes(), None).unwrap();
    app.composer.images.push(img);

    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();

    // Open ImagePreview via Alt+P
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::ImagePreview);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(app.preview_remove_rect.is_some());
    assert!(app.preview_close_rect.is_some());

    // Alt+X while in ImagePreview deletes the image and automatically closes the modal (never stuck!)
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
    )
    .await;
    assert!(app.composer.images.is_empty());
    assert_eq!(app.modal, ActiveModal::None);

    // Re-attach 2 images, open zoom preview, click `[× Remove]` then click outside to close
    app.composer
        .images
        .push(decode_image_attachment(8, sample_png_bytes(), None).unwrap());
    app.composer
        .images
        .push(decode_image_attachment(9, sample_png_bytes(), None).unwrap());
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT),
    )
    .await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let rm_rect = app.preview_remove_rect.unwrap();
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rm_rect.x,
            row: rm_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert_eq!(app.composer.images.len(), 1);
    assert_eq!(app.modal, ActiveModal::ImagePreview);

    // Click outside popup (0, 0) -> closes ImagePreview cleanly
    handle_mouse_event(
        &mut app,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert_eq!(app.modal, ActiveModal::None);

    // Send prompt with remaining image -> image renders inside main conversation chat!
    app.composer.insert_str("look at this image");
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let conv_text = buffer_to_string(&term);
    assert!(conv_text.contains("Img #8"));
    assert_eq!(app.transcript.images().count(), 1);
    assert!(
        app.kitty_placements.iter().any(|p| p.id == 20_008),
        "expected main chat Kitty placement 20_008, got {:?}",
        app.kitty_placements
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn model_picker_remembers_and_restores_last_used_model_across_new_sessions() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy_persist_model_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let lm_path = dir.join("last_model.json");
    let set_path = dir.join("settings.json");
    app.last_model_path = Some(lm_path.clone());
    app.orch_settings_path = Some(set_path.clone());

    // Select Claude Sonnet 5.5 via Alt+M -> Enter
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT),
    )
    .await;
    for _ in 0..5 {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
        )
        .await;
    }
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    let chosen = app.current_model_id.clone().unwrap();
    assert!(chosen.starts_with("claude-sonnet-5-5"));
    assert!(lm_path.exists());

    // Run `/new` -> MockAcpBackend initializes with gemini-4-neon-high, restore_last_model restores chosen!
    app.focus = Focus::Composer;
    app.composer.insert_str("/new");
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.current_model_id.as_deref(), Some(chosen.as_str()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn usage_modal_shows_countdown_never_overflows_and_keeps_cached_bars_while_refreshing() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    app.usage_data = Some(xagy::app::agy_data::UsageData {
        description: "Quota".to_string(),
        groups: vec![xagy::app::agy_data::QuotaGroup {
            name: "Gemini Models".to_string(),
            description: String::new(),
            buckets: vec![xagy::app::agy_data::QuotaBucket {
                id: "gemini-weekly".to_string(),
                name: "Weekly Limit Remaining".to_string(),
                description: "refreshes in 4d".to_string(),
                window: "weekly".to_string(),
                remaining_fraction: Some(0.09),
                remaining_amount: None,
                reset_time: "2030-12-08T06:51:30Z".to_string(),
                disabled: false,
            }],
        }],
    });
    app.usage_loading = true;
    app.usage_fetched_at = Some(std::time::Instant::now());
    app.modal = ActiveModal::UsageModal;

    let mut term = Terminal::new(TestBackend::new(76, 22)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let txt = buffer_to_string(&term);
    assert!(txt.contains("Weekly Limit Remaining"));
    assert!(txt.contains("Refreshes in "));
    assert!(txt.contains("refreshing"));
    assert!(!txt.contains("2030-12-"));
}

#[tokio::test]
async fn theme_picker_two_pane_preview_cancel_persist_and_sync() {
    let (mut app, backend, _rx) = setup_demo_app().await;

    // 1. Default theme is clean Ocean Blue
    assert_eq!(app.config.theme.mode, ThemeMode::Dark);
    assert_eq!(app.config.theme.preset, ThemePreset::OceanBlue);
    assert_eq!(app.palette.accent_primary_rgb, (108, 178, 255));

    // 2. Open two-pane theme picker via Alt+T
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::ThemePicker);
    assert_eq!(app.theme_picker_pane, ThemePickerPane::Left);

    let mut term = Terminal::new(TestBackend::new(110, 34)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("CATEGORIES"));
    assert!(screen.contains("PRESETS"));
    assert!(screen.contains("LIVE SYNC"));
    assert!(screen.contains("TERMINAL"));
    assert!(screen.contains("Themes"));
    assert!(screen.contains("Matugen"));
    assert!(screen.contains("Caelestia"));
    assert!(screen.contains("Ocean Blue"));
    assert!(screen.contains("Tokyo Night"));
    assert!(screen.contains("Glacial Mint"));

    // 3. Move to right pane and preview Tokyo Night, then Esc cancels & reverts
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.theme_picker_pane, ThemePickerPane::Right);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.config.theme.preset, ThemePreset::TokyoNight);
    assert_eq!(app.palette.accent_primary_rgb, (122, 162, 247));

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(app.config.theme.preset, ThemePreset::OceanBlue);
    assert_eq!(app.palette.accent_primary_rgb, (108, 178, 255));

    // 4. Open via /theme slash command, select Tokyo Night, press Enter -> persists to config.toml
    let dir = std::env::temp_dir().join(format!("xagy-theme-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tmp_cfg = dir.join("config.toml");
    app.config_save_path = Some(tmp_cfg.clone());

    for ch in "/theme".chars() {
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
    assert_eq!(app.modal, ActiveModal::ThemePicker);

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
    )
    .await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(app.config.theme.preset, ThemePreset::TokyoNight);
    let loaded = Config::load_from(&tmp_cfg).unwrap();
    assert_eq!(loaded.theme.preset, ThemePreset::TokyoNight);
    assert_eq!(loaded.theme.mode, ThemeMode::Dark);

    // 5. Open via Alt+T, focus Matugen then Caelestia on Left pane, press Enter -> Watcher sync
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.theme_picker_pane, ThemePickerPane::Left);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.config.theme.mode, ThemeMode::Watcher);
    assert_eq!(app.config.theme.watcher_source, WatcherSource::Matugen);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let matugen_screen = buffer_to_string(&term);
    assert!(matugen_screen.contains("MATUGEN"));

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.config.theme.watcher_source, WatcherSource::Caelestia);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(app.config.theme.mode, ThemeMode::Watcher);
    assert_eq!(app.config.theme.watcher_source, WatcherSource::Caelestia);
    assert!(app.theme_watcher_dirty);

    let saved = Config::load_from(&tmp_cfg).unwrap();
    assert_eq!(saved.theme.mode, ThemeMode::Watcher);
    assert_eq!(saved.theme.watcher_source, WatcherSource::Caelestia);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn floating_command_popup_hides_overlapping_kitty_chat_images() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.kitty_graphics = true;
    app.composer
        .images
        .push(decode_image_attachment(8, sample_png_bytes(), None).unwrap());
    app.composer.next_image_id = 9;
    app.composer.insert_str("look at this image");
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    )
    .await;

    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(
        app.kitty_placements.iter().any(|p| p.id == 20_008),
        "expected chat image placement 20_008 before opening popup"
    );

    // Attach an extra composer image below the popup and type `/u` for a popup tall enough to overlap
    app.composer
        .images
        .push(decode_image_attachment(9, sample_png_bytes(), None).unwrap());
    for ch in "/u".chars() {
        handle_key_event(
            &mut app,
            &backend,
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
        )
        .await;
    }
    assert!(app.composer.cmd_popup.active);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let popup_screen = buffer_to_string(&term);
    assert!(popup_screen.contains("/usage"));
    assert!(
        app.kitty_placements.iter().all(|p| p.id != 20_008),
        "overlapping chat image 20_008 must be hidden while /command popup is visible"
    );
    assert!(
        app.kitty_placements.iter().any(|p| p.id == 9),
        "non-overlapping composer thumbnail 9 should remain visible"
    );

    // Dismiss popup with Esc -> chat image placement 20_008 returns
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    )
    .await;
    assert!(!app.composer.cmd_popup.active);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(
        app.kitty_placements.iter().any(|p| p.id == 20_008),
        "chat image placement 20_008 must return after dismissing popup"
    );
}

async fn press(app: &mut AppState, backend: &Arc<dyn AcpBackend>, code: KeyCode) {
    handle_key_event(app, backend, KeyEvent::new(code, KeyModifiers::NONE)).await;
}

async fn type_keys(app: &mut AppState, backend: &Arc<dyn AcpBackend>, keys: &str) {
    for ch in keys.chars() {
        press(app, backend, KeyCode::Char(ch)).await;
    }
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[tokio::test]
async fn vim_mode_is_off_by_default_and_toggles_persistently() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!("xagy-vim-test-{}", std::process::id()));
    let path = dir.join("config.toml");
    app.config_save_path = Some(path.clone());

    // Off: Esc still goes straight to the chat and `i` comes back
    assert!(!app.config.ui.vim_mode);
    app.focus = Focus::Composer;
    type_keys(&mut app, &backend, "hello").await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.focus, Focus::Conversation);
    type_keys(&mut app, &backend, "idd").await;
    assert_eq!(app.composer.text(), "hellodd");

    app.composer.clear();
    type_keys(&mut app, &backend, "/vim").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.config.ui.vim_mode);
    assert!(app.composer.is_empty());
    assert!(Config::load_from(&path).unwrap().ui.vim_mode);

    // Off again from the settings modal
    type_keys(&mut app, &backend, "/settings").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    app.panel.as_mut().unwrap().select_id("vim");
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.config.ui.vim_mode);
    assert!(!Config::load_from(&path).unwrap().ui.vim_mode);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn vim_mode_edits_prompt_and_moves_between_modes() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.config.ui.vim_mode = true;
    app.focus = Focus::Composer;
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();

    type_keys(&mut app, &backend, "fix the old bug").await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("INSERT"));

    // Ctrl+[ is Esc, which stays in the prompt
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('['), KeyModifiers::CONTROL),
    )
    .await;
    assert_eq!(app.focus, Focus::Composer);
    type_keys(&mut app, &backend, "bbciwnew").await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.composer.text(), "fix the new bug");
    type_keys(&mut app, &backend, "u").await;
    assert_eq!(app.composer.text(), "fix the old bug");

    type_keys(&mut app, &backend, "0ve").await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("VISUAL"));
    let reversed = term
        .backend()
        .buffer()
        .content()
        .iter()
        .filter(|c| c.modifier.contains(ratatui::style::Modifier::REVERSED))
        .count();
    assert_eq!(reversed, 3);
    press(&mut app, &backend, KeyCode::Esc).await;

    // Paste at the end of the line goes after the cursor, not before the last letter
    type_keys(&mut app, &backend, "$").await;
    handle_paste_event(&mut app, "s!");
    assert_eq!(app.composer.text(), "fix the old bugs!");
    press(&mut app, &backend, KeyCode::Esc).await;

    // Esc from NORMAL reads the chat: gg / G move, glass is untouched
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.focus, Focus::Conversation);
    let glass = app.config.theme.glass;
    app.conv_max_scroll = 50;
    type_keys(&mut app, &backend, "G").await;
    assert_eq!(app.conv_scroll, 50);
    type_keys(&mut app, &backend, "gg").await;
    assert_eq!(app.conv_scroll, 0);
    assert_eq!(app.config.theme.glass, glass);
    type_keys(&mut app, &backend, "i").await;
    press(&mut app, &backend, KeyCode::Esc).await;

    // Enter sends from NORMAL, then k recalls the prompt and j returns to an empty one
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.composer.is_empty());
    type_keys(&mut app, &backend, "k").await;
    assert_eq!(app.composer.text(), "fix the old bugs!");
    type_keys(&mut app, &backend, "j").await;
    assert!(app.composer.is_empty());

    // `/` in an empty prompt opens the command menu; Ctrl+N moves in it
    type_keys(&mut app, &backend, "/").await;
    assert!(app.composer.cmd_popup.active);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL),
    )
    .await;
    assert_eq!(app.composer.cmd_popup.selected, 1);
}

#[tokio::test]
async fn mouse_wheel_scrolls_command_and_file_popups_and_click_accepts() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Composer;
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let conv_scroll = app.conv_scroll;

    type_keys(&mut app, &backend, "/").await;
    let all = app.filtered_slash_commands();
    assert!(all.len() > 10, "the menu must not hide commands");
    for _ in 0..all.len() + 5 {
        handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollDown, 5, 5));
    }
    assert_eq!(app.composer.cmd_popup.selected, all.len() - 1);
    assert_eq!(app.conv_scroll, conv_scroll);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let last = format!("/{}", all.last().unwrap().name);
    assert!(buffer_to_string(&term).contains(&last));

    // Click /help while the list is scrolled
    let target = all.iter().position(|c| c.name == "help").unwrap();
    app.composer.cmd_popup.selected = target;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let rows = app.popup_rows_rect.unwrap();
    let y = rows.y + (target - app.composer.cmd_popup.scroll) as u16;
    app.composer.cmd_popup.selected = 0;
    let click = mouse(MouseEventKind::Down(MouseButton::Left), rows.x + 3, y);
    handle_mouse_input(&mut app, &backend, click).await;
    assert_eq!(app.modal, ActiveModal::Help);
    assert!(app.composer.is_empty());

    // Help and settings scroll too, without moving the chat behind them
    let mut small = Terminal::new(TestBackend::new(100, 20)).unwrap();
    for _ in 0..300 {
        handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollDown, 5, 5));
    }
    small.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&small).contains("Talk instead of typing (Alt+V)"));
    app.modal = ActiveModal::None;
    type_keys(&mut app, &backend, "/settings").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollDown, 5, 5));
    assert_eq!(app.panel.as_ref().unwrap().selected, 2);
    app.modal = ActiveModal::None;

    app.workspace_files = (0..30).map(|i| format!("src/file_{i:02}.rs")).collect();
    type_keys(&mut app, &backend, "@").await;
    for _ in 0..20 {
        handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollDown, 5, 5));
    }
    handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollUp, 5, 5));
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("src/file_19.rs"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.composer.text(), "@src/file_19.rs ");
}

/// Send a prompt and wait until agy has started answering.
async fn start_working(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    rx: &mut mpsc::UnboundedReceiver<BackendEvent>,
) {
    app.focus = Focus::Composer;
    app.composer.vim.mode = VimMode::Insert;
    type_keys(app, backend, "go").await;
    press(app, backend, KeyCode::Enter).await;
    app.handle_backend_event(rx.recv().await.unwrap());
    assert!(app.streaming);
}

async fn finish_working(app: &mut AppState, rx: &mut mpsc::UnboundedReceiver<BackendEvent>) {
    while app.streaming {
        app.handle_backend_event(rx.recv().await.unwrap());
    }
}

#[tokio::test]
async fn esc_interrupts_once_normally_and_twice_in_vim_mode() {
    let (mut app, backend, mut rx) = setup_demo_app().await;
    let interrupted = |app: &AppState| matches!(app.turns.last(), Some(Turn::Interrupted));

    start_working(&mut app, &backend, &mut rx).await;
    // An open menu closes first
    type_keys(&mut app, &backend, "/").await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(!app.cancelling);
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.cancelling);
    assert_eq!(app.focus, Focus::Composer);
    finish_working(&mut app, &mut rx).await;
    assert!(interrupted(&app) && !app.is_animating());

    // Idle again: Esc goes back to switching focus
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.focus, Focus::Conversation);

    app.composer.clear();
    app.config.ui.vim_mode = true;
    start_working(&mut app, &backend, &mut rx).await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(!app.cancelling && app.esc_armed());
    assert_eq!(app.composer.vim.mode, VimMode::Normal);
    // Another key in between starts over
    type_keys(&mut app, &backend, "l").await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(!app.cancelling);
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.cancelling);
    assert_eq!(app.focus, Focus::Composer);
    finish_working(&mut app, &mut rx).await;
    assert!(interrupted(&app));
}

#[tokio::test]
async fn working_pulse_shows_only_while_agy_works() {
    let (mut app, backend, mut rx) = setup_demo_app().await;
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    let mut screen = |app: &mut AppState| {
        term.draw(|f| ui::draw(f, app)).unwrap();
        buffer_to_string(&term)
    };

    // Replayed history must not look like live work
    let idle = screen(&mut app);
    assert!(!idle.contains("to interrupt") && !idle.contains("streaming"));

    start_working(&mut app, &backend, &mut rx).await;
    let busy = screen(&mut app);
    assert!(busy.contains("Thinking  0s · Esc to interrupt"));
    // Still visible after scrolling away from the newest line
    app.conv_follow_tail = false;
    app.conv_scroll = 0;
    assert!(screen(&mut app).contains("Esc to interrupt"));

    // A tool cut off by the interrupt does not keep spinning
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: app.session_id.clone().unwrap(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "cut-off".to_string(),
            status: Some("in_progress".to_string()),
            ..Default::default()
        }),
    });
    assert!(screen(&mut app).contains("Running tool"));
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(screen(&mut app).contains("Stopping"));
    finish_working(&mut app, &mut rx).await;
    assert!(!app.is_animating());
    let done = screen(&mut app);
    assert!(!done.contains("to interrupt") && !done.contains("Stopping"));
    assert_eq!(done.matches("⎿ Interrupted").count(), 1);
}

#[tokio::test]
async fn alt_1_and_alt_2_toggle_side_panels_in_every_mode() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    let mut visible = |app: &mut AppState| {
        term.draw(|f| ui::draw(f, app)).unwrap();
        let s = buffer_to_string(&term);
        (s.contains("Files(1)"), s.contains("Live Activity"))
    };
    let alt = |n| KeyEvent::new(KeyCode::Char(n), KeyModifiers::ALT);

    // Same result while typing, in vim INSERT and in vim NORMAL
    for (vim, mode) in [
        (false, VimMode::Insert),
        (true, VimMode::Insert),
        (true, VimMode::Normal),
    ] {
        app.config.ui.vim_mode = vim;
        app.composer.vim.mode = mode;
        app.focus = Focus::Composer;
        assert_eq!(visible(&mut app), (true, true));
        handle_key_event(&mut app, &backend, alt('1')).await;
        assert_eq!(visible(&mut app), (false, true));
        handle_key_event(&mut app, &backend, alt('2')).await;
        assert!(!app.sidebar_open);
        assert_eq!(visible(&mut app), (false, false));
        handle_key_event(&mut app, &backend, alt('1')).await;
        assert_eq!(visible(&mut app), (true, false));
        handle_key_event(&mut app, &backend, alt('2')).await;
        assert!(app.composer.is_empty());
    }

    // From another tab Alt+1 goes to Thinking first instead of hiding the panel
    app.sidebar_tab = SidebarTab::Files;
    handle_key_event(&mut app, &backend, alt('1')).await;
    assert_eq!(app.sidebar_tab, SidebarTab::Thinking);
    assert_eq!(visible(&mut app), (true, true));

    // Hiding the focused panel gives focus back to the chat
    app.focus = Focus::Sidebar;
    handle_key_event(&mut app, &backend, alt('1')).await;
    assert_eq!(app.focus, Focus::Conversation);
}

#[tokio::test]
async fn common_editing_keys_undo_and_history_work_in_the_prompt() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Composer;
    let ctrl = |code| KeyEvent::new(code, KeyModifiers::CONTROL);
    let redo = KeyEvent::new(
        KeyCode::Char('z'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    );

    type_keys(&mut app, &backend, "fix the bug").await;
    handle_key_event(&mut app, &backend, ctrl(KeyCode::Backspace)).await;
    assert_eq!(app.composer.text(), "fix the ");
    handle_key_event(&mut app, &backend, ctrl(KeyCode::Char('z'))).await;
    assert_eq!(app.composer.text(), "fix the bug");
    handle_key_event(&mut app, &backend, redo).await;
    assert_eq!(app.composer.text(), "fix the ");
    // Typing is undone a word at a time, back to nothing
    for want in ["fix the bug", "fix the", "fix", ""] {
        handle_key_event(&mut app, &backend, ctrl(KeyCode::Char('z'))).await;
        assert_eq!(app.composer.text().trim_end(), want);
    }

    // Deleting a word inside `/command` keeps the menu in step
    type_keys(&mut app, &backend, "/usa").await;
    assert!(app.composer.cmd_popup.active);
    handle_key_event(&mut app, &backend, ctrl(KeyCode::Backspace)).await;
    assert_eq!(app.composer.cmd_popup.query, "");
    handle_key_event(&mut app, &backend, ctrl(KeyCode::Char('u'))).await;
    assert!(app.composer.is_empty() && !app.composer.cmd_popup.active);

    // ↑ ↓ walk the history and give the draft back
    app.composer.history = vec!["first".into(), "second\nline".into()];
    type_keys(&mut app, &backend, "draft").await;
    for (code, want) in [
        (KeyCode::Up, "second\nline"),
        (KeyCode::Up, "first"),
        (KeyCode::Down, "second\nline"),
        (KeyCode::Down, "draft"),
        (KeyCode::Down, "draft"),
    ] {
        press(&mut app, &backend, code).await;
        assert_eq!(app.composer.text(), want);
    }

    // PageUp scrolls the chat without leaving the prompt
    app.conv_max_scroll = 100;
    app.conv_scroll = 100;
    press(&mut app, &backend, KeyCode::PageUp).await;
    assert!(app.conv_scroll < 100 && app.focus == Focus::Composer);

    // Vim INSERT has the same keys, and `u` undoes them
    app.composer.clear();
    app.config.ui.vim_mode = true;
    type_keys(&mut app, &backend, "one two").await;
    handle_key_event(&mut app, &backend, ctrl(KeyCode::Backspace)).await;
    assert_eq!(app.composer.text(), "one ");
    press(&mut app, &backend, KeyCode::Esc).await;
    type_keys(&mut app, &backend, "u").await;
    assert_eq!(app.composer.text(), "");
}

#[tokio::test]
async fn command_line_flags_are_never_saved_to_the_config_file() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!("xagy-flags-test-{}", std::process::id()));
    let path = dir.join("config.toml");
    app.config_save_path = Some(path.clone());

    let file = Config::default();
    app.config.backend.dangerously_skip_permissions = true;
    app.config.backend.command = "other-agent".to_string();
    app.config.theme.glass = false;
    app.config_before_flags = Some((file, app.config.clone()));

    app.config.ui.sidebar_open = true; // as Settings does it
    app.toggle_vim_mode();
    let saved = Config::load_from(&path).unwrap();
    assert!(saved.ui.vim_mode && saved.ui.sidebar_open && saved.theme.glass);
    assert!(!saved.backend.dangerously_skip_permissions);
    assert_eq!(saved.backend.command, "agy");
    assert!(app.config.backend.dangerously_skip_permissions);
    std::fs::remove_dir_all(dir).unwrap();
}

fn draw(app: &mut AppState) -> String {
    let mut term = Terminal::new(TestBackend::new(130, 40)).unwrap();
    term.draw(|f| ui::draw(f, app)).unwrap();
    buffer_to_string(&term)
}

async fn command(app: &mut AppState, backend: &Arc<dyn AcpBackend>, text: &str) {
    app.focus = Focus::Composer;
    app.composer.clear();
    app.composer.insert_str(text);
    press(app, backend, KeyCode::Enter).await;
}

fn permission(id: u64) -> BackendEvent {
    BackendEvent::PermissionRequested(xagy::acp::protocol::PermissionRequest {
        rpc_id: serde_json::json!(id),
        session_id: "demo-session-001".into(),
        tool_call: None,
        options: vec![xagy::acp::protocol::PermissionOption {
            option_id: "ok".into(),
            name: format!("Allow {id}"),
            kind: "allow_once".into(),
        }],
        meta: None,
    })
}

#[tokio::test]
async fn requests_from_agy_wait_in_line_and_questions_are_answered() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    let backend: Arc<dyn AcpBackend> = mock.clone();
    let (mut app, _, _rx2) = setup_demo_app().await;

    let question = xagy::acp::protocol::QuestionRequest::parse(
        serde_json::json!("7"),
        &serde_json::json!({ "sessionId": "demo-session-001",
            "message": "The agent has a question.",
            "requestedSchema": { "properties": {
                "q1": { "type": "string", "title": "Tea or coffee?", "oneOf": [
                    { "const": "1", "title": "Tea" }, { "const": "2", "title": "Coffee" }] },
                "q1_other": { "type": "string" } } } }),
    )
    .unwrap();
    app.handle_backend_event(permission(1));
    app.handle_backend_event(permission(2));
    app.handle_backend_event(BackendEvent::QuestionAsked(question));

    assert!(draw(&mut app).contains("Allow 1"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(draw(&mut app).contains("Allow 2"));
    press(&mut app, &backend, KeyCode::Enter).await;
    let screen = draw(&mut app);
    assert!(screen.contains("Tea or coffee?") && screen.contains("Other:"));
    press(&mut app, &backend, KeyCode::Down).await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.modal, ActiveModal::None);
    let answers = mock.answers.lock().await;
    let want = serde_json::json!({ "q1": "2" })
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(
        *answers,
        [xagy::acp::protocol::QuestionAnswer::Accept(want)]
    );
}

#[tokio::test]
async fn unknown_commands_never_cost_a_prompt() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let turns = app.turns.len();

    // A typo
    command(&mut app, &backend, "/permisions").await;
    assert!(draw(&mut app).contains("Did you mean /permissions?"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.composer.text(), "/permisions");
    app.composer.clear();

    // Something a later agy might add
    command(&mut app, &backend, "/hologram now").await;
    assert_eq!(app.modal, ActiveModal::Confirm);
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.composer.text(), "/hologram now");
    assert!(app.job.is_none());
    assert_eq!(app.turns.len(), turns);

    // The user can still send it, and paths are ordinary text
    press(&mut app, &backend, KeyCode::Enter).await;
    press(&mut app, &backend, KeyCode::Char('s')).await;
    assert_eq!(app.turns.len(), turns + 1);
    app.streaming = false;
    command(&mut app, &backend, "/etc/hosts looks wrong").await;
    assert_eq!(app.turns.len(), turns + 2);
}

#[tokio::test]
async fn every_listed_command_does_something() {
    for c in xagy::app::commands::COMMANDS {
        let (mut app, backend, _rx) = setup_demo_app().await;
        let (ui_tx, _ui_rx) = mpsc::unbounded_channel();
        app.ui_tx = Some(ui_tx);
        let before = (
            format!("{:?}", app.config),
            app.turns.len(),
            app.session_id.clone(),
        );
        command(&mut app, &backend, &format!("/{}", c.name)).await;
        let changed = app.modal != ActiveModal::None
            || app.job.is_some()
            || app.should_quit
            || app.toast.is_some()
            || app.diff_inspector_open
            || (
                format!("{:?}", app.config),
                app.turns.len(),
                app.session_id.clone(),
            ) != before;
        assert!(changed, "/{} did nothing", c.name);
        draw(&mut app);
    }
}

#[tokio::test]
async fn messages_are_held_while_agy_works_if_agy_is_set_to_queue() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.begin_prompt();
    let turns = app.turns.len();
    command(&mut app, &backend, "also fix the docs").await;
    assert_eq!(app.queued[0].text, "also fix the docs");
    assert_eq!(app.turns.len(), turns);
    assert!(draw(&mut app).contains("1 queued"));

    // An interrupt gives it back instead of starting agy again
    let finish = |reason: &str| BackendEvent::PromptFinished {
        session_id: "demo-session-001".into(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some(reason.into()),
            usage: None,
            meta: None,
        }),
    };
    app.handle_backend_event(finish("cancelled"));
    assert!(app.queued.is_empty());
    assert_eq!(app.composer.text(), "also fix the docs");

    app.begin_prompt();
    press(&mut app, &backend, KeyCode::Enter).await;
    app.handle_backend_event(finish("end_turn"));
    xagy::app::send::send_queued(&mut app, &backend).await;
    assert!(app.queued.is_empty() && app.streaming);

    app.agy_settings
        .values
        .insert("queuedMessages".into(), "send-immediately".into());
    let turns = app.turns.len();
    command(&mut app, &backend, "now").await;
    assert_eq!(app.turns.len(), turns + 1);
}

#[tokio::test]
async fn shell_output_is_shared_with_the_next_prompt() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    let backend: Arc<dyn AcpBackend> = mock.clone();
    let (mut app, _, _rx2) = setup_demo_app().await;
    app.cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel();
    app.ui_tx = Some(ui_tx);

    command(&mut app, &backend, "!echo from-the-shell").await;
    assert!(draw(&mut app).contains("running for"));
    app.handle_ui_async_event(ui_rx.recv().await.unwrap());
    assert!(draw(&mut app).contains("  from-the-shell"));
    command(&mut app, &backend, "what was that?").await;
    let sent = mock.last_prompt.lock().await.clone();
    assert!(sent.contains("from-the-shell") && sent.ends_with("what was that?"));
    assert!(app.shell_context.is_empty());
}

#[tokio::test]
async fn side_questions_stay_out_of_the_chat() {
    let (mut app, backend, mut rx) = setup_demo_app().await;
    let turns = app.turns.len();
    command(&mut app, &backend, "/btw what is ACP?").await;
    assert_eq!(app.modal, ActiveModal::InfoModal);
    while !app.btw.as_ref().unwrap().done {
        app.handle_backend_event(rx.recv().await.unwrap());
    }
    assert!(!app.streaming);
    assert_eq!(app.turns.len(), turns);
    assert!(app.btw.as_ref().unwrap().answer.contains("what is ACP?"));
    assert!(draw(&mut app).contains("Received your prompt"));
    xagy::app::run_command::finish_btw(&mut app, &backend).await;
    assert!(app.finished_btw.is_none());
}

#[tokio::test]
async fn a_crash_of_agy_keeps_the_prompt_and_offers_a_restart() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.begin_prompt();
    app.handle_backend_event(permission(1));
    app.handle_backend_event(BackendEvent::StderrLine("error: out of memory".into()));
    app.handle_backend_event(BackendEvent::Disconnected("agy stopped".into()));
    assert!(!app.streaming);
    assert_eq!(app.modal, ActiveModal::None);
    let screen = draw(&mut app);
    assert!(screen.contains("agy stopped") && screen.contains("out of memory"));

    command(&mut app, &backend, "try again").await;
    assert_eq!(app.job, Some(Job::Reconnect));
    assert_eq!(app.composer.text(), "try again");
}

#[tokio::test]
async fn signed_out_errors_offer_to_sign_in() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: "demo-session-001".into(),
        result: Err("Authentication required".into()),
    });
    assert!(draw(&mut app).contains("Enter sign in"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.job, Some(Job::Login));
}

async fn bang(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    rx: &mut mpsc::UnboundedReceiver<xagy::app::state::UiAsyncEvent>,
    text: &str,
) {
    command(app, backend, text).await;
    let before = app.shell_cwd.clone();
    loop {
        app.handle_ui_async_event(rx.recv().await.unwrap());
        if app.shells.iter().all(|t| t.took.is_some()) {
            break;
        }
    }
    xagy::app::run_command::follow_cd(app, backend, &before).await;
}

#[tokio::test]
async fn cd_is_remembered_and_the_path_hides_while_writing_to_agy() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel();
    app.ui_tx = Some(ui_tx);
    let root = std::env::temp_dir().join(format!("xagy-cd-{}", std::process::id()));
    std::fs::create_dir_all(root.join("inner")).unwrap();
    app.cwd = root.to_string_lossy().into_owned();
    app.shell_cwd.clone_from(&app.cwd);
    app.turns.clear();

    // Before the first message agy moves along
    bang(&mut app, &backend, &mut ui_rx, "!cd inner").await;
    assert!(app.shell_cwd.ends_with("inner"), "{}", app.shell_cwd);
    assert_eq!(app.cwd, app.shell_cwd);
    let screen = draw(&mut app);
    assert!(screen.contains("YOU  ") && screen.contains("! cd inner"));
    assert!(screen.contains("→ "));

    // A failing command changes nothing, and its exit code is kept
    bang(&mut app, &backend, &mut ui_rx, "!cd nowhere-at-all").await;
    assert!(app.shell_cwd.ends_with("inner"));
    assert!(matches!(
        app.turns.last(),
        Some(Turn::Shell { ok: false, .. })
    ));

    // The path is on the line above the prompt, but not while writing to agy
    app.turns.clear();
    app.focus = Focus::Composer;
    let shown = |app: &mut AppState| draw(app).contains("inner");
    assert!(shown(&mut app));
    app.composer.insert_str("hello");
    assert!(!shown(&mut app));
    app.composer.clear();
    app.composer.insert_str("!ls");
    assert!(shown(&mut app));

    // Later agy stays, and /new moves it
    app.push_user_turn("hi".into());
    let agy = app.cwd.clone();
    bang(&mut app, &backend, &mut ui_rx, "!cd ..").await;
    assert_eq!(app.cwd, agy);
    assert_ne!(app.shell_cwd, agy);
    command(&mut app, &backend, "/new").await;
    assert_eq!(app.cwd, app.shell_cwd);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn esc_and_a_click_return_to_the_bottom_before_esc_interrupts() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    for i in 0..60 {
        app.push_user_turn(format!("message {i}"));
    }
    app.begin_prompt();
    draw(&mut app);
    assert!(app.jump_rect.is_none());

    for vim in [false, true] {
        app.config.ui.vim_mode = vim;
        app.focus = Focus::Composer;
        press(&mut app, &backend, KeyCode::PageUp).await;
        assert!(draw(&mut app).contains("Jump to bottom (Esc)"));
        press(&mut app, &backend, KeyCode::Esc).await;
        assert!(!app.cancelling && app.esc_armed_at.is_none());
        assert!(!draw(&mut app).contains("Jump to bottom"));
    }

    press(&mut app, &backend, KeyCode::PageUp).await;
    draw(&mut app);
    let r = app.jump_rect.unwrap();
    click(&mut app, &backend, r.x + 3, r.y).await;
    draw(&mut app);
    assert!(app.jump_rect.is_none() && app.conv_follow_tail);

    app.config.ui.vim_mode = false;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.cancelling);
}

async fn click(app: &mut AppState, backend: &Arc<dyn AcpBackend>, x: u16, y: u16) {
    let event = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse_input(app, backend, event).await;
}

#[tokio::test]
async fn favorites_are_on_top_of_the_session_list() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let ctrl_space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL);
    let first = |app: &AppState| app.filtered_sessions()[0].session_id.clone();

    command(&mut app, &backend, "/resume").await;
    assert!(draw(&mut app).contains(" ago"));
    press(&mut app, &backend, KeyCode::Down).await;
    handle_key_event(&mut app, &backend, ctrl_space).await;
    assert_eq!(first(&app), "demo-session-002");
    assert_eq!(app.session_selected, 0);
    assert!(draw(&mut app).contains("★"));
    // Space still belongs to the filter
    press(&mut app, &backend, KeyCode::Char(' ')).await;
    assert_eq!(app.session_query, " ");
    press(&mut app, &backend, KeyCode::Esc).await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);

    // Vim mode: filter first, then Esc for the list, then Esc to close
    app.config.ui.vim_mode = true;
    command(&mut app, &backend, "/resume").await;
    press(&mut app, &backend, KeyCode::Char('e')).await;
    assert_eq!(app.session_query, "e");
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    press(&mut app, &backend, KeyCode::Char('j')).await;
    assert_eq!((app.session_selected, app.session_query.as_str()), (1, "e"));
    press(&mut app, &backend, KeyCode::Char('k')).await;
    handle_key_event(&mut app, &backend, ctrl_space).await;
    assert!(app.favorites.is_empty());
    press(&mut app, &backend, KeyCode::Char('/')).await;
    press(&mut app, &backend, KeyCode::Backspace).await;
    assert_eq!(first(&app), "demo-session-001");
    press(&mut app, &backend, KeyCode::Esc).await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);

    // Mouse: the star, then a row twice to open it
    command(&mut app, &backend, "/resume").await;
    draw(&mut app);
    let rows = app.session_rows_rect.unwrap();
    click(&mut app, &backend, rows.x + 2, rows.y + 1).await;
    assert_eq!(first(&app), "demo-session-002");
    draw(&mut app);
    click(&mut app, &backend, rows.x + 20, rows.y + 1).await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    click(&mut app, &backend, rows.x + 20, rows.y + 1).await;
    assert_eq!(app.modal, ActiveModal::None);
}

#[tokio::test]
async fn shell_commands_have_their_own_color_in_the_prompt() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    app.focus = Focus::Composer;
    let mut term = Terminal::new(TestBackend::new(130, 40)).unwrap();
    for (text, shell) in [("!ls /usr/bin", true), ("ls usr", false)] {
        app.composer.clear();
        app.composer.insert_str(text);
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
        let buf = term.backend().buffer();
        let (x, y) = (app.composer_rect.x + 4, app.composer_rect.y + 1);
        let want = if shell {
            app.palette.warning
        } else {
            app.palette.fg_primary
        };
        for (i, ch) in text.chars().enumerate().filter(|(_, c)| *c != ' ') {
            let cell = &buf[(x + i as u16, y)];
            assert_eq!((cell.symbol(), cell.fg), (ch.to_string().as_str(), want));
        }
    }
}

#[tokio::test]
async fn conversations_are_deleted_only_after_a_clear_yes() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel();
    app.ui_tx = Some(ui_tx);
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    let count = |app: &AppState| app.filtered_sessions().len();

    command(&mut app, &backend, "/resume").await;
    press(&mut app, &backend, KeyCode::Down).await;
    handle_key_event(&mut app, &backend, key('d')).await;
    assert_eq!(app.modal, ActiveModal::DeleteSessions);
    app.handle_ui_async_event(ui_rx.recv().await.unwrap());
    let screen = draw(&mut app);
    assert!(screen.contains("Delete this conversation?"));
    assert!(screen.contains("Refactor Theme Contrast Clamping"));
    assert!(screen.contains("This cannot be undone. Frees 1.1 MB."));
    assert!(!screen.contains("open conversation"));

    // Enter alone, Esc and other keys do not delete
    for code in [KeyCode::Enter, KeyCode::Esc, KeyCode::Char('n')] {
        press(&mut app, &backend, code).await;
        assert_eq!(app.modal, ActiveModal::SessionSwitcher);
        assert_eq!(count(&app), 2);
        handle_key_event(&mut app, &backend, key('d')).await;
    }
    press(&mut app, &backend, KeyCode::Char('y')).await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    assert_eq!(count(&app), 1);
    while !app
        .toast
        .as_ref()
        .is_some_and(|t| format!("{t:?}").contains("Deleted 1"))
    {
        app.handle_ui_async_event(ui_rx.recv().await.unwrap());
    }
    // agy may go on listing it
    command(&mut app, &backend, "/resume").await;
    assert_eq!(count(&app), 1);

    // If agy refuses, it is back
    app.sessions_deleted(&["demo-session-002".into()], Err("busy".into()));
    assert_eq!(count(&app), 2);
}

#[tokio::test]
async fn several_conversations_are_selected_with_keys_or_the_mouse() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let (ui_tx, _ui_rx) = mpsc::unbounded_channel();
    app.ui_tx = Some(ui_tx);
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);

    command(&mut app, &backend, "/resume").await;
    press(&mut app, &backend, KeyCode::Tab).await;
    press(&mut app, &backend, KeyCode::Tab).await;
    assert!(draw(&mut app).contains("2 selected"));
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.session_marks.is_empty());
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);

    // Favorites are protected, alone and with "all"
    app.session_selected = 0;
    handle_key_event(&mut app, &backend, key(' ')).await;
    press(&mut app, &backend, KeyCode::Delete).await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    handle_key_event(&mut app, &backend, key('a')).await;
    assert_eq!(app.session_marks, ["demo-session-002"]);
    handle_key_event(&mut app, &backend, key(' ')).await;
    handle_key_event(&mut app, &backend, key('a')).await;
    assert_eq!(app.session_marks.len(), 2);

    // The hint row and the dialog can be clicked
    let find = |app: &mut AppState, text: &str| {
        let screen = draw(app);
        let (y, line) = screen
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains(text))
            .unwrap_or_else(|| panic!("no {text} in {screen}"));
        let x = line[..line.find(text).unwrap()].chars().count();
        (x as u16 + 1, y as u16)
    };
    let (x, y) = find(&mut app, "Ctrl+D delete 2");
    click(&mut app, &backend, x, y).await;
    let screen = draw(&mut app);
    assert!(screen.contains("Delete 2 conversations?"));
    assert!(screen.contains("A new one starts."));
    let (x, y) = find(&mut app, "Cancel (Esc)");
    click(&mut app, &backend, x, y).await;
    assert_eq!(app.filtered_sessions().len(), 2);

    // Vim: d in the list, while Ctrl+D scrolls
    app.session_marks.clear();
    app.config.ui.vim_mode = true;
    press(&mut app, &backend, KeyCode::Esc).await;
    handle_key_event(&mut app, &backend, key('d')).await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    press(&mut app, &backend, KeyCode::Char('d')).await;
    assert_eq!(app.modal, ActiveModal::DeleteSessions);
    press(&mut app, &backend, KeyCode::Esc).await;

    // Not while agy works in it
    app.session_selected = 0;
    app.begin_prompt();
    press(&mut app, &backend, KeyCode::Char('d')).await;
    assert_eq!(app.modal, ActiveModal::SessionSwitcher);
    app.end_prompt();

    press(&mut app, &backend, KeyCode::Tab).await;
    press(&mut app, &backend, KeyCode::Tab).await;
    press(&mut app, &backend, KeyCode::Char('d')).await;
    let (x, y) = find(&mut app, "Delete (y)");
    click(&mut app, &backend, x, y).await;
    assert!(app.filtered_sessions().is_empty() && app.session_marks.is_empty());
    for (w, h) in [(80, 24), (40, 12)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
    }
}

#[tokio::test]
async fn shortcuts_can_be_changed_and_reset() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let alt = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
    command(&mut app, &backend, "/keybindings").await;
    assert!(draw(&mut app).contains("Choose the model"));
    press(&mut app, &backend, KeyCode::Down).await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(draw(&mut app).contains("press the new key now"));
    // A key that is needed for typing is refused
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL),
    )
    .await;
    assert!(app.config.keys.is_empty());
    press(&mut app, &backend, KeyCode::Enter).await;
    press(&mut app, &backend, KeyCode::F(3)).await;
    assert!(draw(&mut app).contains("F3"));
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);

    handle_key_event(&mut app, &backend, alt('m')).await;
    assert_eq!(app.modal, ActiveModal::None);
    press(&mut app, &backend, KeyCode::F(3)).await;
    assert_eq!(app.modal, ActiveModal::ModelPicker);
    press(&mut app, &backend, KeyCode::Esc).await;

    command(&mut app, &backend, "/keybindings").await;
    press(&mut app, &backend, KeyCode::Down).await;
    press(&mut app, &backend, KeyCode::Char('r')).await;
    assert!(app.config.keys.is_empty());
}

#[tokio::test]
async fn the_top_line_and_title_show_what_the_user_chose() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.session_title = "Fix\u{7} the parser".to_string();
    assert_eq!(
        xagy::app::status::window_title(&app),
        "Fix the parser · xagy"
    );
    command(&mut app, &backend, "/title").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(xagy::app::status::window_title(&app), "xagy");

    command(&mut app, &backend, "/statusline").await;
    press(&mut app, &backend, KeyCode::Char('J')).await;
    assert_eq!(app.config.ui.status_line[..2], ["mode", "model"]);
    for _ in 0..4 {
        press(&mut app, &backend, KeyCode::Home).await;
        press(&mut app, &backend, KeyCode::Enter).await;
    }
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.config.ui.status_line.is_empty());
    for (w, h) in [(80, 24), (30, 8), (200, 60)] {
        command(&mut app, &backend, "/statusline").await;
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
        press(&mut app, &backend, KeyCode::Esc).await;
    }
}

fn run_request(command: &str) -> BackendEvent {
    let option = |id: &str, kind: &str| xagy::acp::protocol::PermissionOption {
        option_id: id.into(),
        name: id.into(),
        kind: kind.into(),
    };
    let call = serde_json::json!({ "toolCallId": "t", "name": "run_command", "kind": "execute",
        "title": command, "rawInput": { "CommandLine": command } });
    BackendEvent::PermissionRequested(xagy::acp::protocol::PermissionRequest {
        rpc_id: serde_json::json!("9"),
        session_id: "demo-session-001".into(),
        tool_call: serde_json::from_value(call).ok(),
        options: vec![option("Allow", "allow_once"), option("Deny", "reject_once")],
        meta: None,
    })
}

#[tokio::test]
async fn typing_never_answers_a_request() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    type_keys(&mut app, &backend, "why not tr").await;
    app.handle_backend_event(run_request("rm -rf build"));
    // Still typing when the dialog opens
    type_keys(&mut app, &backend, "y it 1").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.modal, ActiveModal::PermissionPrompt);
    assert_eq!(app.composer.text(), "why not try it 1");
    // Other shortcuts are no answer either
    app.request_guard.clear();
    for key in [
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
    ] {
        handle_key_event(&mut app, &backend, key).await;
        assert_eq!(app.modal, ActiveModal::PermissionPrompt);
    }
    press(&mut app, &backend, KeyCode::Char('y')).await;
    assert_eq!(app.modal, ActiveModal::None);
}

#[tokio::test]
async fn a_request_shows_everything_and_survives_other_dialogs() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    command(&mut app, &backend, "/keybindings").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    let long = format!(
        "cargo test {}\nrm -rf ~/important",
        "--feature x ".repeat(20)
    );
    app.handle_backend_event(run_request(&long));
    let screen = draw(&mut app);
    assert!(screen.contains("rm -rf ~/important"), "{screen}");
    // Something that loads in the background must not hide it
    app.open_info("Late", vec!["text".into()]);
    assert_eq!(app.modal, ActiveModal::PermissionPrompt);
    app.request_guard.clear();
    press(&mut app, &backend, KeyCode::Char('n')).await;
    assert_eq!(app.modal, ActiveModal::InfoModal);
}

#[tokio::test]
async fn held_messages_stay_in_their_conversation() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.begin_prompt();
    command(&mut app, &backend, "yes, delete the old files").await;
    command(&mut app, &backend, "/new").await;
    assert_eq!(app.modal, ActiveModal::Confirm);
    assert!(draw(&mut app).contains("agy is still working"));
    press(&mut app, &backend, KeyCode::Enter).await;
    let Some(Job::Open(open)) = app.job.take() else {
        panic!("no job");
    };
    xagy::app::send::open_now(&mut app, &backend, open).await;
    xagy::app::send::send_queued(&mut app, &backend).await;
    assert!(app.queued.is_empty() && !app.streaming && app.turns.is_empty());
    assert_eq!(app.composer.text(), "yes, delete the old files");
}

#[tokio::test]
async fn one_message_can_use_another_model() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let before = app.current_model_id.clone();
    let other = app
        .models
        .iter()
        .find(|m| Some(&m.model_id) != before.as_ref())
        .unwrap()
        .clone();
    command(&mut app, &backend, &format!("/model {} hello", other.name)).await;
    assert_eq!(app.current_model_id.as_ref(), Some(&other.model_id));
    assert!(matches!(app.turns.last(), Some(Turn::User { text, .. }) if text == "hello"));
    app.stop_working();
    xagy::app::send::send_queued(&mut app, &backend).await;
    assert_eq!(app.current_model_id, before);
}

#[tokio::test]
async fn ctrl_c_quits_only_the_second_time() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let stop = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    type_keys(&mut app, &backend, "a long draft").await;
    handle_key_event(&mut app, &backend, stop).await;
    assert!(!app.should_quit && !app.composer.has_text());
    let undo = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);
    handle_key_event(&mut app, &backend, undo).await;
    assert_eq!(app.composer.text(), "a long draft");
    app.composer.clear();
    app.quit_armed_at = None;
    handle_key_event(&mut app, &backend, stop).await;
    assert!(!app.should_quit);
    handle_key_event(&mut app, &backend, stop).await;
    assert!(app.should_quit);
}

#[tokio::test]
async fn menus_do_what_was_typed() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    for (typed, title) in [("/ps", "Tasks"), ("/cs", "Search code")] {
        type_keys(&mut app, &backend, typed).await;
        press(&mut app, &backend, KeyCode::Enter).await;
        let panel = app.panel.as_ref().expect(typed);
        assert_eq!(panel.title, title);
        app.close_panel();
        app.composer.clear();
    }
    // A draft stays when a command is put before it
    type_keys(&mut app, &backend, "my draft").await;
    press(&mut app, &backend, KeyCode::Home).await;
    type_keys(&mut app, &backend, "/settings").await;
    press(&mut app, &backend, KeyCode::Esc).await;
    app.composer.clear();
    type_keys(&mut app, &backend, "mail bob@stdio").await;
    assert!(!app.composer.file_popup.active);
}

fn draw_small_sizes(app: &mut AppState, what: &str) {
    let mut bad = Vec::new();
    let mut sizes = vec![(1, 1), (200, 1), (1, 60), (23, 8), (24, 7)];
    for w in [24, 25, 30, 47, 60, 96, 140] {
        sizes.extend((8..=20).map(|h| (w, h)));
    }
    for (w, h) in sizes {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        let draw = std::panic::AssertUnwindSafe(|| {
            term.draw(|f| ui::draw(f, app)).map(|_| ()).unwrap();
        });
        if std::panic::catch_unwind(draw).is_err() {
            bad.push((w, h));
        }
    }
    assert!(bad.is_empty(), "{what} crashed at {bad:?}");
}

#[tokio::test]
async fn no_window_size_crashes() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    draw_small_sizes(&mut app, "chat");
    // Only commands that stay inside xagy
    let commands = [
        "/help",
        "/model",
        "/mode",
        "/theme",
        "/usage",
        "/settings",
        "/resume",
        "/context",
        "/keybindings",
        "/statusline",
        "/diff",
    ];
    for command in commands {
        type_keys(&mut app, &backend, command).await;
        press(&mut app, &backend, KeyCode::Enter).await;
        draw_small_sizes(&mut app, command);
        press(&mut app, &backend, KeyCode::Esc).await;
        press(&mut app, &backend, KeyCode::Esc).await;
        app.modal = ActiveModal::None;
        app.diff_inspector_open = false;
        app.focus = Focus::Composer;
        app.composer.clear();
    }
    type_keys(&mut app, &backend, "/").await;
    draw_small_sizes(&mut app, "command menu");
    app.composer.clear();
    type_keys(&mut app, &backend, "@").await;
    draw_small_sizes(&mut app, "file menu");
    app.composer.clear();
    type_keys(&mut app, &backend, "!ls").await;
    let image = decode_image_attachment(1, sample_png_bytes(), None).unwrap();
    app.composer.images.push(image);
    draw_small_sizes(&mut app, "command and image");
    app.modal = ActiveModal::ImagePreview;
    draw_small_sizes(&mut app, "image");
    app.modal = ActiveModal::None;
    app.composer.clear();
    app.handle_backend_event(run_request("rm -rf build"));
    draw_small_sizes(&mut app, "permission");
    app.modal = ActiveModal::None;
    app.turns.clear();
    draw_small_sizes(&mut app, "empty chat");
}

/// The demo, with answers from agy's local server.
async fn with_server(answers: &[(&str, Value)]) -> (AppState, Arc<MockAcpBackend>) {
    let (app, _, _rx) = setup_demo_app().await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    for (method, answer) in answers {
        let mut known = mock.api_answers.lock().await;
        known.insert((*method).to_string(), answer.clone());
    }
    (app, mock)
}

async fn calls(mock: &MockAcpBackend, method: &str) -> Vec<Value> {
    let all = mock.api_calls.lock().await;
    let found = all.iter().filter(|(m, _)| m == method);
    found.map(|(_, request)| request.clone()).collect()
}

#[tokio::test]
async fn a_conversation_is_renamed_in_xagy() {
    const METHOD: &str = "UpdateConversationAnnotations";
    let (mut app, mock) = with_server(&[(METHOD, json!({}))]).await;
    let backend: Arc<dyn AcpBackend> = mock.clone();
    command(&mut app, &backend, "/rename Parser work").await;
    assert_eq!(app.session_title, "Parser work");
    assert_eq!(app.modal, ActiveModal::None);

    // Typed in the dialog, where Esc changes nothing
    command(&mut app, &backend, "/rename").await;
    type_keys(&mut app, &backend, " 2").await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.session_title, "Parser work");
    command(&mut app, &backend, "/rename").await;
    type_keys(&mut app, &backend, " 2").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.session_title, "Parser work 2");
    let sent = calls(&mock, METHOD).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["annotations"]["title"], "Parser work 2");

    // agy refuses: the old name stays
    mock.api_answers.lock().await.clear();
    command(&mut app, &backend, "/rename Other").await;
    assert_eq!(app.session_title, "Parser work 2");
}

#[tokio::test]
async fn projects_are_archived_and_deleted_only_after_a_yes() {
    let project = json!({ "id": "p1", "name": "Website" });
    let (mut app, mock) = with_server(&[
        ("ListProjects", json!({ "projectIds": ["p1"] })),
        ("ReadProjects", json!({ "projects": [project] })),
        ("UpdateProject", json!({})),
        ("DeleteProject", json!({})),
    ])
    .await;
    let backend: Arc<dyn AcpBackend> = mock.clone();
    command(&mut app, &backend, "/projects").await;
    assert!(draw(&mut app).contains("Website"));
    press(&mut app, &backend, KeyCode::Char('z')).await;
    let saved = calls(&mock, "UpdateProject").await;
    assert_eq!(saved[0]["project"]["archived"], true);
    assert_eq!(saved[0]["project"]["name"], "Website");

    // Cancel is selected
    press(&mut app, &backend, KeyCode::Char('x')).await;
    assert!(draw(&mut app).contains("Delete the project Website?"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(calls(&mock, "DeleteProject").await.is_empty());
    press(&mut app, &backend, KeyCode::Char('x')).await;
    press(&mut app, &backend, KeyCode::Down).await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(calls(&mock, "DeleteProject").await, [json!({ "id": "p1" })]);
}

#[tokio::test]
async fn an_own_command_is_set_and_removed_in_the_status_line() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    command(&mut app, &backend, "/statusline").await;
    press(&mut app, &backend, KeyCode::Char('c')).await;
    type_keys(&mut app, &backend, "date").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.config.ui.status_command, "date");
    assert!(app.config.ui.status_line.contains(&"script".to_string()));
    app.status_script.text = "half past nine".to_string();
    assert!(draw(&mut app).contains("half past nine"));

    press(&mut app, &backend, KeyCode::Char('c')).await;
    for _ in 0..4 {
        press(&mut app, &backend, KeyCode::Backspace).await;
    }
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.config.ui.status_command.is_empty());
    assert!(!app.config.ui.status_line.contains(&"script".to_string()));
}

#[tokio::test]
async fn the_start_screen_has_a_tab_chip_and_the_activity_graph() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.turns.clear();
    app.sidebar_open = false;
    assert!(!draw(&mut app).contains("active day"));
    let today = chrono::Local::now().date_naive();
    app.activity.days = [(today, 3), (today - chrono::Days::new(2), 1200)].into();
    let screen = draw(&mut app);
    assert!(screen.contains("2 active days · 1,203 messages in the last year"));
    assert!(
        screen.contains("■") && screen.contains("Mon") && screen.contains("past conversations")
    );

    // The chip opens the panels with a click, and Tab closes and opens them
    let chip = app.tab_chip_rect.unwrap();
    assert_eq!(chip.right(), 130);
    click(&mut app, &backend, chip.x, chip.y + 1).await;
    draw(&mut app);
    assert!(app.sidebar_open && app.tab_chip_rect.is_none());
    press(&mut app, &backend, KeyCode::Tab).await;
    draw(&mut app);
    assert!(!app.sidebar_open && app.tab_chip_rect.is_some());

    // Stays visible during active chat (including scrolled), opens/closes sidebar on click & Tab, and survives /new
    app.push_user_turn("hi".into());
    let screen = draw(&mut app);
    assert!(app.tab_chip_rect.is_some() && !screen.contains("active day"));
    let chip = app.tab_chip_rect.unwrap();
    click(&mut app, &backend, chip.x, chip.y + 1).await;
    draw(&mut app);
    assert!(app.sidebar_open && app.tab_chip_rect.is_none());
    press(&mut app, &backend, KeyCode::Tab).await;
    draw(&mut app);
    assert!(!app.sidebar_open && app.tab_chip_rect.is_some());
    for i in 0..40 {
        app.push_user_turn(format!("turn {i}"));
    }
    let scrolled = draw(&mut app);
    assert!(
        app.conv_max_scroll > 0
            && app.tab_chip_rect.is_some()
            && scrolled.contains("│T")
            && scrolled.contains("│a")
            && scrolled.contains("│b")
    );
    command(&mut app, &backend, "/new").await;
    draw(&mut app);
    assert!(!app.sidebar_open && app.tab_chip_rect.is_some());

    // Every size, with a graph, one line, or neither
    app.turns.clear();
    for (w, h) in [(24, 8), (60, 24), (80, 24), (80, 40), (100, 30), (250, 70)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
    }
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(app.tab_chip_rect.is_none());
    press(&mut app, &backend, KeyCode::Tab).await;
    assert!(!app.sidebar_open && app.toast.is_some());
}

#[tokio::test]
async fn connecting_startup_renders_immediately_and_blocks_typing_until_ready() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.session_id = None;
    app.sidebar_open = true;
    app.connecting = true;
    app.is_demo = false;
    assert!(app.is_animating());

    let screen = draw(&mut app);
    assert!(screen.contains("Loading agy…"));
    assert!(screen.contains("Ctrl+C to quit"));
    assert_eq!(app.composer_rect, ratatui::layout::Rect::default());
    assert!(app.sidebar_rect.is_none());
    assert!(app.sidebar_open);

    // Usage refresh while connecting records loading state without spawning fallback
    app.refresh_usage(0);
    assert!(app.usage_loading);

    // Typing, pasting, and Enter while connecting are blocked with loading feedback
    type_keys(&mut app, &backend, "hello while starting").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    handle_paste_event(&mut app, "pasted while starting");
    assert!(!app.composer.has_text());
    assert!(app.job.is_none());
    assert!(app.queued.is_empty());
    assert_eq!(
        app.toast.as_ref().map(|t| t.message.as_str()),
        Some("Loading agy… please wait")
    );

    // Once connected, sidebar/composer restore automatically and typing works again
    app.connecting = false;
    let _ = draw(&mut app);
    assert!(app.composer_rect.height > 0);
    assert!(app.sidebar_rect.is_some());
    type_keys(&mut app, &backend, "ready now").await;
    assert_eq!(app.composer.text(), "ready now");
}

#[tokio::test]
async fn usage_shows_decimal_percentages_reversed_bars_and_refreshes_immediately() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.context_used = 500;
    app.context_size = 1000;
    app.usage_data = Some(xagy::app::agy_data::UsageData {
        description: "Quota".to_string(),
        groups: vec![xagy::app::agy_data::QuotaGroup {
            name: "Gemini Models".to_string(),
            description: String::new(),
            buckets: vec![
                xagy::app::agy_data::QuotaBucket {
                    id: "gemini-weekly".to_string(),
                    name: "Weekly Limit Remaining".to_string(),
                    description: String::new(),
                    window: "weekly".to_string(),
                    remaining_fraction: Some(0.9964),
                    remaining_amount: None,
                    reset_time: String::new(),
                    disabled: false,
                },
                xagy::app::agy_data::QuotaBucket {
                    id: "gemini-5h".to_string(),
                    name: "Five Hour Limit Remaining".to_string(),
                    description: String::new(),
                    window: "5h".to_string(),
                    remaining_fraction: Some(0.25),
                    remaining_amount: None,
                    reset_time: String::new(),
                    disabled: false,
                },
            ],
        }],
    });
    app.usage_fetched_at = Some(std::time::Instant::now());

    // Status line quota shows 2 decimals, never rounding 99.64% to 100%
    assert_eq!(xagy::app::status::item(&app, "quota"), "25.00% quota");
    app.usage_data.as_mut().unwrap().groups[0].buckets[1].remaining_fraction = Some(0.9964);
    assert_eq!(xagy::app::status::item(&app, "quota"), "99.64% quota");

    // Opening /usage updates even if data was fetched 1s ago (demo updates to mock immediately)
    app.usage_fetched_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    app.modal = ActiveModal::UsageModal;
    let mut term = Terminal::new(TestBackend::new(130, 38)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let txt = buffer_to_string(&term);
    assert!(txt.contains("99.64%"));
    assert!(!txt.contains("100%"));
    // Full-width detailed █/░ bars filling up to the right inner edge (bar_w = 80 - 12 = 68)
    assert!(txt.contains("Context Window  [██████████░░░░░░░░░░]  50%"));
    assert!(txt.contains(&format!("[{}] 99.64%", "█".repeat(68))));
    // Tightly fitted modal height: no extra blank rows above bottom border
    let lines: Vec<&str> = txt.lines().collect();
    let bot_border_y = lines
        .iter()
        .rposition(|l| l.contains("╰───") && l.contains("───╯"))
        .expect("usage modal bottom border");
    assert!(
        lines[bot_border_y - 2].contains("Full quota available")
            || lines[bot_border_y - 2].contains("Active rolling window")
            || lines[bot_border_y - 2].contains("Refreshes in"),
        "expected tight 1-row bottom padding above bottom border, got rows: {:?} / {:?}",
        lines[bot_border_y - 2],
        lines[bot_border_y - 1]
    );

    app.usage_data.as_mut().unwrap().groups[0].buckets[1].remaining_fraction = Some(0.25);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let txt = buffer_to_string(&term);
    assert!(txt.contains("25.00%"));
    assert!(txt.contains(&format!("[{}{}] 25.00%", "█".repeat(17), "░".repeat(51))));

    // Filled bar uses bright theme-derived color (99.64% -> bright_accent, 25.00% -> bright_warning)
    // and tracks theme switches
    let buf = term.backend().buffer();
    let mut found_accent_block = None;
    let mut found_warn_block = None;
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            if buf[(x, y)].symbol() == "█" {
                let row_str: String = (0..buf.area.width)
                    .map(|cx| buf[(cx, y)].symbol())
                    .collect();
                if row_str.contains("99.64%") && found_accent_block.is_none() {
                    found_accent_block = Some((x, y, buf[(x, y)].fg));
                } else if row_str.contains("25.00%") && found_warn_block.is_none() {
                    found_warn_block = Some(buf[(x, y)].fg);
                }
            }
        }
    }
    let (bx, by, ocean_fg) = found_accent_block.expect("expected 99.64% quota bar block cell");
    assert_eq!(ocean_fg, app.palette.bright_accent());
    assert_eq!(found_warn_block, Some(app.palette.bright_warning()));

    // Switch to Gruvbox preset -> bar bright color follows theme
    app.config.theme.preset = ThemePreset::Gruvbox;
    app.reload_theme();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let gruv_fg = term.backend().buffer()[(bx, by)].fg;
    assert_eq!(gruv_fg, app.palette.bright_accent());
    assert_ne!(gruv_fg, ocean_fg);

    // Switch to ANSI mode -> LightCyan and reset back
    app.config.theme.mode = ThemeMode::Ansi;
    app.reload_theme();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(
        term.backend().buffer()[(bx, by)].fg,
        ratatui::style::Color::LightCyan
    );
    app.config.theme.mode = ThemeMode::Dark;
    app.config.theme.preset = ThemePreset::OceanBlue;
    app.reload_theme();

    // Small terminal scrolls cleanly inside /usage modal via keys and mouse wheel
    let mut small_term = Terminal::new(TestBackend::new(80, 14)).unwrap();
    small_term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(app.usage_max_scroll > 0);
    press(&mut app, &backend, KeyCode::Down).await;
    assert_eq!(app.usage_scroll, 1);
    handle_mouse_input(
        &mut app,
        &backend,
        mouse(MouseEventKind::ScrollDown, 40, 10),
    )
    .await;
    assert_eq!(app.usage_scroll, 4.min(app.usage_max_scroll));
    handle_mouse_input(&mut app, &backend, mouse(MouseEventKind::ScrollUp, 40, 10)).await;
    assert_eq!(app.usage_scroll, 1);
    press(&mut app, &backend, KeyCode::Home).await;
    assert_eq!(app.usage_scroll, 0);

    // Queued forced refresh triggers again once the in-flight refresh completes
    let (ui_tx, _ui_rx) = mpsc::unbounded_channel();
    app.ui_tx = Some(ui_tx);
    app.is_demo = false;
    app.usage_loading = true;
    app.refresh_usage(0);
    assert!(app.usage_refresh_queued);
    app.connecting = true;
    app.handle_ui_async_event(xagy::app::state::UiAsyncEvent::UsageLoaded(Ok(
        xagy::app::agy_data::mock_usage_data(),
    )));
    assert!(!app.usage_refresh_queued);
    assert!(app.usage_loading);
    app.connecting = false;

    // Opening /usage via Alt+U always starts a fresh fetch in demo mode
    app.is_demo = true;
    app.usage_loading = false;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::ALT),
    )
    .await;
    assert!(draw(&mut app).contains("72.00%"));
}

#[tokio::test]
async fn question_modal_supports_numbered_other_clicks_multiselect_and_back() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    let backend: Arc<dyn AcpBackend> = mock.clone();
    let (mut app, _, _rx2) = setup_demo_app().await;

    // Empty session_id question must not be dropped as stale
    let q = xagy::acp::protocol::QuestionRequest::parse(
        serde_json::json!("9"),
        &serde_json::json!({
            "mode": "form",
            "message": "The agent has 2 questions.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q1": {
                        "type": "string",
                        "title": "Pick framework",
                        "description": "Used for the scaffold",
                        "oneOf": [
                            { "const": "1", "title": "Axum" },
                            { "const": "2", "title": "Actix" }
                        ]
                    },
                    "q1_other": { "type": "string", "title": "Other" },
                    "q2": {
                        "type": "array",
                        "title": "Enable features",
                        "items": {
                            "oneOf": [
                                { "const": "tls", "title": "TLS" },
                                { "const": "log", "title": "Logging" }
                            ]
                        }
                    },
                    "q2_other": { "type": "string", "title": "Other" }
                }
            }
        }),
    )
    .unwrap();
    app.handle_backend_event(BackendEvent::QuestionAsked(q));
    app.request_guard.clear();

    let screen = draw(&mut app);
    assert!(!screen.contains("The agent has 2 questions."));
    assert!(screen.contains("Pick framework"));
    assert!(screen.contains("Used for the scaffold"));
    assert!(screen.contains("3. Other: type your own answer"));

    // Click option 2 ("Actix") -> immediately confirms Q1 and advances to Q2
    let opt2 = app
        .question_row_rects
        .iter()
        .find(|(r, _)| *r == 1)
        .unwrap()
        .1;
    click(&mut app, &backend, opt2.x + 2, opt2.y).await;
    assert_eq!(app.question.as_ref().unwrap().step, 1);

    let screen2 = draw(&mut app);
    assert!(screen2.contains("Enable features"));
    assert!(screen2.contains("Shift+Tab back"));

    // Click option 1 ("TLS") to check it, then click Other row and type custom feature, then submit
    let m_opt1 = app
        .question_row_rects
        .iter()
        .find(|(r, _)| *r == 0)
        .unwrap()
        .1;
    click(&mut app, &backend, m_opt1.x + 2, m_opt1.y).await;
    let m_other = app
        .question_row_rects
        .iter()
        .find(|(r, _)| *r == 2)
        .unwrap()
        .1;
    click(&mut app, &backend, m_other.x + 2, m_other.y).await;
    type_keys(&mut app, &backend, "metrics").await;

    // Step back to Q1 and verify choice 2 is remembered, then return and submit
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
    )
    .await;
    assert_eq!(app.question.as_ref().unwrap().step, 0);
    assert_eq!(app.question.as_ref().unwrap().selected, 1);
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.question.as_ref().unwrap().step, 1);
    assert_eq!(app.question.as_ref().unwrap().checked, vec![true, false]);
    assert_eq!(app.question.as_ref().unwrap().text, "metrics");

    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.modal, ActiveModal::None);
    let answers = mock.answers.lock().await;
    let want = serde_json::json!({
        "q1": "2",
        "q2": ["tls"],
        "q2_other": "metrics"
    })
    .as_object()
    .unwrap()
    .clone();
    assert_eq!(
        *answers,
        [xagy::acp::protocol::QuestionAnswer::Accept(want)]
    );
}

#[tokio::test]
async fn remembers_recent_model_across_resume_effort_and_config_update() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy_model_persist_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let lm_path = dir.join("last_model.json");
    let set_path = dir.join("settings.json");
    app.last_model_path = Some(lm_path.clone());
    app.orch_settings_path = Some(set_path.clone());

    // Simulate /effort changing thought_level -> updates & persists current_model_id
    command(&mut app, &backend, "/effort low").await;
    assert_eq!(app.current_model_id.as_deref(), Some("gemini-4-neon-low"));
    assert_eq!(
        xagy::app::models::load_last_model_from(Some(&lm_path), Some(&set_path), &app.models)
            .as_deref(),
        Some("gemini-4-neon-low")
    );

    // Simulate ConfigOptionUpdate switching to another model -> saved to disk
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: app.session_id.clone().unwrap(),
        update: SessionUpdate::ConfigOptionUpdate {
            config_options: vec![xagy::acp::protocol::ConfigOption {
                id: "model".to_string(),
                category: Some("model".to_string()),
                name: "Model".to_string(),
                current_value: Some("claude-opus-5-5-medium".to_string()),
                options: Vec::new(),
            }],
        },
    });
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("claude-opus-5-5-medium")
    );
    assert_eq!(
        xagy::app::models::load_last_model_from(Some(&lm_path), Some(&set_path), &app.models)
            .as_deref(),
        Some("claude-opus-5-5-medium")
    );

    // Resuming an existing session (where agy load_session resets to gemini-4-neon-high)
    // must restore the saved recent model instead of staying on agy's default.
    xagy::app::send::open_now(
        &mut app,
        &backend,
        xagy::app::send::Open::Session {
            id: "demo-session-001".to_string(),
            cwd: "/tmp".to_string(),
            title: "Demo".to_string(),
        },
    )
    .await;
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("claude-opus-5-5-medium")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn clicking_files_tab_or_file_row_focuses_and_opens_diff_inspector() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: app.session_id.clone().unwrap(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "diff-tc-1".to_string(),
            name: Some("edit_file".to_string()),
            title: Some("Update src/main.rs".to_string()),
            kind: Some("edit".to_string()),
            status: Some("completed".to_string()),
            args: None,
            locations: Vec::new(),
            raw_input: None,
            raw_output: None,
            meta: None,
            content: vec![ToolContentBlock::Diff {
                path: "src/main.rs".to_string(),
                old_text: Some("fn main() {}\n".to_string()),
                new_text: "fn main() { println!(\"hi\"); }\n".to_string(),
            }],
        }),
    });

    let mut term = Terminal::new(TestBackend::new(140, 42)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.focus, Focus::Composer);

    // 1. Click Files(2) tab -> focuses sidebar so Enter / d works immediately!
    let files_tab_rect = app
        .sidebar_tab_rects
        .iter()
        .find(|(t, _)| *t == SidebarTab::Files)
        .unwrap()
        .1;
    click(&mut app, &backend, files_tab_rect.x + 1, files_tab_rect.y).await;
    assert_eq!(app.sidebar_tab, SidebarTab::Files);
    assert_eq!(app.focus, Focus::Sidebar);

    // Re-render Files tab to get file row rects and test Enter opens diff & d closes it
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let files_screen = buffer_to_string(&term);
    assert!(files_screen.contains("inspect diff"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.diff_inspector_open);
    assert_eq!(app.diff_selected_file, 0);

    // Pressing `d` closes the open diff inspector back to Sidebar
    press(&mut app, &backend, KeyCode::Char('d')).await;
    assert!(!app.diff_inspector_open);
    assert_eq!(app.focus, Focus::Sidebar);

    // Clicking the second file row opens its diff directly
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let second_file_rect = app.sidebar_file_rects[1].1;
    click(
        &mut app,
        &backend,
        second_file_rect.x + 2,
        second_file_rect.y,
    )
    .await;
    assert!(app.diff_inspector_open);
    assert_eq!(app.diff_selected_file, 1);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("DIFF // src/main.rs"));

    // Clicking the composer (Down + Up without drag) returns focus to Focus::Composer
    let comp_rect = app.composer_rect;
    click(&mut app, &backend, comp_rect.x + 2, comp_rect.y + 1).await;
    handle_mouse_input(
        &mut app,
        &backend,
        mouse(
            MouseEventKind::Up(MouseButton::Left),
            comp_rect.x + 2,
            comp_rect.y + 1,
        ),
    )
    .await;
    assert_eq!(app.focus, Focus::Composer);
}

#[tokio::test]
async fn persists_composer_draft_images_and_session_chat_images() {
    let dir = std::env::temp_dir().join(format!(
        "xagy_img_persist_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let draft_root = dir.join("drafts");
    let sess_root = dir.join("sessions");

    let (mut app, backend, _rx) = setup_demo_app().await;
    app.draft_images_dir = Some(draft_root.clone());
    app.session_images_dir = Some(sess_root.clone());

    let img = decode_image_attachment(1, sample_png_bytes(), None).unwrap();
    app.composer.images.push(img);
    app.composer.next_image_id = 2;
    app.sync_draft_images();

    // Fresh instance in the same workspace restores unsent composer image thumbnails
    let mut restored = AppState::new(Config::default(), "/tmp".to_string());
    restored.draft_images_dir = Some(draft_root.clone());
    restored.load_draft_images();
    assert_eq!(restored.composer.images.len(), 1);
    assert_eq!(restored.composer.next_image_id, 2);

    // Explicit removal (Alt+X) removes from composer and disk
    handle_key_event(
        &mut restored,
        &backend,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
    )
    .await;
    assert!(restored.composer.images.is_empty());
    assert!(xagy::app::image_store::load_draft_images(Some(&draft_root), "/tmp").is_empty());

    // Sending an image saves it for the session and restores it on /resume even if ACP
    // replays only text history without image attachments.
    app.turns.clear();
    app.prompt_count = 0;
    app.composer.insert_str("inspect screenshot");
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.composer.images.is_empty());
    assert!(
        !xagy::app::image_store::load_session_images(Some(&sess_root), "demo-session-001")
            .is_empty()
    );

    // Finish active streaming turn before simulating session reload/resume
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: "demo-session-001".to_string(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: None,
            meta: None,
        }),
    });

    // Reload clean session state (simulates restart / /resume) and replay text chunk
    let fresh_init = backend
        .new_session("/tmp")
        .await
        .map(|mut s| {
            s.session_id = "demo-session-001".to_string();
            s
        })
        .unwrap();
    app.apply_session_init(fresh_init, true);
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: "demo-session-001".to_string(),
        update: SessionUpdate::UserMessageChunk {
            content: xagy::acp::protocol::TextChunk {
                text: "inspect screenshot".to_string(),
                ..Default::default()
            },
        },
    });
    match app.turns.last() {
        Some(Turn::User { images, .. }) => assert_eq!(images.len(), 1),
        other => panic!("expected User turn with restored image, got {other:?}"),
    }

    // Clicking the restored chat image opens read-only ImagePreview without [× Remove]
    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let (_, _, chat_img_rect) = app.chat_image_preview_rects[0];
    click(&mut app, &backend, chat_img_rect.x + 1, chat_img_rect.y + 1).await;
    assert_eq!(app.modal, ActiveModal::ImagePreview);
    assert!(app.preview_chat_image.is_some());
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let preview_txt = buffer_to_string(&term);
    assert!(preview_txt.contains("sent in chat"));
    assert!(app.preview_remove_rect.is_none());
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);
    assert!(app.preview_chat_image.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn notifications_distinguish_done_reply_question_permission_and_error() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let sid = app.session_id.clone().unwrap();

    // Unfocused mode skips when terminal has focus and notifies when unfocused
    app.focused = Some(true);
    app.push_user_turn("p1".to_string());
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::AgentMessageChunk {
            content: xagy::acp::protocol::TextChunk {
                text: "Finished indexing files.".to_string(),
                ..Default::default()
            },
            message_id: None,
        },
    });
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid.clone(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: None,
            meta: None,
        }),
    });
    assert!(app.notify.is_none());

    app.focused = Some(false);
    app.push_user_turn("p2".to_string());
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::AgentMessageChunk {
            content: xagy::acp::protocol::TextChunk {
                text: "Updated config and tests pass.".to_string(),
                ..Default::default()
            },
            message_id: None,
        },
    });
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid.clone(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: None,
            meta: None,
        }),
    });
    let n_done = app.notify.take().unwrap();
    assert_eq!(n_done.kind, xagy::app::notify::NotificationKind::Done);
    assert_eq!(n_done.title, "xagy (tmp) — Done");
    assert!(!n_done.title.contains('·'));
    assert!(n_done.body.contains("Updated config"));

    // Always mode notifies even when focused; trailing question classifies as Reply
    app.focused = Some(true);
    app.config.notifications.when = xagy::config::NotificationWhen::Always;
    app.push_user_turn("p3".to_string());
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::AgentMessageChunk {
            content: xagy::acp::protocol::TextChunk {
                text: "Should I apply this migration now?".to_string(),
                ..Default::default()
            },
            message_id: None,
        },
    });
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid.clone(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: None,
            meta: None,
        }),
    });
    let n_reply = app.notify.take().unwrap();
    assert_eq!(n_reply.kind, xagy::app::notify::NotificationKind::Reply);
    assert!(n_reply.title.contains("Waiting for reply"));

    // QuestionAsked -> NotificationKind::Question
    let q = xagy::acp::protocol::QuestionRequest::parse(
        json!("q-notif"),
        &json!({
            "mode": "form",
            "message": "The agent has a question.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "title": "Select deployment environment",
                        "oneOf": [{ "const": "prod", "title": "Production" }]
                    }
                }
            }
        }),
    )
    .unwrap();
    app.handle_backend_event(BackendEvent::QuestionAsked(q));
    let n_q = app.notify.take().unwrap();
    assert_eq!(n_q.kind, xagy::app::notify::NotificationKind::Question);
    assert!(n_q.body.contains("Select deployment environment"));
    press(&mut app, &backend, KeyCode::Esc).await;

    // PermissionRequested -> NotificationKind::Permission
    app.handle_backend_event(BackendEvent::PermissionRequested(
        xagy::acp::protocol::PermissionRequest {
            rpc_id: json!("p-notif"),
            session_id: sid.clone(),
            tool_call: Some(ToolCallData {
                tool_call_id: "perm-1".to_string(),
                name: Some("run_shell".to_string()),
                title: Some("cargo test".to_string()),
                kind: Some("execute".to_string()),
                raw_input: Some(json!({ "command": "cargo test" })),
                ..Default::default()
            }),
            options: vec![xagy::acp::protocol::PermissionOption {
                option_id: "allow".to_string(),
                name: "Allow once".to_string(),
                kind: "allow_once".to_string(),
            }],
            meta: None,
        },
    ));
    let n_perm = app.notify.take().unwrap();
    assert_eq!(n_perm.kind, xagy::app::notify::NotificationKind::Permission);
    assert!(n_perm.body.contains("cargo test"));
    press(&mut app, &backend, KeyCode::Esc).await;

    // Prompt error -> NotificationKind::Error
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid,
        result: Err("backend timed out".to_string()),
    });
    let n_err = app.notify.take().unwrap();
    assert_eq!(n_err.kind, xagy::app::notify::NotificationKind::Error);
    assert!(n_err.body.contains("backend timed out"));

    // /settings exposes Notifications section, persists config changes, and Test notification works
    let dir = std::env::temp_dir().join(format!(
        "xagy_notif_settings_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cfg_path = dir.join("config.toml");
    app.config_save_path = Some(cfg_path.clone());
    command(&mut app, &backend, "/settings").await;
    let screen = draw(&mut app);
    assert!(screen.contains("Notifications"));
    assert!(screen.contains("Delivery"));
    assert!(screen.contains("Notify when"));

    // Navigate to notif_mode and change Auto -> Desktop, then run Test notification
    let mode_idx = app
        .panel
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .position(|r| r.id == "notif_mode")
        .unwrap();
    app.panel.as_mut().unwrap().selected = mode_idx;
    press(&mut app, &backend, KeyCode::Right).await;
    assert_eq!(
        Config::load_from(&cfg_path).unwrap().notifications.mode,
        xagy::config::NotificationMode::Desktop
    );
    let test_idx = app
        .panel
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .position(|r| r.id == "notif_test")
        .unwrap();
    app.panel.as_mut().unwrap().selected = test_idx;
    let scrolled = draw(&mut app);
    assert!(scrolled.contains("Test notification"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.notify.take().is_some());

    // Explicit agy notifications = false suppresses regular notifications
    app.agy_settings
        .values
        .insert("notifications".to_string(), json!(false));
    app.queue_notification(
        xagy::app::notify::NotificationKind::Done,
        "should be suppressed".to_string(),
    );
    assert!(app.notify.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn live_activity_agents_tab_shows_orchestrator_subagents_swarm_and_btw() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let sid = app.session_id.clone().unwrap();

    // Configure Orchestrator + Planner/Executor models
    app.models.push(xagy::acp::protocol::ModelInfo {
        model_id: "gemini-pro-orchestrator-neon".to_string(),
        name: "Orchestrator (Neon)".to_string(),
    });
    app.current_model_id = Some("gemini-pro-orchestrator-neon".to_string());
    app.orch_config = xagy::app::models::OrchestratorConfig {
        planner: xagy::app::models::ModelChoice {
            family: "Gemini 4 Neon".to_string(),
            effort: "Medium".to_string(),
        },
        executor: xagy::app::models::ModelChoice {
            family: "Gemini 4 Hydrogen".to_string(),
            effort: "Low".to_string(),
        },
    };

    let mut term = Terminal::new(TestBackend::new(140, 44)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let agents_tab = app
        .activity_tab_rects
        .iter()
        .find(|(t, _)| *t == xagy::app::ActivityTab::Agents)
        .unwrap()
        .1;

    // Click Agents tab -> displays Main + Orchestrator Planner/Executor
    click(&mut app, &backend, agents_tab.x + 1, agents_tab.y).await;
    assert_eq!(app.activity_tab, xagy::app::ActivityTab::Agents);

    app.begin_prompt();
    assert_eq!(
        app.orchestrator_phase,
        xagy::app::state::OrchestratorPhase::Planning
    );

    // Transition to Executing phase + invoke subagent + spawn swarm worker + add /btw
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "exit-plan-1".to_string(),
            name: Some("exit_plan_mode".to_string()),
            title: Some("exit_plan_mode".to_string()),
            kind: Some("other".to_string()),
            status: Some("completed".to_string()),
            ..Default::default()
        }),
    });
    assert_eq!(
        app.orchestrator_phase,
        xagy::app::state::OrchestratorPhase::Executing
    );

    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "sub-1".to_string(),
            name: Some("invoke_subagent".to_string()),
            title: Some("Researcher".to_string()),
            kind: Some("other".to_string()),
            status: Some("in_progress".to_string()),
            raw_input: Some(json!({
                "Role": "Codebase Researcher",
                "Model": "flash",
                "Prompt": "Inspect sidebar rendering"
            })),
            ..Default::default()
        }),
    });
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "swarm-1".to_string(),
            name: Some("swarm".to_string()),
            title: Some("swarm add".to_string()),
            kind: Some("other".to_string()),
            status: Some("completed".to_string()),
            raw_input: Some(json!({
                "action": "add",
                "name": "worker",
                "brief": "Add unit tests"
            })),
            ..Default::default()
        }),
    });
    app.btw = Some(xagy::app::state::Btw {
        session_id: "btw-1".to_string(),
        model: "Claude Opus 5.5 (Medium)".to_string(),
        question: "Does it compile?".to_string(),
        answer: String::new(),
        done: false,
    });

    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let txt = buffer_to_string(&term);
    assert!(txt.contains("Agents(4)"));
    assert!(txt.contains("Orchestrator (Neon)"));
    assert!(txt.contains("Planner: Gemini 4 Neon (Medium)"));
    assert!(txt.contains("Executor: Gemini 4 Hydrogen (Low)"));
    assert!(txt.contains("Codebase Researcher · Flash"));
    assert!(txt.contains("worker · Gemini 4 Hydrogen (Low)"));
    assert!(txt.contains("/btw · Claude Opus 5.5 (Medium)"));

    // Keyboard `a` when focused on Sidebar toggles Activity <-> Agents
    app.focus = Focus::Sidebar;
    press(&mut app, &backend, KeyCode::Char('a')).await;
    assert_eq!(app.activity_tab, xagy::app::ActivityTab::Activity);
    press(&mut app, &backend, KeyCode::Char('a')).await;
    assert_eq!(app.activity_tab, xagy::app::ActivityTab::Agents);
}

#[tokio::test]
async fn chat_images_render_horizontally_with_overflow_badge_and_click_navigation() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    app.turns.clear();
    app.prompt_count = 0;
    app.sidebar_open = false;

    for id in 1..=6 {
        app.composer
            .images
            .push(decode_image_attachment(id, sample_png_bytes(), None).unwrap());
    }
    app.composer.next_image_id = 7;
    app.composer.insert_str("check all 6 images");
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.composer.images.is_empty());

    // 80x32 without sidebar gives 72 inner cols -> fits 4 horizontal tiles (16x4 with 2-col gap) and +2
    let mut term = Terminal::new(TestBackend::new(80, 32)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);

    assert!(
        app.transcript.len() < 12,
        "expected compact horizontal layout, got {} lines",
        app.transcript.len()
    );
    assert_eq!(app.chat_image_preview_rects.len(), 4);
    let first_y = app.chat_image_preview_rects[0].2.y;
    for w in app.chat_image_preview_rects.windows(2) {
        assert_eq!(w[0].2.y, first_y);
        assert_eq!(w[1].2.y, first_y);
        assert!(w[0].2.x < w[1].2.x, "expected strictly left-to-right tiles");
    }
    assert!(screen.contains("1–4 of 6 images"));
    assert!(screen.contains("Img #1"));
    assert!(screen.contains("Img #4"));
    assert!(screen.contains("+2"));
    assert!(!screen.contains("Img #5"));

    // Click inline [›] nav button to slide right -> 2–5 of 6 with +1, then 3–6 of 6 without overflow
    let next_btn = app
        .chat_image_nav_rects
        .iter()
        .find(|(_, delta, _, _)| *delta == 1)
        .unwrap()
        .3;
    click(&mut app, &backend, next_btn.x, next_btn.y).await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("2–5 of 6 images"));
    assert!(screen.contains("Img #5"));
    assert!(screen.contains("+1"));

    let next_btn = app
        .chat_image_nav_rects
        .iter()
        .find(|(_, delta, _, _)| *delta == 1)
        .unwrap()
        .3;
    click(&mut app, &backend, next_btn.x, next_btn.y).await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("3–6 of 6 images"));
    assert!(screen.contains("Img #6"));
    assert!(!screen.contains("+1"));
    assert!(!screen.contains("+2"));

    // Click [‹] twice to slide back to start (1–4 of 6 with +2)
    for _ in 0..2 {
        let prev_btn = app
            .chat_image_nav_rects
            .iter()
            .find(|(_, delta, _, _)| *delta == -1)
            .unwrap()
            .3;
        click(&mut app, &backend, prev_btn.x, prev_btn.y).await;
        term.draw(|f| ui::draw(f, &mut app)).unwrap();
    }
    assert!(buffer_to_string(&term).contains("1–4 of 6 images"));

    // Enable Kitty Graphics mode and verify horizontal placements + +2 PNG overlay badge
    app.kitty_graphics = true;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.kitty_placements.len(), 4);
    let kitty_y = app.kitty_placements[0].rect.y;
    for w in app.kitty_placements.windows(2) {
        assert_eq!(w[0].rect.y, kitty_y);
        assert_eq!(w[1].rect.y, kitty_y);
        assert!(w[0].rect.x < w[1].rect.x);
    }
    assert_eq!(app.kitty_placements[0].badge, 0);
    assert_eq!(app.kitty_placements[3].id, 20_004);
    assert_eq!(app.kitty_placements[3].badge, 2);
    let plain_img4 = match &app.turns[0] {
        Turn::User { images, .. } => images[3].thumb_png_base64.clone(),
        _ => unreachable!(),
    };
    assert_ne!(app.kitty_placements[3].png_base64, plain_img4);

    // Click the last fitted (+2) thumbnail -> opens ImagePreview at image 4/6
    let last_tile = app.chat_image_preview_rects[3].2;
    click(&mut app, &backend, last_tile.x + 1, last_tile.y + 1).await;
    assert_eq!(app.modal, ActiveModal::ImagePreview);
    assert_eq!(app.preview_chat_image, Some((0, 3)));
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let modal_screen = buffer_to_string(&term);
    assert!(modal_screen.contains("Image Preview (4/6)"));
    assert!(modal_screen.contains("[← Prev]"));
    assert!(modal_screen.contains("[Next →]"));
    assert_eq!(app.kitty_placements.len(), 1);
    let modal_img_rect = app.kitty_placements[0].rect;
    for &r in app
        .preview_prev_rects
        .iter()
        .chain(app.preview_next_rects.iter())
        .chain(app.preview_index_rects.iter().map(|(_, r)| r))
    {
        let overlaps = modal_img_rect.x < r.x + r.width
            && r.x < modal_img_rect.x + modal_img_rect.width
            && modal_img_rect.y < r.y + r.height
            && r.y < modal_img_rect.y + modal_img_rect.height;
        assert!(!overlaps, "Kitty modal image must not overlap nav controls");
    }

    // Navigate via clickable Next arrow, side Prev arrow, numbered pill, wheel, and number keys
    let next_bar_rect = *app.preview_next_rects.last().unwrap();
    click(&mut app, &backend, next_bar_rect.x, next_bar_rect.y).await;
    assert_eq!(app.preview_chat_image, Some((0, 4)));
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    let prev_side_rect = app.preview_prev_rects[0];
    click(
        &mut app,
        &backend,
        prev_side_rect.x + 1,
        prev_side_rect.y + 1,
    )
    .await;
    assert_eq!(app.preview_chat_image, Some((0, 3)));
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    let pill_6 = app
        .preview_index_rects
        .iter()
        .find(|(idx, _)| *idx == 5)
        .unwrap()
        .1;
    click(&mut app, &backend, pill_6.x, pill_6.y).await;
    assert_eq!(app.preview_chat_image, Some((0, 5)));

    handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollDown, 40, 16));
    assert_eq!(app.preview_chat_image, Some((0, 0)));
    handle_mouse_event(&mut app, mouse(MouseEventKind::ScrollUp, 40, 16));
    assert_eq!(app.preview_chat_image, Some((0, 5)));

    press(&mut app, &backend, KeyCode::Char('2')).await;
    assert_eq!(app.preview_chat_image, Some((0, 1)));
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(app.preview_chat_image, None);
}

#[tokio::test]
async fn composer_attachment_strip_overflow_badge_and_click_navigation() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    for id in 1..=6 {
        app.composer
            .images
            .push(decode_image_attachment(id, sample_png_bytes(), None).unwrap());
    }
    app.composer.next_image_id = 7;

    // Half-block mode at 110 cols: 4 cards fit (8+1+15 = 24 cols each), 2 overflow (+2)
    let mut term = Terminal::new(TestBackend::new(110, 32)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("Attachments (6)"));
    assert!(screen.contains("1–4/6"));
    assert!(screen.contains("+2"));
    assert!(screen.contains("+2 more · zoom"));

    // Page forward twice in composer strip via clickable [›]
    let next_btn = app
        .composer_image_nav_rects
        .iter()
        .find(|(delta, _, _)| *delta == 1)
        .unwrap()
        .2;
    click(&mut app, &backend, next_btn.x, next_btn.y).await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("2–5/6"));
    assert!(buffer_to_string(&term).contains("+1"));

    let next_btn = app
        .composer_image_nav_rects
        .iter()
        .find(|(delta, _, _)| *delta == 1)
        .unwrap()
        .2;
    click(&mut app, &backend, next_btn.x, next_btn.y).await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let end_screen = buffer_to_string(&term);
    assert!(end_screen.contains("3–6/6"));
    assert!(!end_screen.contains("more · zoom"));

    // Kitty mode at 110 cols: 3 cards fit (16+1+15 = 32 cols each), reset to offset 0 -> +3 badge
    app.composer.image_offset = 0;
    app.kitty_graphics = true;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert_eq!(app.kitty_placements.len(), 3);
    assert_eq!(app.kitty_placements[2].id, 3);
    assert_eq!(app.kitty_placements[2].badge, 3);
    assert_ne!(
        app.kitty_placements[2].png_base64,
        app.composer.images[2].thumb_png_base64
    );

    // Click the overflow card's zoom/thumbnail -> opens ImagePreview at image 3/6
    let last_card = app.image_preview_rects.last().unwrap().1;
    click(&mut app, &backend, last_card.x, last_card.y).await;
    assert_eq!(app.modal, ActiveModal::ImagePreview);
    assert_eq!(app.image_preview_idx, 2);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("Image Preview (3/6)"));

    let next_rect = app.preview_next_rects[0];
    click(&mut app, &backend, next_rect.x + 1, next_rect.y + 1).await;
    assert_eq!(app.image_preview_idx, 3);
    term.draw(|f| ui::draw(f, &mut app)).unwrap();

    // Remove via [× Remove] and close modal
    let rm_rect = app.preview_remove_rect.unwrap();
    click(&mut app, &backend, rm_rect.x, rm_rect.y).await;
    assert_eq!(app.composer.images.len(), 5);
    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);
}

#[tokio::test]
async fn multi_image_strip_and_preview_never_panic_on_tiny_viewports() {
    let (mut app, _backend, _rx) = setup_demo_app().await;
    app.turns.clear();
    let imgs: Vec<_> = (1..=6)
        .map(|id| decode_image_attachment(id, sample_png_bytes(), None).unwrap())
        .collect();
    app.push_user_turn_with_images("tiny viewport test".to_string(), imgs.clone());
    app.composer.images = imgs;
    app.composer.next_image_id = 7;

    for kitty in [false, true] {
        app.kitty_graphics = kitty;
        for (w, h) in [(24, 8), (28, 10), (40, 14), (60, 20)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            app.modal = ActiveModal::None;
            app.preview_chat_image = None;
            term.draw(|f| ui::draw(f, &mut app)).unwrap();

            app.modal = ActiveModal::ImagePreview;
            app.image_preview_idx = 2;
            term.draw(|f| ui::draw(f, &mut app)).unwrap();

            app.preview_chat_image = Some((0, 4));
            term.draw(|f| ui::draw(f, &mut app)).unwrap();
        }
    }
}

#[tokio::test]
async fn solid_background_picker_custom_hex_settings_and_command_persist() {
    use ratatui::style::Color;
    use xagy::config::BackgroundPreset;

    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy-bg-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let tmp_cfg = dir.join("config.toml");
    app.config_save_path = Some(tmp_cfg.clone());

    // 1. Open /theme -> Background category -> preview OLED Black & Soft Paper (Light), then Esc cancels
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT),
    )
    .await;
    for _ in 0..5 {
        press(&mut app, &backend, KeyCode::Down).await;
    }
    assert_eq!(app.theme_picker_category, 5);
    assert!(!app.config.theme.glass);

    press(&mut app, &backend, KeyCode::Right).await;
    assert_eq!(app.theme_picker_pane, ThemePickerPane::Right);
    press(&mut app, &backend, KeyCode::Down).await; // OLED Black (idx 1)
    assert_eq!(app.palette.bg_base, Color::Rgb(0, 0, 0));

    let mut term = Terminal::new(TestBackend::new(110, 34)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let bg_screen = buffer_to_string(&term);
    assert!(bg_screen.contains("SOLID BACKGROUND"));
    assert!(bg_screen.contains("OLED Black"));
    assert!(bg_screen.contains("[b] Bg: OLED Black"));

    // Move down to Soft Paper (Light) -> fg_primary adapts to dark high-contrast text
    for _ in 0..(BackgroundPreset::ALL.len() - 2) {
        press(&mut app, &backend, KeyCode::Down).await;
    }
    assert_eq!(app.palette.bg_base, Color::Rgb(246, 244, 239));
    match app.palette.fg_primary {
        Color::Rgb(r, g, b) => assert!(r < 80 && g < 80 && b < 80, "expected dark fg on light bg"),
        other => panic!("expected RGB fg_primary, got {other:?}"),
    }

    press(&mut app, &backend, KeyCode::Esc).await;
    assert_eq!(app.modal, ActiveModal::None);
    assert!(app.config.theme.glass);
    assert_eq!(app.config.theme.background, "auto");
    assert_eq!(app.palette.bg_base, Color::Reset);

    // 2. Quick [b] key inside /theme + Custom hex inline input via /background
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT),
    )
    .await;
    press(&mut app, &backend, KeyCode::Char('b')).await;
    assert!(!app.config.theme.glass);
    assert_eq!(app.palette.bg_base, Color::Rgb(0, 0, 0));
    press(&mut app, &backend, KeyCode::Esc).await;

    command(&mut app, &backend, "/background").await;
    assert_eq!(app.modal, ActiveModal::ThemePicker);
    assert_eq!(app.theme_picker_category, 5);
    assert_eq!(app.theme_picker_pane, ThemePickerPane::Right);
    for _ in 0..BackgroundPreset::ALL.len() {
        press(&mut app, &backend, KeyCode::Down).await;
    }
    assert_eq!(app.theme_picker_item, BackgroundPreset::ALL.len());
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.theme_bg_editing);
    type_keys(&mut app, &backend, "#1a1026").await;
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    assert!(buffer_to_string(&term).contains("Hex: #1a1026_"));
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.modal, ActiveModal::None);
    assert!(!app.theme_bg_editing);
    assert_eq!(app.palette.bg_base, Color::Rgb(0x1a, 0x10, 0x26));
    let loaded = Config::load_from(&tmp_cfg).unwrap();
    assert!(!loaded.theme.glass);
    assert_eq!(loaded.theme.background, "#1a1026");

    // 3. Tiny viewports with Background picker open never panic
    command(&mut app, &backend, "/background").await;
    for (w, h) in [(24, 10), (40, 14), (64, 20)] {
        let mut tiny = Terminal::new(TestBackend::new(w, h)).unwrap();
        tiny.draw(|f| ui::draw(f, &mut app)).unwrap();
    }
    press(&mut app, &backend, KeyCode::Esc).await;

    // 4. /background and /bg commands + invalid rejection
    command(&mut app, &backend, "/background midnight").await;
    assert_eq!(app.palette.bg_base, Color::Rgb(11, 18, 32));
    assert_eq!(
        Config::load_from(&tmp_cfg).unwrap().theme.background,
        "midnight"
    );

    command(&mut app, &backend, "/bg #0d1117").await;
    assert_eq!(app.palette.bg_base, Color::Rgb(13, 17, 23));
    assert_eq!(
        Config::load_from(&tmp_cfg).unwrap().theme.background,
        "#0d1117"
    );

    command(&mut app, &backend, "/bg nope").await;
    assert_eq!(app.palette.bg_base, Color::Rgb(13, 17, 23));
    assert!(
        app.toast
            .as_ref()
            .unwrap()
            .message
            .contains("Unknown background")
    );

    // 5. /settings Solid background row cycling + custom hex prompt
    command(&mut app, &backend, "/settings").await;
    assert_eq!(app.modal, ActiveModal::Panel);
    app.panel.as_mut().unwrap().select_id("background");
    press(&mut app, &backend, KeyCode::Right).await;
    assert_eq!(
        Config::load_from(&tmp_cfg).unwrap().theme.background,
        "auto"
    );

    press(&mut app, &backend, KeyCode::Enter).await;
    for _ in 0..4 {
        press(&mut app, &backend, KeyCode::Backspace).await;
    }
    type_keys(&mut app, &backend, "#102030").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.palette.bg_base, Color::Rgb(0x10, 0x20, 0x30));
    assert_eq!(
        Config::load_from(&tmp_cfg).unwrap().theme.background,
        "#102030"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn sidebar_and_tabs_persist_across_restarts_and_respect_no_sidebar_flag() {
    use xagy::config::ActivityTab;

    let (tx, _rx) = mpsc::unbounded_channel();
    let backend: Arc<dyn AcpBackend> = Arc::new(MockAcpBackend::new(tx));
    let _ = backend.initialize().await.unwrap();
    let sess = backend
        .load_session("demo-session-001", "/tmp")
        .await
        .unwrap();

    let dir = std::env::temp_dir().join(format!(
        "xagy_sidebar_persist_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.toml");
    std::fs::write(&cfg_path, Config::default_toml()).unwrap();

    let initial_cfg = Config::load_from(&cfg_path).unwrap();
    let mut app = AppState::new(initial_cfg.clone(), "/tmp".to_string());
    app.is_demo = true;
    app.config_save_path = Some(cfg_path.clone());
    app.config_before_flags = Some((initial_cfg.clone(), initial_cfg));
    app.last_model_path = None;
    app.orch_settings_path = None;
    app.favorites_path = None;
    app.usage_cache_path = None;
    app.apply_session_init(sess, false);

    assert!(!app.sidebar_open);
    assert_eq!(app.sidebar_tab, SidebarTab::Thinking);
    assert_eq!(app.activity_tab, ActivityTab::Activity);

    // Draw so screen area width is >= SIDEBAR_MIN_WIDTH
    let _ = draw(&mut app);

    // 1. Toggle sidebar open with Tab and switch SidebarTab & ActivityTab
    press(&mut app, &backend, KeyCode::Tab).await;
    assert!(app.sidebar_open);
    app.focus = Focus::Sidebar;
    press(&mut app, &backend, KeyCode::Char('3')).await;
    assert_eq!(app.sidebar_tab, SidebarTab::Files);
    press(&mut app, &backend, KeyCode::Char('a')).await;
    assert_eq!(app.activity_tab, ActivityTab::Agents);

    // 2. Toggle Activity panel off and back on via Alt+2
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('2'), KeyModifiers::ALT),
    )
    .await;
    assert!(!app.show_activity);
    assert!(app.sidebar_open);

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('2'), KeyModifiers::ALT),
    )
    .await;
    assert!(app.show_activity);

    // 3. Reload config into a fresh AppState -> all sidebar/panel/tab choices are remembered
    let saved_cfg = Config::load_from(&cfg_path).unwrap();
    assert!(saved_cfg.ui.sidebar_open);
    assert!(saved_cfg.ui.show_inspector);
    assert!(saved_cfg.ui.show_activity);
    assert_eq!(saved_cfg.ui.sidebar_tab, SidebarTab::Files);
    assert_eq!(saved_cfg.ui.activity_tab, ActivityTab::Agents);

    let restarted = AppState::new(saved_cfg.clone(), "/tmp".to_string());
    assert!(restarted.sidebar_open);
    assert!(restarted.show_inspector);
    assert!(restarted.show_activity);
    assert_eq!(restarted.sidebar_tab, SidebarTab::Files);
    assert_eq!(restarted.activity_tab, ActivityTab::Agents);

    // 4. Toggle panels via /settings -> turns sidebar_open off and back on
    app.focus = Focus::Composer;
    command(&mut app, &backend, "/settings").await;
    assert_eq!(app.modal, ActiveModal::Panel);
    app.panel.as_mut().unwrap().select_id("panels");
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.sidebar_open);
    assert!(!Config::load_from(&cfg_path).unwrap().ui.sidebar_open);
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.sidebar_open);
    assert!(Config::load_from(&cfg_path).unwrap().ui.sidebar_open);
    press(&mut app, &backend, KeyCode::Esc).await;

    // 5. Simulate `--no-sidebar` launch: saving an unrelated setting must not overwrite config's sidebar_open
    let file_cfg = Config::load_from(&cfg_path).unwrap();
    let mut app_no_sidebar = AppState::new(file_cfg.clone(), "/tmp".to_string());
    app_no_sidebar.config_save_path = Some(cfg_path.clone());
    app_no_sidebar.sidebar_open = false;
    app_no_sidebar.config_before_flags = Some((file_cfg.clone(), file_cfg));
    app_no_sidebar.toggle_vim_mode();
    let after_unrelated = Config::load_from(&cfg_path).unwrap();
    assert!(after_unrelated.ui.sidebar_open);
    assert!(after_unrelated.ui.vim_mode);
    assert_eq!(after_unrelated.ui.sidebar_tab, SidebarTab::Files);
    assert_eq!(after_unrelated.ui.activity_tab, ActivityTab::Agents);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn per_session_models_restore_on_resume_without_clobbering_other_sessions() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy_per_session_model_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let lm_path = dir.join("last_model.json");
    let set_path = dir.join("settings.json");
    app.last_model_path = Some(lm_path.clone());
    app.orch_settings_path = Some(set_path.clone());

    // Session A selects Gemini 4 Neon (Low)
    command(&mut app, &backend, "/effort low").await;
    assert_eq!(app.current_model_id.as_deref(), Some("gemini-4-neon-low"));

    // Session B switches to Claude Opus 5.5 (Medium)
    xagy::app::send::open_now(
        &mut app,
        &backend,
        xagy::app::send::Open::Session {
            id: "demo-session-002".to_string(),
            cwd: "/tmp".to_string(),
            title: "Session B".to_string(),
        },
    )
    .await;
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: "demo-session-002".to_string(),
        update: SessionUpdate::ConfigOptionUpdate {
            config_options: vec![xagy::acp::protocol::ConfigOption {
                id: "model".to_string(),
                name: "Model".to_string(),
                category: Some("model".to_string()),
                current_value: Some("claude-opus-5-5-medium".to_string()),
                options: Vec::new(),
            }],
        },
    });
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("claude-opus-5-5-medium")
    );

    // Resuming Session A restores Session A's own remembered model
    xagy::app::send::open_now(
        &mut app,
        &backend,
        xagy::app::send::Open::Session {
            id: "demo-session-001".to_string(),
            cwd: "/tmp".to_string(),
            title: "Session A".to_string(),
        },
    )
    .await;
    assert_eq!(app.current_model_id.as_deref(), Some("gemini-4-neon-low"));

    // An unrecorded / new session falls back to the latest global model (Claude Opus 5.5 Medium)
    xagy::app::send::open_now(
        &mut app,
        &backend,
        xagy::app::send::Open::Session {
            id: "demo-session-999".to_string(),
            cwd: "/tmp".to_string(),
            title: "Unrecorded".to_string(),
        },
    )
    .await;
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("claude-opus-5-5-medium")
    );

    let init_new = backend.new_session("/tmp").await.unwrap();
    app.apply_session_init(init_new, false);
    xagy::app::actions::restore_last_model(&mut app, &backend).await;
    assert_eq!(
        app.current_model_id.as_deref(),
        Some("claude-opus-5-5-medium")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn send_failure_restores_one_shot_model_and_caps_shell_context() {
    struct FailingPromptBackend {
        inner: MockAcpBackend,
        set_model_calls: Arc<tokio::sync::Mutex<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl AcpBackend for FailingPromptBackend {
        async fn initialize(&self) -> anyhow::Result<xagy::acp::protocol::InitializeResult> {
            self.inner.initialize().await
        }
        async fn list_sessions(
            &self,
            cwd: &str,
        ) -> anyhow::Result<Vec<xagy::acp::protocol::SessionSummary>> {
            self.inner.list_sessions(cwd).await
        }
        async fn new_session(
            &self,
            cwd: &str,
        ) -> anyhow::Result<xagy::acp::protocol::SessionStateInit> {
            self.inner.new_session(cwd).await
        }
        async fn load_session(
            &self,
            session_id: &str,
            cwd: &str,
        ) -> anyhow::Result<xagy::acp::protocol::SessionStateInit> {
            self.inner.load_session(session_id, cwd).await
        }
        async fn close_session(&self, session_id: &str) -> anyhow::Result<()> {
            self.inner.close_session(session_id).await
        }
        async fn start_prompt(
            &self,
            _session_id: &str,
            _text: &str,
            _images: &[xagy::acp::protocol::PromptImage],
        ) -> anyhow::Result<()> {
            anyhow::bail!("simulated prompt error")
        }
        async fn cancel(&self, session_id: &str) -> anyhow::Result<()> {
            self.inner.cancel(session_id).await
        }
        async fn set_model(&self, session_id: &str, model_id: &str) -> anyhow::Result<()> {
            self.set_model_calls.lock().await.push(model_id.to_string());
            self.inner.set_model(session_id, model_id).await
        }
        async fn set_mode(&self, session_id: &str, mode_id: &str) -> anyhow::Result<()> {
            self.inner.set_mode(session_id, mode_id).await
        }
        async fn set_config_option(
            &self,
            session_id: &str,
            config_id: &str,
            value: &str,
        ) -> anyhow::Result<()> {
            self.inner
                .set_config_option(session_id, config_id, value)
                .await
        }
        async fn respond_permission(
            &self,
            request: &xagy::acp::protocol::PermissionRequest,
            decision: xagy::acp::protocol::PermissionDecision,
        ) -> anyhow::Result<()> {
            self.inner.respond_permission(request, decision).await
        }
    }

    let (tx, _rx) = mpsc::unbounded_channel();
    let calls = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let backend: Arc<dyn AcpBackend> = Arc::new(FailingPromptBackend {
        inner: MockAcpBackend::new(tx),
        set_model_calls: Arc::clone(&calls),
    });
    let _ = backend.initialize().await.unwrap();
    let sess = backend
        .load_session("demo-session-001", "/tmp")
        .await
        .unwrap();

    let mut app = AppState::new(Config::default(), "/tmp".to_string());
    app.is_demo = true;
    app.apply_session_init(sess, false);
    assert_eq!(app.current_model_id.as_deref(), Some("gemini-4-neon-high"));

    app.shell_context = "a".repeat(20_000);
    let screen = draw(&mut app);
    assert!(screen.contains("shell ctx"));

    xagy::app::send::send(
        &mut app,
        &backend,
        xagy::app::send::Prompt {
            text: "try once".to_string(),
            images: Vec::new(),
            media: Vec::new(),
            model: Some("claude-opus-5-5-medium".to_string()),
        },
    )
    .await;

    assert_eq!(app.current_model_id.as_deref(), Some("gemini-4-neon-high"));
    assert!(app.model_back.is_none());
    assert!(app.shell_context.chars().count() <= 16_000);
    assert!(
        app.shell_context
            .starts_with("[earlier shell output truncated]\n")
    );
    let recorded = calls.lock().await.clone();
    assert_eq!(
        recorded,
        vec![
            "claude-opus-5-5-medium".to_string(),
            "gemini-4-neon-high".to_string()
        ]
    );
}

#[tokio::test]
async fn usage_and_context_show_cached_and_thought_tokens_and_poll_backs_off() {
    use std::time::Duration;
    use xagy::acp::protocol::{PromptResult, TokenUsage};
    use xagy::app::agy_data::mock_usage_data;
    use xagy::app::state::UiAsyncEvent;

    let (mut app, backend, _rx) = setup_demo_app().await;
    app.total_input_tokens = 0;
    app.total_output_tokens = 0;
    app.total_cached_read_tokens = 0;
    app.total_cached_write_tokens = 0;
    app.total_thought_tokens = 0;
    app.total_tokens = 0;

    let sid = app.session_id.clone().unwrap();
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::UsageUpdate {
            used: 2000,
            size: 100_000,
        },
    });
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid,
        result: Ok(PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: Some(TokenUsage {
                input_tokens: 1200,
                output_tokens: 64,
                cached_read_tokens: 800,
                cached_write_tokens: 100,
                thought_tokens: 28,
                total_tokens: 2192,
            }),
            meta: None,
        }),
    });

    assert_eq!(app.total_input_tokens, 1200);
    assert_eq!(app.total_output_tokens, 64);
    assert_eq!(app.total_cached_read_tokens, 800);
    assert_eq!(app.total_cached_write_tokens, 100);
    assert_eq!(app.total_thought_tokens, 28);
    assert_eq!(app.total_tokens, 2192);

    // /usage renders full breakdown cleanly on both wide and tight viewports
    app.usage_data = Some(mock_usage_data());
    app.modal = ActiveModal::UsageModal;
    let mut wide = Terminal::new(TestBackend::new(120, 36)).unwrap();
    wide.draw(|f| ui::draw(f, &mut app)).unwrap();
    let wide_screen = buffer_to_string(&wide);
    assert!(wide_screen.contains("Total: 2192"));
    assert!(wide_screen.contains("Cached: 800 (40% hit)"));
    assert!(wide_screen.contains("Cache write: 100"));
    assert!(wide_screen.contains("Thought: 28"));

    let mut narrow = Terminal::new(TestBackend::new(64, 18)).unwrap();
    narrow.draw(|f| ui::draw(f, &mut app)).unwrap();

    // /context info modal includes cached read hit % and thought tokens
    press(&mut app, &backend, KeyCode::Esc).await;
    command(&mut app, &backend, "/context").await;
    assert_eq!(app.modal, ActiveModal::InfoModal);
    let context_screen = draw(&mut app);
    assert!(context_screen.contains("800 cached read (40% hit)"));
    assert!(context_screen.contains("28 thought"));

    // Usage poll interval is None when hidden, enabled in UsageModal (non-demo), and backs off on errors
    app.is_demo = false;
    app.modal = ActiveModal::None;
    assert!(app.usage_refresh_interval().is_none());

    app.modal = ActiveModal::UsageModal;
    let interval = app.usage_refresh_interval().unwrap();
    app.handle_ui_async_event(UiAsyncEvent::UsageLoaded(Err("offline".to_string())));
    assert!(app.next_usage_refresh_delay(interval) >= Duration::from_secs(10));
    app.handle_ui_async_event(UiAsyncEvent::UsageLoaded(Err("offline".to_string())));
    assert!(app.next_usage_refresh_delay(interval) >= Duration::from_secs(20));
    app.handle_ui_async_event(UiAsyncEvent::UsageLoaded(Err("offline".to_string())));
    assert!(app.next_usage_refresh_delay(interval) >= Duration::from_secs(40));
    app.handle_ui_async_event(UiAsyncEvent::UsageLoaded(Ok(mock_usage_data())));
    assert!(app.next_usage_refresh_delay(interval) <= interval);
}

#[tokio::test]
async fn multi_step_thinking_duration_activity_label_and_concurrent_prompts() {
    use std::time::Duration;
    use xagy::acp::protocol::{PromptResult, TextChunk};
    use xagy::app::send::Prompt;

    let (mut app, _backend, _rx) = setup_demo_app().await;
    let sid = app.session_id.clone().unwrap();

    // 1. Multi-step thinking across tool calls accumulates elapsed time and preserves Running tool / Working
    app.begin_prompt();
    app.in_flight_prompts.push_back(Prompt {
        text: "first".to_string(),
        ..Default::default()
    });
    app.turns.push(Turn::User {
        text: "first".to_string(),
        images: Vec::new(),
        media: Vec::new(),
        prompt_index: 10,
    });
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::AgentThoughtChunk {
            content: TextChunk {
                kind: Some("text".to_string()),
                text: "step 1".to_string(),
            },
            message_id: None,
        },
    });
    tokio::time::sleep(Duration::from_millis(12)).await;
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "t-step".to_string(),
            name: Some("read_file".to_string()),
            title: Some("Read Cargo.toml".to_string()),
            kind: Some("read".to_string()),
            status: Some("in_progress".to_string()),
            args: None,
            locations: Vec::new(),
            raw_input: None,
            raw_output: None,
            content: Vec::new(),
            meta: None,
        }),
    });
    assert_eq!(app.activity_label(), "Running tool");

    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::ToolCallUpdate(ToolCallData {
            tool_call_id: "t-step".to_string(),
            name: None,
            title: None,
            kind: None,
            status: Some("completed".to_string()),
            args: None,
            locations: Vec::new(),
            raw_input: None,
            raw_output: None,
            content: Vec::new(),
            meta: None,
        }),
    });
    assert_eq!(app.activity_label(), "Working");

    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::AgentThoughtChunk {
            content: TextChunk {
                kind: Some("text".to_string()),
                text: "step 2".to_string(),
            },
            message_id: None,
        },
    });
    tokio::time::sleep(Duration::from_millis(12)).await;
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid.clone(),
        result: Ok(PromptResult::default()),
    });
    let Some(Turn::Assistant {
        thinking,
        thinking_duration_ms,
        streaming,
        ..
    }) = app.turns.last()
    else {
        panic!("expected assistant turn");
    };
    assert!(!streaming);
    assert!(thinking.contains("step 1") && thinking.contains("step 2"));
    assert!(*thinking_duration_ms >= 20, "got {thinking_duration_ms}ms");

    // 2. Concurrent prompts in flight only finalize the older turn on the first PromptFinished
    app.begin_prompt();
    app.in_flight_prompts.push_back(Prompt {
        text: "p1".to_string(),
        ..Default::default()
    });
    app.turns.push(Turn::User {
        text: "p1".to_string(),
        images: Vec::new(),
        media: Vec::new(),
        prompt_index: 11,
    });
    let a1 = app.turns.len();
    app.turns.push(Turn::Assistant {
        text: "ans 1".to_string(),
        thinking: String::new(),
        thinking_expanded: false,
        streaming: true,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        message_id: None,
    });

    app.begin_prompt();
    app.in_flight_prompts.push_back(Prompt {
        text: "p2".to_string(),
        ..Default::default()
    });
    app.turns.push(Turn::User {
        text: "p2".to_string(),
        images: Vec::new(),
        media: Vec::new(),
        prompt_index: 12,
    });
    let a2 = app.turns.len();
    app.turns.push(Turn::Assistant {
        text: "ans 2".to_string(),
        thinking: String::new(),
        thinking_expanded: false,
        streaming: true,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        message_id: None,
    });

    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid.clone(),
        result: Ok(PromptResult::default()),
    });
    assert!(app.streaming);
    assert_eq!(app.prompts_in_flight, 1);
    assert_eq!(app.in_flight_prompts.len(), 1);
    assert_eq!(app.in_flight_prompts[0].text, "p2");
    assert!(matches!(
        app.turns[a1],
        Turn::Assistant {
            streaming: false,
            ..
        }
    ));
    assert!(matches!(
        app.turns[a2],
        Turn::Assistant {
            streaming: true,
            ..
        }
    ));

    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: sid,
        result: Ok(PromptResult::default()),
    });
    assert!(!app.streaming);
    assert_eq!(app.prompts_in_flight, 0);
    assert!(app.in_flight_prompts.is_empty());
    assert!(matches!(
        app.turns[a2],
        Turn::Assistant {
            streaming: false,
            ..
        }
    ));
}

#[tokio::test]
async fn edge_cases_delete_unused_requeue_confirm_s_thinking_rows_and_apply_effort() {
    use xagy::acp::protocol::{
        AvailableCommand, ConfigOption, ConfigOptionChoice, ModelInfo, SessionSummary,
    };
    use xagy::app::run_command::{apply_effort, delete_unused_sessions};

    struct ListFailBackend {
        inner: MockAcpBackend,
        unused: tokio::sync::Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl AcpBackend for ListFailBackend {
        async fn initialize(&self) -> anyhow::Result<xagy::acp::protocol::InitializeResult> {
            self.inner.initialize().await
        }
        async fn list_sessions(&self, _cwd: &str) -> anyhow::Result<Vec<SessionSummary>> {
            anyhow::bail!("list failed")
        }
        async fn new_session(
            &self,
            cwd: &str,
        ) -> anyhow::Result<xagy::acp::protocol::SessionStateInit> {
            self.inner.new_session(cwd).await
        }
        async fn load_session(
            &self,
            session_id: &str,
            cwd: &str,
        ) -> anyhow::Result<xagy::acp::protocol::SessionStateInit> {
            self.inner.load_session(session_id, cwd).await
        }
        async fn close_session(&self, session_id: &str) -> anyhow::Result<()> {
            self.inner.close_session(session_id).await
        }
        async fn add_unused_session(&self, session_id: &str) {
            self.unused.lock().await.push(session_id.to_string());
        }
        async fn take_unused_sessions(&self, keep: Option<&str>) -> Vec<String> {
            let mut guard = self.unused.lock().await;
            let mut out = Vec::new();
            let mut kept = Vec::new();
            for id in guard.drain(..) {
                if keep == Some(id.as_str()) {
                    kept.push(id);
                } else {
                    out.push(id);
                }
            }
            *guard = kept;
            out
        }
        async fn start_prompt(
            &self,
            session_id: &str,
            text: &str,
            images: &[xagy::acp::protocol::PromptImage],
        ) -> anyhow::Result<()> {
            self.inner.start_prompt(session_id, text, images).await
        }
        async fn cancel(&self, session_id: &str) -> anyhow::Result<()> {
            self.inner.cancel(session_id).await
        }
        async fn set_model(&self, session_id: &str, model_id: &str) -> anyhow::Result<()> {
            self.inner.set_model(session_id, model_id).await
        }
        async fn set_mode(&self, session_id: &str, mode_id: &str) -> anyhow::Result<()> {
            self.inner.set_mode(session_id, mode_id).await
        }
        async fn set_config_option(
            &self,
            session_id: &str,
            config_id: &str,
            value: &str,
        ) -> anyhow::Result<()> {
            self.inner
                .set_config_option(session_id, config_id, value)
                .await
        }
        async fn respond_permission(
            &self,
            request: &xagy::acp::protocol::PermissionRequest,
            decision: xagy::acp::protocol::PermissionDecision,
        ) -> anyhow::Result<()> {
            self.inner.respond_permission(request, decision).await
        }
    }

    // 1. delete_unused_sessions re-queues unused IDs if list_sessions fails
    let (tx0, _rx0) = mpsc::unbounded_channel();
    let list_fail = ListFailBackend {
        inner: MockAcpBackend::new(tx0),
        unused: tokio::sync::Mutex::new(Vec::new()),
    };
    list_fail.add_unused_session("unused-123").await;
    delete_unused_sessions(&list_fail, None).await;
    assert_eq!(
        list_fail.take_unused_sessions(None).await,
        vec!["unused-123"]
    );

    // 2. Confirm `s` key preserves composer images & history
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    let backend: Arc<dyn AcpBackend> = mock.clone();
    let _ = backend.initialize().await.unwrap();
    let sess = backend
        .load_session("demo-session-001", "/tmp")
        .await
        .unwrap();
    let mut app = AppState::new(Config::default(), "/tmp".to_string());
    app.is_demo = true;
    app.orch_settings_path = None;
    app.agy_settings = AgySettings::load(None, None);
    app.last_model_path = None;
    app.favorites_path = None;
    app.config_save_path = None;
    app.usage_cache_path = None;
    app.draft_images_dir = None;
    app.session_images_dir = None;
    app.apply_session_init(sess, false);
    while let Ok(ev) = rx.try_recv() {
        app.handle_backend_event(ev);
    }
    app.composer
        .images
        .push(decode_image_attachment(1, sample_png_bytes(), None).unwrap());
    app.focus = Focus::Composer;
    app.composer.set_text("/hologram now");
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.modal, ActiveModal::Confirm);
    press(&mut app, &backend, KeyCode::Char('s')).await;
    assert_eq!(
        app.composer.history.last().map(String::as_str),
        Some("/hologram now")
    );
    assert_eq!(mock.last_sent_images.lock().await.len(), 1);

    // 3. AvailableCommandsUpdate marks render_dirty
    let sid = app.session_id.clone().unwrap();
    app.render_dirty = false;
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid,
        update: SessionUpdate::AvailableCommandsUpdate {
            available_commands: vec![AvailableCommand {
                name: "review".to_string(),
                description: "Review".to_string(),
            }],
        },
    });
    assert!(app.render_dirty);

    // 4. thinking_rows cleared on apply_session_init(clear_turns = true)
    app.thinking_rows.insert(0, (1, vec!["stale".to_string()]));
    let fresh_init = backend.new_session("/tmp").await.unwrap();
    app.apply_session_init(fresh_init, true);
    assert!(app.thinking_rows.is_empty());

    // 5. apply_effort preserves hyphenated model IDs whose suffix is not an effort level
    app.models = vec![
        ModelInfo {
            model_id: "my-model-v2".to_string(),
            name: "My Model v2".to_string(),
        },
        ModelInfo {
            model_id: "my-model-v2-high".to_string(),
            name: "My Model v2 (High)".to_string(),
        },
    ];
    app.current_model_id = Some("my-model-v2".to_string());
    app.config_options = vec![ConfigOption {
        id: "thought_level".to_string(),
        name: "Thinking Level".to_string(),
        category: Some("thought_level".to_string()),
        current_value: Some("low".to_string()),
        options: vec![
            ConfigOptionChoice {
                value: "low".to_string(),
                name: "Low".to_string(),
            },
            ConfigOptionChoice {
                value: "high".to_string(),
                name: "High".to_string(),
            },
        ],
    }];
    apply_effort(&mut app, &backend, "high", false).await;
    assert_eq!(app.current_model_id.as_deref(), Some("my-model-v2-high"));
}

async fn setup_mock_app() -> (
    AppState,
    Arc<MockAcpBackend>,
    Arc<dyn AcpBackend>,
    mpsc::UnboundedReceiver<BackendEvent>,
) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mock = Arc::new(MockAcpBackend::new(tx));
    let backend: Arc<dyn AcpBackend> = mock.clone();
    let _ = backend.initialize().await.unwrap();
    let sess = backend
        .load_session("demo-session-001", "/tmp")
        .await
        .unwrap();
    let mut app = AppState::new(Config::default(), "/tmp".to_string());
    app.sidebar_open = true;
    app.is_demo = true;
    app.orch_settings_path = None;
    app.agy_settings = AgySettings::load(None, None);
    app.last_model_path = None;
    app.favorites_path = None;
    app.config_save_path = None;
    app.usage_cache_path = None;
    app.draft_images_dir = None;
    app.session_images_dir = None;
    app.apply_session_init(sess, false);
    while let Ok(ev) = rx.try_recv() {
        app.handle_backend_event(ev);
    }
    (app, mock, backend, rx)
}

#[tokio::test]
async fn per_turn_fork_command_and_picker_truncate_turns_and_pass_message_id() {
    use xagy::app::tools::Tool;

    let (mut app, mock, backend, _rx) = setup_mock_app().await;
    app.turns = vec![
        Turn::User {
            prompt_index: 1,
            text: "First question".to_string(),
            images: Vec::new(),
            media: Vec::new(),
        },
        Turn::Assistant {
            thinking: String::new(),
            thinking_expanded: false,
            thinking_started_at: None,
            thinking_duration_ms: 0,
            text: "First answer".to_string(),
            streaming: false,
            message_id: Some("step-1".to_string()),
        },
        Turn::User {
            prompt_index: 2,
            text: "Second question".to_string(),
            images: Vec::new(),
            media: Vec::new(),
        },
        Turn::Assistant {
            thinking: String::new(),
            thinking_expanded: false,
            thinking_started_at: None,
            thinking_duration_ms: 0,
            text: "Second answer".to_string(),
            streaming: false,
            message_id: Some("step-2".to_string()),
        },
    ];
    app.prompt_count = 2;

    command(&mut app, &backend, "/fork pick").await;
    assert_eq!(app.modal, ActiveModal::Panel);
    let panel = app.panel.as_ref().unwrap();
    assert_eq!(panel.tool, Tool::Fork);
    assert_eq!(panel.rows.len(), 2);
    assert_eq!(panel.selected, 1);

    // Move to turn #1 and press Enter to fork there
    press(&mut app, &backend, KeyCode::Up).await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(
        mock.last_fork_message_id.lock().await.as_deref(),
        Some("step-1")
    );
    assert_eq!(app.prompt_count, 1);
    assert!(matches!(
        app.turns.last(),
        Some(Turn::Notice(n)) if n.contains("Forked after turn #1")
    ));

    // Direct /fork 2 after adding a second turn
    app.turns.push(Turn::User {
        prompt_index: 2,
        text: String::new(),
        images: Vec::new(),
        media: vec![xagy::ui::clipboard::MediaAttachment {
            id: 1,
            kind: xagy::ui::clipboard::MediaKind::Pdf,
            name: "doc.pdf".to_string(),
            mime_type: "application/pdf".to_string(),
            uri: "file:///tmp/doc.pdf".to_string(),
            bytes: b"%PDF".to_vec(),
        }],
    });
    app.turns.push(Turn::Assistant {
        thinking: String::new(),
        thinking_expanded: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        text: "Read PDF".to_string(),
        streaming: false,
        message_id: Some("step-2".to_string()),
    });
    app.prompt_count = 2;
    let forkable = app.forkable_turns();
    assert_eq!(forkable.len(), 2);
    assert!(forkable[1].2.starts_with("(attached media)"));

    command(&mut app, &backend, "/fork 2").await;
    assert_eq!(
        mock.last_fork_message_id.lock().await.as_deref(),
        Some("step-2")
    );
    assert_eq!(app.prompt_count, 2);
    assert!(matches!(
        app.turns.last(),
        Some(Turn::Notice(n)) if n.contains("Forked after turn #2")
    ));
}

#[tokio::test]
async fn multimodal_attach_command_composer_chips_removal_and_acp_delivery() {
    use xagy::acp::protocol::PromptAttachment;

    let dir = std::env::temp_dir().join(format!(
        "xagy_attach_tui_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("spec.pdf");
    let mp3 = dir.join("voice.mp3");
    std::fs::write(&pdf, b"%PDF-1.4\nhello world\n").unwrap();
    std::fs::write(&mp3, b"ID3\x04\x00audio-bytes").unwrap();

    let (mut app, mock, backend, _rx) = setup_mock_app().await;
    let attach = |app: &mut AppState, p: &std::path::Path| {
        app.focus = Focus::Composer;
        app.composer.set_text(&format!("/attach {}", p.display()));
    };
    attach(&mut app, &pdf);
    press(&mut app, &backend, KeyCode::Enter).await;
    attach(&mut app, &mp3);
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.composer.media.len(), 2);

    let screen = draw(&mut app);
    assert!(screen.contains("[PDF spec.pdf"));
    assert!(screen.contains("[AUDIO voice.mp3"));

    // Alt+X removes the last media item (voice.mp3)
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
    )
    .await;
    assert_eq!(app.composer.media.len(), 1);
    assert_eq!(app.composer.media[0].name, "spec.pdf");

    // Re-attach mp3 and send both with text
    attach(&mut app, &mp3);
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.composer.media.len(), 2);
    app.focus = Focus::Composer;
    app.composer.set_text("Summarize both");
    press(&mut app, &backend, KeyCode::Enter).await;

    let sent = mock.last_sent_attachments.lock().await.clone();
    assert_eq!(sent.len(), 2);
    assert!(matches!(
        &sent[0],
        PromptAttachment::Resource { mime_type, uri, .. }
            if mime_type == "application/pdf" && uri.ends_with("spec.pdf")
    ));
    assert!(matches!(
        &sent[1],
        PromptAttachment::Audio { mime_type, .. } if mime_type == "audio/mpeg"
    ));

    let chat_screen = draw(&mut app);
    assert!(chat_screen.contains("PDF spec.pdf"));

    // Media-only prompt submits cleanly without text
    app.streaming = false;
    attach(&mut app, &pdf);
    press(&mut app, &backend, KeyCode::Enter).await;
    app.focus = Focus::Composer;
    app.composer.lines = vec![String::new()];
    app.composer.row = 0;
    app.composer.col = 0;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.composer.media.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn auto_review_escalation_and_child_agent_waiting_permission_routing() {
    use xagy::app::state::{ActivityTab, AgentKind, AgentStatus, TrackedAgent};

    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    let child_id = "child-agent-42".to_string();
    app.tracked_agents.push(TrackedAgent {
        id: "agent-1".to_string(),
        name: "Code Auditor".to_string(),
        kind: AgentKind::Subagent,
        model: "gemini-4-neon".to_string(),
        task: "Check temp cleanup".to_string(),
        status: AgentStatus::Running,
        started_at: std::time::Instant::now(),
        duration_ms: None,
        conversation_id: Some(child_id.clone()),
    });

    app.handle_backend_event(BackendEvent::PermissionRequested(
        xagy::acp::protocol::PermissionRequest {
            rpc_id: json!("p-child-1"),
            session_id: child_id.clone(),
            tool_call: Some(ToolCallData {
                tool_call_id: "tc-child-1".to_string(),
                name: Some("run_shell".to_string()),
                title: Some("rm -rf /tmp/out".to_string()),
                kind: Some("execute".to_string()),
                raw_input: Some(json!({ "command": "rm -rf /tmp/out" })),
                meta: Some(json!({
                    "antigravity": {
                        "autoReview": {
                            "decision": "ask",
                            "reason": "Deletes files outside workspace",
                            "escalated": true
                        }
                    }
                })),
                ..Default::default()
            }),
            options: vec![xagy::acp::protocol::PermissionOption {
                option_id: "allow".to_string(),
                name: "Allow once".to_string(),
                kind: "allow_once".to_string(),
            }],
            meta: None,
        },
    ));

    assert_eq!(app.modal, ActiveModal::PermissionPrompt);
    assert_eq!(app.tracked_agents[0].status, AgentStatus::Waiting);
    app.set_activity_tab(ActivityTab::Agents);
    let screen = draw(&mut app);
    assert!(screen.contains("For Code Auditor (subagent)"));
    assert!(screen.contains("Auto-review escalated: Deletes files outside workspace"));
    assert!(screen.contains("waiting for approval"));

    // Answering the prompt returns the child agent to Running
    press(&mut app, &backend, KeyCode::Char('y')).await;
    assert_eq!(app.modal, ActiveModal::None);
    assert_eq!(app.tracked_agents[0].status, AgentStatus::Running);
}

#[tokio::test]
async fn usage_indicators_multiselect_live_preview_cancel_save_and_quota_edge_cases() {
    use xagy::app::agy_data::{QuotaBucket, QuotaGroup, UsageData};
    use xagy::app::tools::Tool;

    let dir = std::env::temp_dir().join(format!(
        "xagy_usage_ind_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");
    std::fs::write(&settings_path, "{}\n").unwrap();

    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.orch_settings_path = Some(settings_path.clone());
    app.context_used = 250_000;
    app.context_size = 1_000_000;
    app.usage_data = Some(UsageData {
        description: "Test Plan".to_string(),
        groups: vec![
            QuotaGroup {
                name: "Special Buckets".to_string(),
                description: "Mixed edge cases".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "b-counted".to_string(),
                        name: "Requests".to_string(),
                        description: String::new(),
                        window: "Daily".to_string(),
                        remaining_fraction: None,
                        remaining_amount: Some(42),
                        reset_time: String::new(),
                        disabled: false,
                    },
                    QuotaBucket {
                        id: "b-missing".to_string(),
                        name: "Unknown".to_string(),
                        description: String::new(),
                        window: "Weekly".to_string(),
                        remaining_fraction: None,
                        remaining_amount: None,
                        reset_time: String::new(),
                        disabled: false,
                    },
                ],
            },
            QuotaGroup {
                name: "Info Only Group".to_string(),
                description: "No quota buckets reported".to_string(),
                buckets: Vec::new(),
            },
        ],
    });

    // Open /settings -> Usage indicators
    command(&mut app, &backend, "/settings").await;
    let idx = app
        .panel
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .position(|r| r.id == "agy:usageIndicators")
        .unwrap();
    app.panel.as_mut().unwrap().selected = idx;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.panel.as_ref().unwrap().tool, Tool::MultiSetting);

    // Toggle "context" on: live preview shows ctx 25% on divider, window_title stays clean
    press(&mut app, &backend, KeyCode::Char(' ')).await;
    assert!(app.agy_settings.list_has("usageIndicators", "context"));
    let preview = draw(&mut app);
    assert!(preview.contains("ctx 25%"));
    assert!(!xagy::app::status::window_title(&app).contains("ctx "));

    // Toggle "quota" on too, then Esc cancels & rolls back both
    press(&mut app, &backend, KeyCode::Down).await;
    press(&mut app, &backend, KeyCode::Char(' ')).await;
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.agy_settings.list("usageIndicators").is_empty());
    assert_eq!(app.panel.as_ref().unwrap().tool, Tool::Settings);
    let after_cancel = draw(&mut app);
    assert!(!after_cancel.contains("ctx 25%"));

    // Re-open, toggle "context", press Enter to persist to disk
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.panel.as_ref().unwrap().tool, Tool::MultiSetting);
    press(&mut app, &backend, KeyCode::Char(' ')).await;
    press(&mut app, &backend, KeyCode::Enter).await;
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).unwrap()).unwrap();
    assert_eq!(saved["usageIndicators"], json!(["context"]));
    press(&mut app, &backend, KeyCode::Esc).await;

    // /usage renders counted, missing, and 0-bucket informational groups
    command(&mut app, &backend, "/usage").await;
    // Demo refresh_usage(0) replaces usage_data with mock data, so inject our edge-case payload now.
    app.usage_data = Some(UsageData {
        description: "Test Plan".to_string(),
        groups: vec![
            QuotaGroup {
                name: "Special Buckets".to_string(),
                description: "Mixed edge cases".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "b-counted".to_string(),
                        name: "Requests".to_string(),
                        description: String::new(),
                        window: "Daily".to_string(),
                        remaining_fraction: None,
                        remaining_amount: Some(42),
                        reset_time: String::new(),
                        disabled: false,
                    },
                    QuotaBucket {
                        id: "b-missing".to_string(),
                        name: "Unknown".to_string(),
                        description: String::new(),
                        window: "Weekly".to_string(),
                        remaining_fraction: None,
                        remaining_amount: None,
                        reset_time: String::new(),
                        disabled: false,
                    },
                ],
            },
            QuotaGroup {
                name: "Info Only Group".to_string(),
                description: "No quota buckets reported".to_string(),
                buckets: Vec::new(),
            },
        ],
    });
    let usage_screen = draw(&mut app);
    assert!(usage_screen.contains("42 remaining"));
    assert!(usage_screen.contains("Quota info unavailable"));
    assert!(usage_screen.contains("Info Only Group"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn diff_inspector_path_filters_content_search_and_vim_safe_typing() {
    use xagy::app::state::ChangedFileRecord;
    use xagy::diff::DiffDocument;

    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.config.ui.vim_mode = true;
    app.changed_files = vec![
        ChangedFileRecord {
            path: "src/main.rs".to_string(),
            additions: 1,
            deletions: 0,
            latest_diff: DiffDocument::from_texts("src/main.rs", "", "println!(\"hello\");\n"),
            tool_call_id: "1".to_string(),
        },
        ChangedFileRecord {
            path: "src/ui/mod.rs".to_string(),
            additions: 1,
            deletions: 0,
            latest_diff: DiffDocument::from_texts("src/ui/mod.rs", "", "println!(\"ui\");\n"),
            tool_call_id: "2".to_string(),
        },
        ChangedFileRecord {
            path: "tests/foo.rs".to_string(),
            additions: 1,
            deletions: 0,
            latest_diff: DiffDocument::from_texts("tests/foo.rs", "", "println!(\"t\");\n"),
            tool_call_id: "3".to_string(),
        },
    ];

    command(&mut app, &backend, "/diff").await;
    assert!(app.diff_inspector_open);
    assert_eq!(app.focus, Focus::DiffInspector);

    // Enter filter editing with `/` and type filter containing vim-special letters (`g`, `q`, `n`, `p`)
    press(&mut app, &backend, KeyCode::Char('/')).await;
    assert!(app.diff_filter_editing);
    for ch in "f:src/*.rs -f:*ui* println".chars() {
        press(&mut app, &backend, KeyCode::Char(ch)).await;
    }
    assert!(app.diff_filter_editing);
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.diff_filter_editing);
    assert_eq!(app.filtered_changed_file_indices(), vec![0]);
    let filtered = draw(&mut app);
    assert!(filtered.contains("1/3 files"));
    assert!(filtered.contains("src/main.rs"));

    // Filter matching 0 files renders empty-state message
    press(&mut app, &backend, KeyCode::Char('/')).await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
    )
    .await;
    for ch in "f:*.go".chars() {
        press(&mut app, &backend, KeyCode::Char(ch)).await;
    }
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(app.filtered_changed_file_indices().is_empty());
    let empty_screen = draw(&mut app);
    assert!(empty_screen.contains("No changed files match"));

    // First Esc clears filter; second Esc closes diff inspector
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.diff_filter.is_empty());
    assert!(app.diff_inspector_open);

    // Narrow to src/ (2 files) and verify n/p cycle only within filtered subset
    press(&mut app, &backend, KeyCode::Char('/')).await;
    for ch in "f:src/".chars() {
        press(&mut app, &backend, KeyCode::Char(ch)).await;
    }
    press(&mut app, &backend, KeyCode::Enter).await;
    assert_eq!(app.filtered_changed_file_indices(), vec![0, 1]);
    app.diff_selected_file = 0;
    press(&mut app, &backend, KeyCode::Char('n')).await;
    assert_eq!(app.diff_selected_file, 1);
    press(&mut app, &backend, KeyCode::Char('n')).await;
    assert_eq!(app.diff_selected_file, 0);
    press(&mut app, &backend, KeyCode::Char('p')).await;
    assert_eq!(app.diff_selected_file, 1);

    // Esc clears filter, then Esc closes
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(app.diff_inspector_open);
    press(&mut app, &backend, KeyCode::Esc).await;
    assert!(!app.diff_inspector_open);
}

#[tokio::test]
async fn agent_embed_renders_static_html_tables_and_interactive_widget_links_inline() {
    let dir = std::env::temp_dir().join(format!(
        "xagy_embed_tui_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.html");
    let chart = dir.join("chart.html");
    std::fs::write(
        &report,
        "<h1>Health</h1><table><tr><th>Metric</th><th>Value</th></tr><tr><td>CPU</td><td>14%</td></tr></table>",
    )
    .unwrap();
    std::fs::write(&chart, "<canvas></canvas><script>render()</script>").unwrap();

    let report_uri = xagy::app::tools::uri_of_path(&report.to_string_lossy());
    let chart_uri = xagy::app::tools::uri_of_path(&chart.to_string_lossy());
    let (mut app, _mock, _backend, _rx) = setup_mock_app().await;
    app.turns = vec![Turn::Assistant {
        thinking: String::new(),
        thinking_expanded: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        text: format!(
            "Here are the artifacts:\n\n\
             <agent-embed src=\"{report_uri}\" />\n\n\
             <agent-embed src=\"{chart_uri}\" title=\"Live Chart\" />\n\n\
             ```html\n<agent-embed src=\"{report_uri}\" />\n```"
        ),
        streaming: false,
        message_id: Some("embed-1".to_string()),
    }];

    let mut term = Terminal::new(TestBackend::new(140, 50)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let screen = buffer_to_string(&term);
    assert!(screen.contains("Metric"));
    assert!(screen.contains("Value"));
    assert!(screen.contains("CPU"));
    assert!(screen.contains("14%"));
    assert!(screen.contains("Interactive widget"));
    assert!(screen.contains("Live Chart"));
    assert!(screen.contains("chart.html"));
    assert!(!screen.contains("(file://"));
    assert!(app.link_rects.iter().any(|(url, _)| url == &chart_uri));
    assert!(screen.contains("<agent-embed"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn clicking_markdown_links_opens_files_with_line_copies_on_right_click_and_preserves_drag() {
    let dir = std::env::temp_dir().join(format!(
        "xagy-link-click-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sql = dir.join("0001_initial.sql");
    std::fs::write(&sql, "CREATE TABLE kits (id TEXT);\n").unwrap();
    let sql_uri = format!(
        "{}#L12-L20",
        xagy::app::tools::uri_of_path(&sql.to_string_lossy())
    );
    let missing_uri = xagy::app::tools::uri_of_path(&dir.join("missing.sql").to_string_lossy());

    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.cwd = dir.to_string_lossy().into_owned();
    app.turns = vec![Turn::Assistant {
        thinking: String::new(),
        thinking_expanded: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        text: format!(
            "- Schema: [0001_initial.sql]({sql_uri}), [missing.sql]({missing_uri}), [prev](conversation://sess-42)"
        ),
        streaming: false,
        message_id: Some("link-click-1".to_string()),
    }];

    let screen = draw(&mut app);
    assert!(screen.contains("0001_initial.sql"), "{screen}");
    assert!(
        !screen.contains("(file://"),
        "raw URI should be hidden:\n{screen}"
    );

    let (_, sql_rect) = app
        .link_rects
        .iter()
        .find(|(u, _)| u == &sql_uri)
        .cloned()
        .expect("sql link rect");
    let (_, missing_rect) = app
        .link_rects
        .iter()
        .find(|(u, _)| u == &missing_uri)
        .cloned()
        .expect("missing link rect");
    let (_, conv_rect) = app
        .link_rects
        .iter()
        .find(|(u, _)| u == "conversation://sess-42")
        .cloned()
        .expect("conversation link rect");

    // Hovering a link highlights its cells and shows the ↗ target preview bar.
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Moved,
            column: sql_rect.x + 1,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    assert_eq!(app.hovered_link.as_deref(), Some(sql_uri.as_str()));
    let mut hover_term = Terminal::new(TestBackend::new(120, 32)).unwrap();
    hover_term.draw(|f| ui::draw(f, &mut app)).unwrap();
    let hovered_cell = &hover_term.backend().buffer()[(sql_rect.x + 1, sql_rect.y)];
    assert!(
        hovered_cell
            .modifier
            .contains(ratatui::style::Modifier::BOLD)
    );
    assert!(
        hovered_cell
            .modifier
            .contains(ratatui::style::Modifier::UNDERLINED)
    );
    assert_ne!(hovered_cell.bg, ratatui::style::Color::Reset);
    let hover_screen = buffer_to_string(&hover_term);
    assert!(hover_screen.contains("↗"), "{hover_screen}");
    assert!(
        hover_screen.contains("0001_initial.sql:12"),
        "{hover_screen}"
    );

    // Moving the pointer off the link clears hover highlight and preview.
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Moved,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    assert_eq!(app.hovered_link, None);

    // Dragging across the link copies text and does NOT open the link.
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sql_rect.x,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: sql_rect.x + 3,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: sql_rect.x + 3,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    assert_eq!(app.job, None);
    assert_eq!(app.last_copied_text.as_deref(), Some("0001"));

    // Left-click (down + up at same cell) opens via OS default app (with headless line-12 fallback).
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sql_rect.x + 1,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: sql_rect.x + 1,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    let expected_path =
        xagy::app::tools::path_of_uri(&xagy::app::tools::uri_of_path(&sql.to_string_lossy()));
    assert_eq!(
        app.job,
        Some(Job::OpenExternal {
            target: expected_path.to_string_lossy().into_owned(),
            fallback_edit: Some((sql.clone(), Some(12))),
        })
    );
    app.job = None;

    // Custom link_opener ("nvim") routes file clicks to Job::OpenWith with line number.
    app.config.ui.link_opener = "nvim".to_string();
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sql_rect.x + 1,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: sql_rect.x + 1,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    assert_eq!(
        app.job,
        Some(Job::OpenWith {
            command: "nvim".to_string(),
            path: sql.clone(),
            line: Some(12),
        })
    );
    app.job = None;
    app.config.ui.link_opener = "system".to_string();

    // Right-click copies decoded path with line number.
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: sql_rect.x + 1,
            row: sql_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    let expected_path =
        xagy::app::tools::path_of_uri(&xagy::app::tools::uri_of_path(&sql.to_string_lossy()));
    assert_eq!(
        app.last_copied_text.as_deref(),
        Some(format!("{}:12", expected_path.display()).as_str())
    );

    // Missing file shows a toast instead of opening an editor.
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: missing_rect.x,
            row: missing_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: missing_rect.x,
            row: missing_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    assert_eq!(app.job, None);
    assert!(
        app.toast
            .as_ref()
            .is_some_and(|t| t.message.contains("File not found"))
    );

    // Clicking conversation:// queues opening that session.
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: conv_rect.x,
            row: conv_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: conv_rect.x,
            row: conv_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;
    assert_eq!(
        app.job,
        Some(Job::Open(xagy::app::send::Open::Session {
            id: "sess-42".to_string(),
            cwd: dir.to_string_lossy().into_owned(),
            title: "sess-42".to_string(),
        }))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn clicking_code_block_copy_header_copies_that_block() {
    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.turns = vec![Turn::Assistant {
        thinking: String::new(),
        thinking_expanded: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        text: "First:\n\n```bash\necho first\n```\n\nSecond:\n\n```bash\necho second\n```"
            .to_string(),
        streaming: false,
        message_id: Some("copy-click-1".to_string()),
    }];

    let _ = draw(&mut app);
    assert_eq!(app.code_copy_rects.len(), 2);
    let (first_idx, first_rect) = app.code_copy_rects[0];
    assert_eq!(first_idx, 1);

    handle_mouse_input(
        &mut app,
        &backend,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: first_rect.x,
            row: first_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    )
    .await;

    assert_eq!(
        app.toast.as_ref().map(|t| t.message.as_str()),
        Some("Copied bash code block #1 (1 lines)")
    );
}

#[tokio::test]
async fn diff_modes_per_turn_commit_tree_and_inline_comments() {
    let (mut app, mock, backend, _rx) = setup_mock_app().await;
    app.is_demo = true;
    app.changed_files.clear();
    app.turn_diffs.clear();
    let sid = app.session_id.clone().unwrap();
    app.prompt_count = 1;
    app.turns.push(Turn::User {
        prompt_index: 1,
        text: "First edit".to_string(),
        images: Vec::new(),
        media: Vec::new(),
    });
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid.clone(),
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "t1".into(),
            name: Some("edit_file".into()),
            title: Some("Edit a.rs".into()),
            kind: Some("edit".into()),
            status: Some("completed".into()),
            locations: vec![],
            content: vec![ToolContentBlock::Diff {
                path: "src/a.rs".into(),
                old_text: Some("fn a() { 1 }\n".into()),
                new_text: "fn a() { 2 }\n".into(),
            }],
            args: None,
            raw_input: None,
            raw_output: None,
            meta: None,
        }),
    });
    app.prompt_count = 2;
    app.turns.push(Turn::User {
        prompt_index: 2,
        text: "Second edit".to_string(),
        images: Vec::new(),
        media: Vec::new(),
    });
    app.handle_backend_event(BackendEvent::SessionUpdate {
        session_id: sid,
        update: SessionUpdate::ToolCall(ToolCallData {
            tool_call_id: "t2".into(),
            name: Some("edit_file".into()),
            title: Some("Edit b.rs".into()),
            kind: Some("edit".into()),
            status: Some("completed".into()),
            locations: vec![],
            content: vec![ToolContentBlock::Diff {
                path: "src/b.rs".into(),
                old_text: Some("fn b() { 1 }\n".into()),
                new_text: "fn b() { 3 }\n".into(),
            }],
            args: None,
            raw_input: None,
            raw_output: None,
            meta: None,
        }),
    });

    command(&mut app, &backend, "/diff").await;
    assert!(app.diff_inspector_open);
    let screen = draw(&mut app);
    assert!(screen.contains("[1] All (2)"), "{screen}");
    assert!(screen.contains("[2] Per Turn (2)"), "{screen}");

    // Switch to Per Turn and step back to Turn 1
    press(&mut app, &backend, KeyCode::Char('2')).await;
    let turn2 = draw(&mut app);
    assert!(turn2.contains("src/b.rs"), "{turn2}");
    press(&mut app, &backend, KeyCode::Char('[')).await;
    let turn1 = draw(&mut app);
    assert!(turn1.contains("src/a.rs"), "{turn1}");

    // Switch to Commit Tree (demo populates sample commit)
    press(&mut app, &backend, KeyCode::Char('3')).await;
    let commits = draw(&mut app);
    assert!(commits.contains("demo001"), "{commits}");
    assert!(commits.contains("src/demo.rs"), "{commits}");

    // Back to All Changes, add inline comment, render, and send with S
    press(&mut app, &backend, KeyCode::Char('1')).await;
    press(&mut app, &backend, KeyCode::Char('c')).await;
    assert!(app.diff_comment_editing);
    type_keys(&mut app, &backend, "rename this helper").await;
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.diff_comment_editing);
    assert_eq!(app.diff_comments.len(), 1);
    let with_comment = draw(&mut app);
    assert!(
        with_comment.contains("rename this helper"),
        "{with_comment}"
    );

    press(&mut app, &backend, KeyCode::Char('S')).await;
    assert!(!app.diff_inspector_open);
    assert!(app.diff_comments.is_empty());
    let sent = mock.last_prompt.lock().await.clone();
    assert!(
        sent.contains("Comments on diff:") && sent.contains("rename this helper"),
        "{sent}"
    );
}

#[tokio::test]
async fn permission_prompt_tab_amends_and_rejects_with_feedback() {
    let (mut app, mock, backend, _rx) = setup_mock_app().await;
    app.handle_backend_event(run_request("rm -rf dist"));
    app.request_guard.clear();
    assert_eq!(app.modal, ActiveModal::PermissionPrompt);

    press(&mut app, &backend, KeyCode::Tab).await;
    assert!(app.permission_amending);
    let amend_screen = draw(&mut app);
    assert!(
        amend_screen.contains("Amend / reject with feedback:"),
        "{amend_screen}"
    );

    type_keys(&mut app, &backend, "use cargo clean instead").await;
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
    )
    .await;
    type_keys(&mut app, &backend, "and keep target/doc").await;
    press(&mut app, &backend, KeyCode::Enter).await;

    assert_eq!(app.modal, ActiveModal::None);
    assert!(!app.permission_amending);
    assert!(app.permission_amend_text.is_empty());
    let sent = mock.last_prompt.lock().await.clone();
    assert!(
        sent.contains("Rejected tool call with feedback:")
            && sent.contains("use cargo clean instead\nand keep target/doc"),
        "{sent}"
    );
}

#[tokio::test]
async fn conversation_mentions_and_headless_session_filter() {
    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.session_list = vec![
        xagy::acp::protocol::SessionSummary {
            session_id: "sess-normal-123".into(),
            cwd: app.cwd.clone(),
            title: Some("Fix login race".into()),
            updated_at: Some("2026-12-24T10:00:00Z".into()),
            meta: None,
        },
        xagy::acp::protocol::SessionSummary {
            session_id: "sess-headless-999".into(),
            cwd: app.cwd.clone(),
            title: Some("Nightly CI print run".into()),
            updated_at: Some("2026-12-24T11:00:00Z".into()),
            meta: Some(json!({ "headless": true })),
        },
    ];

    // showHeadlessSessions defaults to true; setting false hides headless unless exact ID typed
    assert_eq!(app.filtered_sessions().len(), 2);
    app.agy_settings
        .values
        .insert("showHeadlessSessions".into(), json!(false));
    assert_eq!(app.filtered_sessions().len(), 1);
    assert_eq!(app.filtered_sessions()[0].session_id, "sess-normal-123");
    app.session_query = "sess-headless-999".into();
    assert_eq!(app.filtered_sessions().len(), 1);
    app.session_query.clear();

    // @conversation: autocomplete excludes headless runs and inserts @conversation:<id>
    type_keys(&mut app, &backend, "@conversation:login").await;
    assert!(app.composer.file_popup.active);
    let popup_screen = draw(&mut app);
    assert!(popup_screen.contains("@conversation"), "{popup_screen}");
    assert!(popup_screen.contains("Fix login race"), "{popup_screen}");
    assert!(
        !popup_screen.contains("Nightly CI print run"),
        "{popup_screen}"
    );

    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.composer.file_popup.active);
    assert_eq!(app.composer.text(), "@conversation:sess-normal-123 ");
}

#[tokio::test]
async fn ctrl_b_backgrounds_running_shell_without_breaking_cursor_left() {
    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    // With no running shell, Ctrl+B moves cursor left in composer
    type_keys(&mut app, &backend, "ab").await;
    assert_eq!(app.composer.col, 2);
    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .await;
    assert_eq!(app.composer.col, 1);

    // Start a running `!` shell task and background it with Ctrl+B
    app.composer.set_text("");
    app.shell_cwd = std::env::temp_dir().to_string_lossy().into_owned();
    #[cfg(windows)]
    let bg_cmd = "ping -n 15 127.0.0.1 >nul";
    #[cfg(not(windows))]
    let bg_cmd = "sleep 15";
    xagy::app::tools::tasks::start(&mut app, bg_cmd);
    assert_eq!(app.shells.len(), 1);
    assert!(!app.shells[0].backgrounded);
    let before = draw(&mut app);
    assert!(before.contains("Ctrl+B background"), "{before}");

    handle_key_event(
        &mut app,
        &backend,
        KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL),
    )
    .await;
    assert!(app.shells[0].backgrounded);
    let after = draw(&mut app);
    assert!(after.contains("backgrounded"), "{after}");

    xagy::app::tools::tasks::stop_all(&mut app);
}

#[tokio::test]
async fn context_modal_shows_per_category_breakdown() {
    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.context_size = 100_000;
    app.context_used = 12_500;
    app.total_input_tokens = 10_000;
    app.total_output_tokens = 2_500;
    app.turns.push(Turn::User {
        prompt_index: 1,
        text: "Explain the architecture in detail".repeat(20),
        images: Vec::new(),
        media: Vec::new(),
    });
    command(&mut app, &backend, "/context").await;
    assert_eq!(app.modal, ActiveModal::InfoModal);
    let screen = draw(&mut app);
    assert!(
        screen.contains("Estimated breakdown by category:"),
        "{screen}"
    );
    assert!(screen.contains("System, tools & skills"), "{screen}");
    assert!(screen.contains("User prompts & media"), "{screen}");
    assert!(screen.contains("Free space"), "{screen}");
}

#[tokio::test]
async fn interactive_mcp_and_plugin_hooks_review_panels() {
    let (mut app, backend, _rx) = setup_demo_app().await;
    // /mcp interactive toggle
    command(&mut app, &backend, "/mcp").await;
    assert_eq!(app.modal, ActiveModal::Panel);
    let mcp_screen = draw(&mut app);
    assert!(mcp_screen.contains("MCP servers"), "{mcp_screen}");
    assert!(mcp_screen.contains("filesystem"), "{mcp_screen}");
    assert!(app.tools.mcp_servers[0].is_enabled());
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.tools.mcp_servers[0].is_enabled());
    press(&mut app, &backend, KeyCode::Esc).await;

    // /plugins hooks review requires explicit 'y' (not Enter)
    command(&mut app, &backend, "/plugins").await;
    assert_eq!(app.modal, ActiveModal::Panel);
    let pl_screen = draw(&mut app);
    assert!(pl_screen.contains("code-guard@official"), "{pl_screen}");
    assert!(pl_screen.contains("needs review"), "{pl_screen}");
    press(&mut app, &backend, KeyCode::Enter).await;
    let review_screen = draw(&mut app);
    assert!(
        review_screen.contains("Review hooks before enable"),
        "{review_screen}"
    );
    assert!(
        review_screen.contains("PreToolUse: code-guard check"),
        "{review_screen}"
    );
    // Pressing Enter does NOT approve hooks
    press(&mut app, &backend, KeyCode::Enter).await;
    assert!(!app.tools.plugins[0].enabled);
    // Pressing 'y' approves and enables
    press(&mut app, &backend, KeyCode::Char('y')).await;
    assert!(app.tools.plugins[0].enabled);
    assert!(!app.tools.plugins[0].needs_review);
}

#[tokio::test]
async fn artifact_renders_mermaid_diagrams_and_toggles_raw() {
    let (mut app, mock, backend, _rx) = setup_mock_app().await;
    mock.api_answers.lock().await.insert(
        "GetArtifactSnapshots".into(),
        json!({
            "artifactSnapshots": [{
                "artifactAbsoluteUri": "file:///plan.md",
                "artifactName": "plan.md",
                "artifactMetadata": {
                    "summary": "Release flow",
                    "requestFeedback": true,
                    "userFacing": true,
                    "updatedAt": "2026-12-25T09:00:00Z"
                },
                "content": "# Plan\n\n```mermaid\nflowchart LR\n  A[Edit] --> B[Test]\n```\n"
            }]
        }),
    );

    command(&mut app, &backend, "/artifact").await;
    let rendered = draw(&mut app);
    assert!(rendered.contains("mermaid flowchart (LR)"), "{rendered}");
    assert!(rendered.contains("[ Edit ] ───▶ [ Test ]"), "{rendered}");

    // Toggle raw mermaid with 'm'
    press(&mut app, &backend, KeyCode::Char('m')).await;
    let raw = draw(&mut app);
    assert!(raw.contains("```mermaid"), "{raw}");
    assert!(raw.contains("A[Edit] --> B[Test]"), "{raw}");
}

#[tokio::test]
async fn remote_control_live_remote_agent_and_agy_args_schedule_open_agy_jobs() {
    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.is_demo = false;

    command(&mut app, &backend, "/remote-control live").await;
    assert_eq!(
        app.job,
        Some(Job::OpenAgy(vec!["--remote-control".to_string()]))
    );

    app.job = None;
    command(&mut app, &backend, "/remote-agent --project \"My App\"").await;
    assert_eq!(
        app.job,
        Some(Job::OpenAgy(vec![
            "--remote-agent".to_string(),
            "--project".to_string(),
            "My App".to_string(),
        ]))
    );

    app.job = None;
    command(&mut app, &backend, "/agy --hub --hub-port 5500").await;
    assert_eq!(
        app.job,
        Some(Job::OpenAgy(vec![
            "--hub".to_string(),
            "--hub-port".to_string(),
            "5500".to_string(),
        ]))
    );

    // Status item shows remote:<name> only when active.
    app.remote_control_active = false;
    assert_eq!(xagy::app::status::item(&app, "remote"), "");
    app.remote_control_active = true;
    app.remote_control_name = Some("devbox".to_string());
    assert_eq!(xagy::app::status::item(&app, "remote"), "remote:devbox");
}

#[tokio::test]
async fn heic_attachment_sends_as_image_block_without_decoding_errors() {
    let (mut app, mock, backend, _rx) = setup_mock_app().await;
    let dir = std::env::temp_dir().join(format!(
        "xagy_heic_tui_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let heic_path = dir.join("sample-photo.heic");
    std::fs::write(&heic_path, b"ftypheic-sample-payload").unwrap();

    command(
        &mut app,
        &backend,
        &format!("/attach {}", heic_path.display()),
    )
    .await;
    assert_eq!(app.composer.images.len(), 0);
    assert_eq!(app.composer.media.len(), 1);
    assert_eq!(app.composer.media[0].badge(), "HEIC");
    let chip_screen = draw(&mut app);
    assert!(
        chip_screen.contains("[HEIC sample-photo.heic"),
        "{chip_screen}"
    );

    // Submit media-only prompt and verify ACP receives PromptAttachment::Image with image/heic.
    press(&mut app, &backend, KeyCode::Enter).await;
    let sent = mock.last_sent_attachments.lock().await;
    assert_eq!(sent.len(), 1);
    assert!(matches!(
        &sent[0],
        xagy::acp::protocol::PromptAttachment::Image { mime_type, .. } if mime_type == "image/heic"
    ));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pairing_qr_lines_are_not_wrapped_inside_info_modal() {
    let (mut app, _mock, _backend, _rx) = setup_mock_app().await;
    let qr_line = format!("  {}  {}", "█".repeat(45), "▀".repeat(45));
    app.open_info(
        "Remote Control pairing",
        vec![
            qr_line.clone(),
            "https://antigravity.google.com/r/abc".to_string(),
        ],
    );
    let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
    term.draw(|f| ui::draw(f, &mut app)).unwrap();
    // Should preserve exact line count (2 lines, not wrapped into 3+).
    assert_eq!(app.info_modal_rows, 2);
}

#[tokio::test]
async fn prompt_finished_updates_unseen_error_and_done_preview_for_osc7501() {
    let (mut app, _mock, backend, _rx) = setup_mock_app().await;
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: "demo-session-001".to_string(),
        result: Err("rate limited".to_string()),
    });
    assert_eq!(app.unseen_turn_error.as_deref(), Some("rate limited"));
    assert_eq!(app.last_done_preview, None);

    // Next keypress clears unseen error and done preview.
    press(&mut app, &backend, KeyCode::Right).await;
    assert_eq!(app.unseen_turn_error, None);
    assert_eq!(app.last_done_preview, None);

    // Silent second turn must NOT leak the first turn's assistant reply.
    app.begin_prompt();
    app.turns.push(Turn::Assistant {
        text: "Earlier turn answer".to_string(),
        thinking: String::new(),
        thinking_expanded: false,
        streaming: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        message_id: None,
    });
    app.turns.push(Turn::User {
        prompt_index: 2,
        text: "Silent turn".to_string(),
        images: Vec::new(),
        media: Vec::new(),
    });
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: "demo-session-001".to_string(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: None,
            meta: None,
        }),
    });
    assert_eq!(app.last_done_preview.as_deref(), Some("Task complete"));

    // Unexpected disconnect sets unseen_turn_error and clears stale done preview.
    app.handle_backend_event(BackendEvent::Disconnected("agy stopped".to_string()));
    assert_eq!(app.unseen_turn_error.as_deref(), Some("agy stopped"));
    assert_eq!(app.last_done_preview, None);

    // Cancelled turn leaves both cleared (idle).
    app.begin_prompt();
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: "demo-session-001".to_string(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("cancelled".to_string()),
            usage: None,
            meta: None,
        }),
    });
    assert_eq!(app.unseen_turn_error, None);
    assert_eq!(app.last_done_preview, None);

    // Successful turn records a clean single-line preview.
    app.begin_prompt();
    app.turns.push(Turn::Assistant {
        text: "All tests passed.\n\n- details".to_string(),
        thinking: String::new(),
        thinking_expanded: false,
        streaming: false,
        thinking_started_at: None,
        thinking_duration_ms: 0,
        message_id: None,
    });
    app.handle_backend_event(BackendEvent::PromptFinished {
        session_id: "demo-session-001".to_string(),
        result: Ok(xagy::acp::protocol::PromptResult {
            stop_reason: Some("end_turn".to_string()),
            usage: None,
            meta: None,
        }),
    });
    assert_eq!(app.last_done_preview.as_deref(), Some("All tests passed."));
}
