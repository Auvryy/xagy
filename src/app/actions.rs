use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::acp::AcpBackend;
use crate::app::commands::{self, split_command};
use crate::app::editing;
use crate::app::models::{
    ModelChoice, ModelPickerFocus, clear_agy_orchestrator_role_to, load_last_model_from,
    load_session_model_from, resolve_orchestrator_model_id, save_agy_orchestrator_settings_to,
    save_session_model_to,
};
use crate::app::run_command;
use crate::app::send::{Open, Prompt, job_or_ask, open_or_ask, send_or_hold};
use crate::app::session_list::{load_favorites, unix_seconds};
use crate::app::state::{
    ActiveModal, ActivityTab, AppState, DiffComment, DiffMode, Focus, Job, PopupState, SidebarTab,
    TextSelection, ThemeCategory, ThemePickerPane,
};
use crate::app::tools::{keybindings, rename, settings, voice};
use crate::app::vim::{self, VimAction, VimMode};
use crate::app::{delete_sessions, keymap, panel, requests};
use crate::config::{BackgroundPreset, BackgroundSpec, parse_background_spec};
use crate::ui::clipboard::{
    copy_to_clipboard, read_clipboard_heic_mime, read_clipboard_heic_path, read_clipboard_image,
    read_clipboard_media, read_clipboard_text,
};
use crate::ui::composer::move_row;
use crate::ui::layout::SIDEBAR_MIN_WIDTH;

const ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);

/// Columns at the start of a row in the session list where a click sets the star.
pub const SESSION_STAR_COLS: u16 = 4;

/// Mouse entry point for the event loop: clicking a popup row also accepts it.
pub async fn handle_mouse_input(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    mouse: MouseEvent,
) {
    handle_mouse_event(app, mouse);
    if let Some(key) = app.clicked_key.take() {
        handle_key_event(app, backend, key).await;
    }
}

/// Vim spellings of keys that the rest of the app already understands.
fn translate_vim_key(app: &AppState, key: KeyEvent) -> KeyEvent {
    if !app.config.ui.vim_mode || key.modifiers != KeyModifiers::CONTROL {
        return key;
    }
    let popup_open = app.modal == ActiveModal::None
        && app.focus == Focus::Composer
        && (app.composer.cmd_popup.active || app.composer.file_popup.active);
    let filter_list = matches!(
        app.modal,
        ActiveModal::SessionSwitcher | ActiveModal::ModelPicker
    );
    let code = match key.code {
        KeyCode::Char('[') => KeyCode::Esc,
        KeyCode::Char('n') if popup_open => KeyCode::Down,
        KeyCode::Char('p') if popup_open => KeyCode::Up,
        KeyCode::Char('j') if popup_open || filter_list => KeyCode::Down,
        KeyCode::Char('k') if popup_open || filter_list => KeyCode::Up,
        _ => return key,
    };
    KeyEvent::new(code, KeyModifiers::NONE)
}

pub async fn handle_key_event(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    if app.key_capture.is_some() {
        keybindings::capture(app, key);
        return;
    }
    let Some(key) = keymap::translate(&app.config.keys, key) else {
        return;
    };
    let key = translate_vim_key(app, key);
    if !matches!(key.code, KeyCode::Modifier(_) | KeyCode::Null) {
        app.unseen_turn_error = None;
        app.last_done_preview = None;
    }
    let esc_armed = app.esc_armed();
    app.esc_armed_at = None;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // 1. Requests from agy have highest priority
    if matches!(
        app.modal,
        ActiveModal::PermissionPrompt | ActiveModal::Question
    ) {
        requests::handle_key(app, backend, key).await;
        return;
    }
    let typed = app.modal == ActiveModal::None && app.focus == Focus::Composer;
    app.request_guard.last_key = Some((std::time::Instant::now(), typed));

    // Its preview ends only when it is closed, so nothing else may open on top
    if app.modal == ActiveModal::ThemePicker && !(ctrl && key.code == KeyCode::Char('c')) {
        handle_theme_picker_key(app, key);
        return;
    }

    // While agy is still starting up, only allow Ctrl+C (to quit) and block typing/commands.
    if app.connecting {
        if ctrl && key.code == KeyCode::Char('c') {
            stop_or_quit(app, backend).await;
        } else if !matches!(key.code, KeyCode::Modifier(_) | KeyCode::Null) {
            app.set_toast("Loading agy… please wait");
        }
        return;
    }

    // 2. Global shortcuts (available regardless of focus)
    if ctrl {
        match key.code {
            KeyCode::Char('c') => {
                stop_or_quit(app, backend).await;
                return;
            }
            KeyCode::Char('p') => {
                open_session_switcher(app, backend, "").await;
                return;
            }
            KeyCode::Char('y') => {
                copy_code_block(app);
                return;
            }
            KeyCode::Char('t') => {
                app.show_thinking();
                app.toggle_latest_thinking();
                return;
            }
            KeyCode::Char('v' | 'V') => {
                if shift || (app.diff_inspector_open && app.diff_filter_editing) {
                    paste_text_from_clipboard(app);
                } else if app.modal == ActiveModal::None {
                    paste_image_from_clipboard(app);
                }
                return;
            }
            KeyCode::Char('g') => {
                app.toggle_glass();
                return;
            }
            KeyCode::Char('b') if app.modal == ActiveModal::None => {
                if let Some(cmd) = crate::app::tools::tasks::background_latest(app) {
                    app.set_toast(format!("Backgrounded `{cmd}` · /tasks to view or stop"));
                    return;
                }
            }
            _ => {}
        }
    }

    if alt {
        match key.code {
            KeyCode::Char(n @ ('1' | '2')) if app.modal == ActiveModal::None => {
                if n == '1' {
                    app.toggle_thinking_panel();
                } else {
                    app.toggle_activity_panel();
                }
                if app.sidebar_open
                    && app.main_pane_rect.width < SIDEBAR_MIN_WIDTH
                    && app.sidebar_rect.is_none()
                {
                    app.set_toast("Widen the terminal to see the side panels");
                }
                return;
            }
            KeyCode::Char('[') => {
                jump_prompt(app, false);
                return;
            }
            KeyCode::Char(']') => {
                jump_prompt(app, true);
                return;
            }
            KeyCode::Char('v') => {
                voice::toggle(app, backend).await;
                return;
            }
            KeyCode::Char('m') => {
                app.open_model_picker("");
                return;
            }
            KeyCode::Char('e') if app.modal == ActiveModal::None => {
                app.job = Some(Job::EditPrompt);
                return;
            }
            KeyCode::Char('u') => {
                open_usage_modal(app);
                return;
            }
            KeyCode::Char('s') => {
                settings::open(app);
                return;
            }
            KeyCode::Char('t') => {
                app.open_theme_picker();
                return;
            }
            KeyCode::Char('p') => {
                if app.modal == ActiveModal::ImagePreview {
                    app.modal = ActiveModal::None;
                    app.preview_chat_image = None;
                } else if !app.composer.images.is_empty() {
                    app.preview_chat_image = None;
                    app.image_preview_idx = app.composer.images.len() - 1;
                    app.modal = ActiveModal::ImagePreview;
                } else {
                    app.set_toast("No attached images to preview");
                }
                return;
            }
            KeyCode::Char('x' | 'X') => {
                if shift {
                    let had_images = !app.composer.images.is_empty();
                    let had_media = !app.composer.media.is_empty();
                    if had_images {
                        app.composer.images.clear();
                        app.sync_draft_images();
                    }
                    if had_media {
                        app.composer.media.clear();
                    }
                    match (had_images, had_media) {
                        (true, true) => app.set_toast("Cleared all attached files"),
                        (true, false) => app.set_toast("Cleared all attached images"),
                        (false, true) => app.set_toast("Cleared all attached media"),
                        (false, false) => {}
                    }
                    if app.modal == ActiveModal::ImagePreview && app.preview_chat_image.is_none() {
                        app.modal = ActiveModal::None;
                    }
                } else if app.modal == ActiveModal::ImagePreview {
                    remove_previewed_image(app);
                } else if let Some(img) = app.composer.images.pop() {
                    app.sync_draft_images();
                    app.set_toast(format!("Removed Img #{}", img.id));
                } else if let Some(m) = app.composer.media.pop() {
                    app.set_toast(format!("Removed {} {}", m.badge(), m.name));
                }
                return;
            }
            _ => {}
        }
    }

    // 3. Other active modals
    match app.modal {
        ActiveModal::SessionSwitcher => {
            handle_session_switcher_key(app, backend, key).await;
            return;
        }
        ActiveModal::ModelPicker => {
            handle_model_picker_key(app, backend, key).await;
            return;
        }
        ActiveModal::ModePicker => {
            handle_mode_picker_key(app, backend, key).await;
            return;
        }
        ActiveModal::Help => {
            match key.code {
                KeyCode::Esc | KeyCode::Char('?' | 'q') => app.modal = ActiveModal::None,
                // The renderer clamps the scroll to the content
                KeyCode::Down | KeyCode::Char('j') => app.help_scroll += 1,
                KeyCode::Up | KeyCode::Char('k') => {
                    app.help_scroll = app.help_scroll.saturating_sub(1);
                }
                KeyCode::PageDown | KeyCode::Char(' ') => app.help_scroll += 12,
                KeyCode::PageUp => app.help_scroll = app.help_scroll.saturating_sub(12),
                KeyCode::Home | KeyCode::Char('g') => app.help_scroll = 0,
                KeyCode::End | KeyCode::Char('G') => app.help_scroll = usize::MAX / 2,
                _ => {}
            }
            return;
        }
        ActiveModal::ImagePreview => {
            handle_image_preview_key(app, key);
            return;
        }
        ActiveModal::UsageModal => {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => app.modal = ActiveModal::None,
                KeyCode::Char('r') => app.refresh_usage(0),
                KeyCode::Down | KeyCode::Char('j') => {
                    app.usage_scroll = app.usage_scroll.saturating_add(1).min(app.usage_max_scroll);
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    app.usage_scroll = app.usage_scroll.saturating_sub(1);
                }
                KeyCode::PageDown | KeyCode::Char(' ') => {
                    app.usage_scroll = app.usage_scroll.saturating_add(8).min(app.usage_max_scroll);
                }
                KeyCode::PageUp => {
                    app.usage_scroll = app.usage_scroll.saturating_sub(8);
                }
                KeyCode::Home | KeyCode::Char('g') => app.usage_scroll = 0,
                KeyCode::End | KeyCode::Char('G') => app.usage_scroll = app.usage_max_scroll,
                _ => {}
            }
            return;
        }
        ActiveModal::InfoModal => {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => app.modal = ActiveModal::None,
                KeyCode::Down | KeyCode::Char('j') => {
                    app.info_modal_scroll = app
                        .info_modal_scroll
                        .saturating_add(1)
                        .min(app.info_modal_rows.saturating_sub(1));
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    app.info_modal_scroll = app.info_modal_scroll.saturating_sub(1);
                }
                KeyCode::PageDown => {
                    app.info_modal_scroll = app
                        .info_modal_scroll
                        .saturating_add(12)
                        .min(app.info_modal_rows.saturating_sub(1));
                }
                KeyCode::PageUp => {
                    app.info_modal_scroll = app.info_modal_scroll.saturating_sub(12);
                }
                _ => {}
            }
            return;
        }
        ActiveModal::Panel => {
            panel::handle_key(app, backend, key).await;
            return;
        }
        ActiveModal::DeleteSessions => {
            delete_sessions::handle_key(app, backend, key).await;
            return;
        }
        ActiveModal::Confirm => {
            handle_confirm_key(app, backend, key).await;
            return;
        }
        ActiveModal::PermissionPrompt
        | ActiveModal::Question
        | ActiveModal::ThemePicker
        | ActiveModal::None => {}
    }

    if app.diff_inspector_open && app.diff_comment_editing {
        handle_diff_comment_key(app, key);
        return;
    }

    if app.diff_inspector_open && app.diff_filter_editing {
        handle_diff_filter_key(app, key);
        return;
    }

    // While the chat is scrolled up, Esc goes back to the bottom first
    if key.code == KeyCode::Esc
        && app.scrolled_up()
        && !app.composer.file_popup.active
        && !app.composer.cmd_popup.active
    {
        app.jump_to_bottom();
        if app.config.ui.vim_mode
            && app.focus == Focus::Composer
            && app.composer.vim.mode != VimMode::Normal
        {
            // Esc still leaves INSERT and VISUAL
            handle_composer_key(app, backend, key, ctrl, alt, shift).await;
        }
        return;
    }

    // Esc interrupts agy while it works: once normally, twice in vim mode, where the first
    // press keeps its usual meaning. Open menus and the diff view close first.
    if key.code == KeyCode::Esc
        && app.streaming
        && !app.cancelling
        && app.focus != Focus::DiffInspector
        && !app.composer.file_popup.active
        && !app.composer.cmd_popup.active
    {
        if !app.config.ui.vim_mode || esc_armed {
            interrupt(app, backend).await;
            app.focus = Focus::Composer;
            return;
        }
        app.esc_armed_at = Some(std::time::Instant::now());
    }

    // Shift+Tab cycles agent permission modes anywhere when no modal is open
    if key.code == KeyCode::BackTab {
        cycle_agent_mode(app, backend).await;
        return;
    }

    // The diff covers the chat
    if app.diff_inspector_open && app.focus == Focus::Conversation {
        app.focus = Focus::DiffInspector;
    }
    if app.focus != Focus::Composer && handle_vim_view_key(app, key) {
        return;
    }

    // 4. Diff Inspector focus
    if app.diff_inspector_open && app.focus == Focus::DiffInspector {
        match key.code {
            KeyCode::Char('/') => {
                app.diff_filter_editing = true;
            }
            KeyCode::Char('1') => {
                app.diff_mode = DiffMode::AllChanges;
                app.diff_selected_file = 0;
                app.diff_scroll = 0;
            }
            KeyCode::Char('2') => {
                app.diff_mode = DiffMode::PerTurn;
                if !app.turn_diffs.is_empty() && app.diff_selected_turn >= app.turn_diffs.len() {
                    app.diff_selected_turn = app.turn_diffs.len() - 1;
                }
                app.diff_selected_file = 0;
                app.diff_scroll = 0;
            }
            KeyCode::Char('3') => {
                app.diff_mode = DiffMode::CommitTree;
                app.diff_selected_file = 0;
                app.diff_scroll = 0;
                if app.diff_commits.is_empty() {
                    app.load_commit_tree();
                }
            }
            KeyCode::Char('m') => {
                app.diff_mode = app.diff_mode.next();
                app.diff_selected_file = 0;
                app.diff_scroll = 0;
                if app.diff_mode == DiffMode::CommitTree && app.diff_commits.is_empty() {
                    app.load_commit_tree();
                }
                app.set_toast(format!("Diff mode: {}", app.diff_mode.label()));
            }
            KeyCode::Char('[') => match app.diff_mode {
                DiffMode::PerTurn if !app.turn_diffs.is_empty() => {
                    app.diff_selected_turn =
                        (app.diff_selected_turn + app.turn_diffs.len() - 1) % app.turn_diffs.len();
                    app.diff_selected_file = 0;
                    app.diff_scroll = 0;
                }
                DiffMode::CommitTree if !app.diff_commits.is_empty() => {
                    app.diff_selected_commit = (app.diff_selected_commit + app.diff_commits.len()
                        - 1)
                        % app.diff_commits.len();
                    app.diff_selected_file = 0;
                    app.diff_scroll = 0;
                }
                _ => {}
            },
            KeyCode::Char(']') => match app.diff_mode {
                DiffMode::PerTurn if !app.turn_diffs.is_empty() => {
                    app.diff_selected_turn = (app.diff_selected_turn + 1) % app.turn_diffs.len();
                    app.diff_selected_file = 0;
                    app.diff_scroll = 0;
                }
                DiffMode::CommitTree if !app.diff_commits.is_empty() => {
                    app.diff_selected_commit =
                        (app.diff_selected_commit + 1) % app.diff_commits.len();
                    app.diff_selected_file = 0;
                    app.diff_scroll = 0;
                }
                _ => {}
            },
            KeyCode::Char('c') => {
                let matched = app.filtered_changed_file_indices();
                if let Some(file) = (!matched.is_empty())
                    .then(|| app.active_diff_files().get(app.diff_selected_file))
                    .flatten()
                {
                    let doc = &file.latest_diff;
                    let line = doc
                        .unified
                        .get(app.diff_scroll)
                        .or_else(|| doc.unified.first());
                    let (line_ref, line_text) = match line {
                        Some(l) => {
                            let lr = l
                                .new_line
                                .map(|n| format!("L{n}"))
                                .or_else(|| l.old_line.map(|n| format!("old L{n}")))
                                .unwrap_or_else(|| "file".to_string());
                            (lr, l.text.clone())
                        }
                        None => ("file".to_string(), String::new()),
                    };
                    app.diff_comment_target = Some((doc.path.clone(), line_ref, line_text));
                    app.diff_comment_draft.clear();
                    app.diff_comment_editing = true;
                }
            }
            KeyCode::Char('S') => {
                if app.diff_comments.is_empty() {
                    app.set_toast("Write a comment first with c");
                } else {
                    let comments = std::mem::take(&mut app.diff_comments);
                    let mut out = String::from("Comments on diff:\n");
                    for c in &comments {
                        out.push_str(&format!("\nFile: {} ({})\n", c.path, c.line_ref));
                        if !c.line_text.is_empty() {
                            out.push_str(&format!(">{}\n", c.line_text));
                        }
                        out.push_str(&format!("Comment: {:?}\n", c.text));
                    }
                    app.diff_inspector_open = false;
                    app.diff_filter_editing = false;
                    app.diff_comment_editing = false;
                    app.focus = Focus::Composer;
                    send_or_hold(app, backend, out.trim_end().to_string().into()).await;
                }
            }
            KeyCode::Esc => {
                if !app.diff_filter.is_empty() {
                    app.diff_filter.clear();
                    app.diff_scroll = 0;
                } else {
                    app.diff_inspector_open = false;
                    app.focus = if app.sidebar_rect.is_some() && app.show_inspector {
                        Focus::Sidebar
                    } else {
                        Focus::Conversation
                    };
                }
            }
            KeyCode::Char('q' | 'd') => {
                app.diff_filter_editing = false;
                app.diff_inspector_open = false;
                app.focus = if app.sidebar_rect.is_some() && app.show_inspector {
                    Focus::Sidebar
                } else {
                    Focus::Conversation
                };
            }
            KeyCode::Char('i') => {
                app.focus = Focus::Composer;
                app.composer.vim.mode = VimMode::Insert;
            }
            KeyCode::Char('?') => open_help(app),
            KeyCode::Tab => app.toggle_sidebar(),
            KeyCode::Char('s') => {
                app.diff_style = app.diff_style.toggle();
                app.diff_scroll = 0;
                app.set_toast(format!("Diff view: {}", app.diff_style.label()));
            }
            KeyCode::Char('j') | KeyCode::Down => {
                app.diff_scroll = scroll_by(app.diff_scroll, 1, app.diff_max_scroll);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                app.diff_scroll = scroll_by(app.diff_scroll, -1, app.diff_max_scroll);
            }
            KeyCode::Char('n') => {
                let matched = app.filtered_changed_file_indices();
                if !matched.is_empty() {
                    let pos = matched
                        .iter()
                        .position(|&i| i == app.diff_selected_file)
                        .unwrap_or(0);
                    app.diff_selected_file = matched[(pos + 1) % matched.len()];
                    app.diff_scroll = 0;
                }
            }
            KeyCode::Char('p' | 'N') => {
                let matched = app.filtered_changed_file_indices();
                if !matched.is_empty() {
                    let pos = matched
                        .iter()
                        .position(|&i| i == app.diff_selected_file)
                        .unwrap_or(0);
                    app.diff_selected_file = matched[(pos + matched.len() - 1) % matched.len()];
                    app.diff_scroll = 0;
                }
            }
            _ => {}
        }
        return;
    }

    // 5. Composer focus
    if app.focus == Focus::Composer {
        handle_composer_key(app, backend, key, ctrl, alt, shift).await;
        return;
    }

    // 6. Conversation & Sidebar navigation focus
    match key.code {
        KeyCode::Tab => {
            app.toggle_sidebar();
        }
        KeyCode::Char('i') => {
            app.focus = Focus::Composer;
            app.composer.vim.mode = VimMode::Insert;
        }
        KeyCode::Char('?') => {
            open_help(app);
        }
        KeyCode::Char('t') => {
            app.show_thinking();
            app.toggle_latest_thinking();
        }
        KeyCode::Char('1') if app.focus == Focus::Sidebar => {
            app.set_sidebar_tab(SidebarTab::Thinking);
        }
        KeyCode::Char('2') if app.focus == Focus::Sidebar => {
            app.set_sidebar_tab(SidebarTab::Tools);
            app.sidebar_selected = 0;
        }
        KeyCode::Char('3') if app.focus == Focus::Sidebar => {
            app.set_sidebar_tab(SidebarTab::Files);
            app.sidebar_selected = 0;
        }
        KeyCode::Char('a') if app.focus == Focus::Sidebar => {
            app.show_activity = true;
            let next = match app.activity_tab {
                ActivityTab::Activity => ActivityTab::Agents,
                ActivityTab::Agents => ActivityTab::Activity,
            };
            app.set_activity_tab(next);
        }
        KeyCode::Char('m') => {
            app.open_model_picker("");
        }
        KeyCode::Char('u') => {
            open_usage_modal(app);
        }
        KeyCode::Char('[') => {
            jump_prompt(app, false);
        }
        KeyCode::Char(']') => {
            jump_prompt(app, true);
        }
        KeyCode::Char('d') | KeyCode::Enter => open_diff_inspector(app),
        KeyCode::Char('j') | KeyCode::Down => move_view(app, 1),
        KeyCode::Char('k') | KeyCode::Up => move_view(app, -1),
        KeyCode::Char('g') => {
            app.toggle_glass();
        }
        KeyCode::Right | KeyCode::Char('l') if app.focus == Focus::Sidebar => {
            let next = match app.sidebar_tab {
                SidebarTab::Thinking => SidebarTab::Tools,
                SidebarTab::Tools => SidebarTab::Files,
                SidebarTab::Files => SidebarTab::Thinking,
            };
            app.set_sidebar_tab(next);
            app.sidebar_selected = 0;
            app.sidebar_scroll = 0;
        }
        KeyCode::Left | KeyCode::Char('h') if app.focus == Focus::Sidebar => {
            app.focus = Focus::Conversation;
        }
        KeyCode::Right | KeyCode::Char('l')
            if app.focus == Focus::Conversation
                && app.sidebar_rect.is_some()
                && app.show_inspector =>
        {
            app.focus = Focus::Sidebar;
        }
        KeyCode::Esc => {
            app.focus = Focus::Composer;
        }
        _ => {}
    }
}

/// Ctrl+C: stop what runs, else empty the prompt, else quit the second time.
async fn stop_or_quit(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let armed = app
        .quit_armed_at
        .take()
        .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2));
    if app.streaming {
        interrupt(app, backend).await;
    } else if armed {
        app.should_quit = true;
    } else if app.modal == ActiveModal::None && app.composer.has_text() {
        vim::checkpoint(&mut app.composer, None);
        app.composer.set_text("");
        app.composer.cmd_popup.active = false;
        app.composer.file_popup.active = false;
        app.quit_armed_at = Some(std::time::Instant::now());
        app.set_toast(if app.config.ui.vim_mode {
            "Emptied · u brings it back · Ctrl+C again quits"
        } else {
            "Emptied · Ctrl+Z brings it back · Ctrl+C again quits"
        });
    } else {
        app.quit_armed_at = Some(std::time::Instant::now());
        app.set_toast(
            match app.shells.iter().filter(|t| t.took.is_none()).count() {
                0 => "Press Ctrl+C again to quit",
                _ => "Press Ctrl+C again to quit and stop your commands · /tasks stops one",
            },
        );
    }
}

pub async fn interrupt(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(sid) = app.session_id.clone() else {
        return;
    };
    let waiting = app.drop_requests(Some(&sid));
    requests::decline(backend, waiting).await;
    match backend.cancel(&sid).await {
        Ok(()) => app.cancelling = true,
        Err(e) => app.set_toast(format!("Interrupt failed: {e}")),
    }
}

pub(super) fn open_help(app: &mut AppState) {
    app.help_scroll = 0;
    app.modal = ActiveModal::Help;
}

fn scroll_by(pos: usize, delta: isize, max: usize) -> usize {
    pos.saturating_add_signed(delta).min(max)
}

/// A page, with a few lines that stay in view.
fn page_rows(app: &AppState) -> isize {
    app.main_pane_rect.height.saturating_sub(2).max(1) as isize
}

fn scroll_conversation(app: &mut AppState, delta: isize) {
    app.conv_scroll = scroll_by(app.conv_scroll, delta, app.conv_max_scroll);
    app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
}

fn scroll_thinking(app: &mut AppState, delta: isize) {
    app.thinking_scroll = scroll_by(app.thinking_scroll, delta, app.thinking_max_scroll);
    app.thinking_follow_tail = app.thinking_scroll >= app.thinking_max_scroll;
}

/// Scroll what has the focus, or move its selection.
fn move_view(app: &mut AppState, delta: isize) {
    match app.focus {
        Focus::DiffInspector => {
            app.diff_scroll = scroll_by(app.diff_scroll, delta, app.diff_max_scroll);
        }
        Focus::Sidebar if app.sidebar_tab == SidebarTab::Thinking => {
            scroll_thinking(app, delta);
        }
        Focus::Sidebar => {
            let total = if app.sidebar_tab == SidebarTab::Tools {
                app.tool_calls.len()
            } else {
                app.changed_files.len()
            };
            app.sidebar_selected = scroll_by(app.sidebar_selected, delta, total.saturating_sub(1));
        }
        _ => scroll_conversation(app, delta),
    }
}

/// Ctrl+D/U, Ctrl+F/B, PageUp and PageDown while reading the chat, sidebar or a diff, and `gg`
/// in vim mode.
fn handle_vim_view_key(app: &mut AppState, key: KeyEvent) -> bool {
    let had_g = std::mem::take(&mut app.composer.vim.view_g);
    let page = page_rows(app);
    let delta = if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('d') => page / 2,
            KeyCode::Char('u') => -(page / 2),
            KeyCode::Char('f') => page,
            KeyCode::Char('b') => -page,
            _ => return false,
        }
    } else {
        match key.code {
            KeyCode::PageDown => page,
            KeyCode::PageUp => -page,
            KeyCode::Home => isize::MIN,
            KeyCode::End => isize::MAX,
            KeyCode::Char('g') if key.modifiers.is_empty() && app.config.ui.vim_mode => {
                if !had_g {
                    app.composer.vim.view_g = true;
                    return true;
                }
                isize::MIN
            }
            KeyCode::Char('G') => isize::MAX,
            _ => return false,
        }
    };

    move_view(app, delta);
    true
}

/// Handle a normal/visual mode key in the prompt. Returns false if the regular binding applies.
async fn handle_vim_composer_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
) -> bool {
    match vim::handle_key(&mut app.composer, key) {
        VimAction::None => {}
        VimAction::Unhandled => return false,
        VimAction::Submit => submit_composer(app, backend).await,
        VimAction::LeaveComposer => app.focus = Focus::Conversation,
        VimAction::Help => open_help(app),
        VimAction::ScrollHalfPage { down } => {
            let half = (app.main_pane_rect.height / 2).max(1) as isize;
            scroll_conversation(app, if down { half } else { -half });
        }
        VimAction::OpenCommandMenu => {
            app.composer.vim.mode = VimMode::Insert;
            app.composer.vim.drop_recording();
            app.composer.insert_char('/');
            open_command_popup(app);
        }
        VimAction::HistoryPrev => {
            // Never replace a draft the user is still writing
            let c = &mut app.composer;
            if !c.history.is_empty() && (c.history_idx.is_some() || !c.has_text()) {
                let idx = c.history_idx.unwrap_or(c.history.len()).saturating_sub(1);
                c.history_idx = Some(idx);
                let text = c.history[idx].clone();
                vim::replace_all(c, &text);
            }
        }
        VimAction::HistoryNext => {
            let c = &mut app.composer;
            if let Some(idx) = c.history_idx {
                let next = (idx + 1 < c.history.len()).then_some(idx + 1);
                c.history_idx = next;
                let text = next.map_or(String::new(), |i| c.history[i].clone());
                vim::replace_all(c, &text);
            }
        }
    }
    true
}

fn open_command_popup(app: &mut AppState) {
    app.composer.cmd_popup = PopupState {
        active: true,
        ..Default::default()
    };
    app.composer.file_popup.active = false;
}

async fn handle_composer_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
    ctrl: bool,
    alt: bool,
    shift: bool,
) {
    // Handle @file or /command popup navigation first
    if app.composer.file_popup.active {
        let matches = app.filtered_popup_mentions();
        match key.code {
            KeyCode::Esc => {
                app.composer.file_popup.active = false;
                return;
            }
            KeyCode::Up => {
                app.composer.file_popup.selected =
                    app.composer.file_popup.selected.saturating_sub(1);
                return;
            }
            KeyCode::Down => {
                if !matches.is_empty() {
                    app.composer.file_popup.selected =
                        (app.composer.file_popup.selected + 1).min(matches.len() - 1);
                }
                return;
            }
            // Nothing fits, so this is just text
            KeyCode::Enter if matches.is_empty() => app.composer.file_popup.active = false,
            KeyCode::Tab | KeyCode::Enter => {
                let mut keep_open = false;
                if let Some(picked) = matches.get(app.composer.file_popup.selected) {
                    let row = app.composer.file_popup.trigger_row;
                    let col = app.composer.file_popup.trigger_col;
                    app.composer.vim.drop_recording();
                    checkpoint_unless_vim(app, None);
                    app.composer.replace_trigger_span(row, col, &picked.insert);
                    keep_open = picked.keep_open;
                }
                if keep_open {
                    refresh_composer_popups(app);
                    maybe_load_sessions_for_mention(app, backend);
                } else {
                    app.composer.file_popup.active = false;
                }
                return;
            }
            _ => {}
        }
    }

    if app.composer.cmd_popup.active {
        let matches = app.filtered_slash_commands();
        match key.code {
            KeyCode::Esc => {
                app.composer.cmd_popup.active = false;
                return;
            }
            KeyCode::Up => {
                app.composer.cmd_popup.selected = app.composer.cmd_popup.selected.saturating_sub(1);
                return;
            }
            KeyCode::Down => {
                if !matches.is_empty() {
                    app.composer.cmd_popup.selected =
                        (app.composer.cmd_popup.selected + 1).min(matches.len() - 1);
                }
                return;
            }
            KeyCode::Tab => {
                app.composer.vim.drop_recording();
                if let Some(picked) = matches.get(app.composer.cmd_popup.selected) {
                    let row = app.composer.cmd_popup.trigger_row;
                    let col = app.composer.cmd_popup.trigger_col;
                    let replacement = format!("/{} ", picked.name);
                    checkpoint_unless_vim(app, None);
                    app.composer.replace_trigger_span(row, col, &replacement);
                }
                app.composer.cmd_popup.active = false;
                return;
            }
            KeyCode::Enter if !shift && !alt => {
                if let Some(picked) = matches.get(app.composer.cmd_popup.selected) {
                    let name = picked.name.clone();
                    app.composer.cmd_popup.active = false;
                    app.composer.vim.drop_recording();
                    let command = commands::find(&name).filter(|_| picked.is_local);
                    if let Some(command) =
                        command.filter(|c| c.kind != commands::CommandKind::NeedsText)
                    {
                        remove_typed_command(app);
                        run_command::execute(app, backend, command, "").await;
                        return;
                    }
                    if matches!(name.as_str(), "compact" | "learn") {
                        remove_typed_command(app);
                        send_or_hold(app, backend, format!("/{name}").into()).await;
                        return;
                    }
                    let row = app.composer.cmd_popup.trigger_row;
                    let col = app.composer.cmd_popup.trigger_col;
                    app.composer
                        .replace_trigger_span(row, col, &format!("/{name} "));
                    return;
                }
            }
            _ => {}
        }
    }

    if app.config.ui.vim_mode {
        if app.composer.vim.mode != VimMode::Insert {
            if handle_vim_composer_key(app, backend, key).await {
                return;
            }
        } else if key.code == KeyCode::Esc {
            vim::leave_insert(&mut app.composer);
            return;
        } else {
            vim::before_insert_key(&mut app.composer, key);
            if matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::Tab) {
                app.composer.vim.drop_recording();
            }
        }
    }

    let vim_mode = app.config.ui.vim_mode;
    if key.code == KeyCode::Backspace && !app.composer.has_text() {
        if let Some(img) = app.composer.images.pop() {
            app.sync_draft_images();
            app.set_toast(format!("Removed Img #{}", img.id));
            return;
        }
        if let Some(m) = app.composer.media.pop() {
            app.set_toast(format!("Removed {} {}", m.badge(), m.name));
            return;
        }
    }
    let before = (!vim_mode).then(|| vim::Snapshot::of(&app.composer));
    if editing::handle_key(&mut app.composer, key) {
        if let Some(before) = before {
            vim::checkpoint_before(&mut app.composer, before);
        }
        refresh_composer_popups(app);
        return;
    }

    match key.code {
        KeyCode::Tab => {
            app.toggle_sidebar();
        }
        KeyCode::Esc => {
            app.focus = if app.diff_inspector_open {
                Focus::DiffInspector
            } else {
                Focus::Conversation
            };
        }
        KeyCode::Enter if shift || alt => {
            checkpoint_unless_vim(app, None);
            app.composer.insert_newline();
        }
        KeyCode::Char('j') if ctrl => {
            checkpoint_unless_vim(app, None);
            app.composer.insert_newline();
        }
        KeyCode::Enter => {
            submit_composer(app, backend).await;
        }
        // Vim has its own undo keys
        KeyCode::Char('z' | 'Z') if ctrl && !vim_mode => {
            if shift {
                vim::redo(&mut app.composer);
            } else {
                vim::undo(&mut app.composer);
            }
            refresh_composer_popups(app);
        }
        KeyCode::Up => {
            let width = app.composer_rect.width;
            if !move_row(&mut app.composer, width, false) {
                recall_history(app, false);
            }
        }
        KeyCode::Down => {
            let width = app.composer_rect.width;
            if !move_row(&mut app.composer, width, true) {
                recall_history(app, true);
            }
        }
        KeyCode::PageUp | KeyCode::PageDown => {
            let page = page_rows(app);
            let down = key.code == KeyCode::PageDown;
            scroll_conversation(app, if down { page } else { -page });
        }
        KeyCode::Char(ch) if !ctrl && !alt => {
            checkpoint_unless_vim(app, Some(ch));
            app.composer.insert_char(ch);
            let c = &app.composer;
            let before = c.lines[c.row].chars().nth(c.col.wrapping_sub(2));
            // Not in an address such as name@example.com
            if ch == '@' && before.is_none_or(|b| b.is_whitespace() || "([{\"'".contains(b)) {
                app.composer.file_popup = PopupState {
                    active: true,
                    trigger_row: app.composer.row,
                    trigger_col: app.composer.col - 1,
                    ..Default::default()
                };
                app.composer.cmd_popup.active = false;
                app.refresh_files();
                maybe_load_sessions_for_mention(app, backend);
            } else if ch == '/' && app.composer.row == 0 && app.composer.col == 1 {
                open_command_popup(app);
            } else {
                refresh_composer_popups(app);
                maybe_load_sessions_for_mention(app, backend);
            }
        }
        _ => {}
    }
}

/// Make the next edit undoable with Ctrl+Z (vim mode keeps its own undo steps).
fn checkpoint_unless_vim(app: &mut AppState, typed: Option<char>) {
    if !app.config.ui.vim_mode {
        vim::checkpoint(&mut app.composer, typed);
    }
}

/// ↑ / ↓ through sent prompts; going past the newest one brings the unsent draft back.
fn recall_history(app: &mut AppState, newer: bool) {
    let c = &app.composer;
    let idx = match (c.history_idx, newer) {
        (None, true) => return,
        (None, false) if c.history.is_empty() => return,
        (None, false) => Some(c.history.len() - 1),
        (Some(i), false) => Some(i.saturating_sub(1)),
        (Some(i), true) => (i + 1 < c.history.len()).then_some(i + 1),
    };
    checkpoint_unless_vim(app, None);
    let c = &mut app.composer;
    if c.history_idx.is_none() {
        c.history_draft = c.text();
    }
    let text = idx.map_or_else(
        || std::mem::take(&mut c.history_draft),
        |i| c.history[i].clone(),
    );
    c.history_idx = idx;
    c.set_text(&text);
    if newer {
        editing::move_to_end(c);
    }
}

fn maybe_load_sessions_for_mention(app: &AppState, backend: &Arc<dyn AcpBackend>) {
    if !app.composer.file_popup.active || !app.session_list.is_empty() {
        return;
    }
    let backend = Arc::clone(backend);
    let cwd = app.cwd.clone();
    app.spawn(async move {
        let sessions = backend.list_sessions(&cwd).await.ok()?;
        Some(move |app: &mut AppState| {
            if app.session_list.is_empty() {
                app.session_list = sessions;
            }
        })
    });
}

fn refresh_composer_popups(app: &mut AppState) {
    if app.composer.file_popup.active {
        if let Some(q) = app.composer.current_word_after_trigger(
            app.composer.file_popup.trigger_row,
            app.composer.file_popup.trigger_col,
        ) {
            app.composer.file_popup.query = q;
            app.composer.file_popup.selected = 0;
        } else {
            app.composer.file_popup.active = false;
        }
    }
    if app.composer.cmd_popup.active {
        if let Some(q) = app.composer.current_word_after_trigger(
            app.composer.cmd_popup.trigger_row,
            app.composer.cmd_popup.trigger_col,
        ) {
            app.composer.cmd_popup.query = q;
            app.composer.cmd_popup.selected = 0;
        } else {
            app.composer.cmd_popup.active = false;
        }
    }
}

async fn submit_composer(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let raw = app.composer.text();
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() && app.composer.images.is_empty() && app.composer.media.is_empty() {
        if app.agent_lost.is_some() {
            app.job = Some(Job::Reconnect);
        }
        return;
    }

    if let Some(command) = trimmed.strip_prefix('!').map(str::trim)
        && !command.is_empty()
    {
        app.composer.history.push(trimmed.clone());
        clear_composer_text(app);
        run_command::run_bang(app, command);
        return;
    }

    if let Some((name, arg)) = split_command(&trimmed) {
        if let Some(command) = commands::find(name) {
            clear_composer_text(app);
            run_command::execute(app, backend, command, arg).await;
            return;
        }
        let offered = app.available_commands.iter().any(|c| c.name == name);
        if !offered && !app.available_commands.is_empty() {
            run_command::confirm_unknown_command(app, name, trimmed.clone());
            return;
        }
    }

    if app.agent_lost.is_some() || (!app.connecting && app.session_id.is_none()) {
        // The prompt stays in the editor until agy is back
        app.job = Some(Job::Reconnect);
        return;
    }
    let images = std::mem::take(&mut app.composer.images);
    let media = std::mem::take(&mut app.composer.media);
    if !trimmed.is_empty() {
        app.composer.history.push(trimmed.clone());
    }
    app.composer.clear();
    app.sync_draft_images();
    let prompt = Prompt {
        text: trimmed,
        images,
        media,
        model: None,
    };
    send_or_hold(app, backend, prompt).await;
}

/// Take the `/word` of the menu out of the editor. Other text stays.
fn remove_typed_command(app: &mut AppState) {
    let (row, col) = (
        app.composer.cmd_popup.trigger_row,
        app.composer.cmd_popup.trigger_col,
    );
    checkpoint_unless_vim(app, None);
    app.composer.replace_trigger_span(row, col, "");
}

/// Empty the editor but keep attached files, which belong to the next prompt.
fn clear_composer_text(app: &mut AppState) {
    let images = std::mem::take(&mut app.composer.images);
    let media = std::mem::take(&mut app.composer.media);
    app.composer.clear();
    app.composer.images = images;
    app.composer.media = media;
}

pub(super) async fn open_session_switcher(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    query: &str,
) {
    if app.connecting {
        app.set_toast("Starting agy… one moment");
        return;
    }
    match backend.list_sessions(&app.cwd).await {
        Ok(mut list) => {
            // Newest first. agy sends them in another order.
            list.sort_by_key(|s| std::cmp::Reverse(s.updated_at.as_deref().and_then(unix_seconds)));
            app.session_list = list;
            app.session_query = query.trim().to_string();
            app.session_view = false;
            app.session_marks.clear();
            if let Some(path) = &app.favorites_path {
                match load_favorites(path) {
                    Ok(list) => (app.favorites, app.favorites_error) = (list, None),
                    Err(e) => app.favorites_error = Some(format!("{}: {e}", path.display())),
                }
            }
            app.session_selected = 0;
            app.session_scroll = 0;
            app.modal = ActiveModal::SessionSwitcher;
        }
        Err(e) => run_command::report_error(app, "Could not list conversations", &e),
    }
}

async fn handle_session_switcher_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
) {
    let filtered: Vec<(String, String, String)> = app
        .filtered_sessions()
        .into_iter()
        .map(|s| {
            let title = s.display_title().to_string();
            let cwd = if s.cwd.trim().is_empty() {
                app.cwd.clone()
            } else {
                s.cwd.clone()
            };
            (s.session_id.clone(), cwd, title)
        })
        .collect();
    let total_rows = filtered.len();
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && matches!(key.code, KeyCode::Char(' ' | '@')) {
        app.toggle_selected_favorite();
        return;
    }
    match key.code {
        KeyCode::Tab | KeyCode::BackTab => {
            app.toggle_selected_mark();
            let last = total_rows.saturating_sub(1);
            let step = if key.code == KeyCode::Tab { 1 } else { -1 };
            app.session_selected = scroll_by(app.session_selected, step, last);
            return;
        }
        KeyCode::Char('a') if ctrl => {
            app.toggle_all_marks();
            return;
        }
        KeyCode::Delete => {
            app.ask_to_delete();
            return;
        }
        // Scrolls in the vim list, where `d` deletes
        KeyCode::Char('d') if ctrl != app.session_view => {
            app.ask_to_delete();
            return;
        }
        KeyCode::Char('r') if ctrl != app.session_view => {
            rename::in_list(app);
            return;
        }
        KeyCode::Esc if !app.session_marks.is_empty() => {
            app.session_marks.clear();
            return;
        }
        _ => {}
    }
    if app.session_view {
        let had_g = std::mem::take(&mut app.composer.vim.view_g);
        let last = total_rows.saturating_sub(1);
        let page = app.session_rows_rect.map_or(10, |r| r.height.max(2)) as isize;
        let step = match key.code {
            KeyCode::Char('d') if ctrl => page / 2,
            KeyCode::Char('u') if ctrl => -(page / 2),
            KeyCode::Char('f') if ctrl => page,
            KeyCode::Char('b') if ctrl => -page,
            KeyCode::Char('j') => 1,
            KeyCode::Char('k') => -1,
            KeyCode::Char('G') => isize::MAX,
            KeyCode::Char('g') if had_g => isize::MIN,
            KeyCode::Char('g') => {
                app.composer.vim.view_g = true;
                return;
            }
            KeyCode::Char(' ') => {
                app.toggle_selected_favorite();
                return;
            }
            KeyCode::Char('/' | 'i' | 'a') => {
                app.session_view = false;
                return;
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                app.modal = ActiveModal::None;
                return;
            }
            KeyCode::Up | KeyCode::Down | KeyCode::Enter => 0,
            KeyCode::Char('n') if ctrl => 0,
            _ => return,
        };
        if step != 0 {
            app.session_selected = scroll_by(app.session_selected, step, last);
            return;
        }
    } else if editing::handle_filter_key(&mut app.session_query, key) {
        app.session_selected = 0;
        return;
    }

    match key.code {
        KeyCode::Esc => {
            if app.config.ui.vim_mode {
                app.session_view = true;
            } else if !app.session_query.is_empty() {
                app.session_query.clear();
                app.session_selected = 0;
            } else {
                app.modal = ActiveModal::None;
            }
        }
        KeyCode::Char('n') if ctrl => open_or_ask(app, backend, Open::New).await,
        KeyCode::Up => {
            app.session_selected = app.session_selected.saturating_sub(1);
        }
        KeyCode::Down => {
            if total_rows > 0 {
                app.session_selected = (app.session_selected + 1).min(total_rows - 1);
            }
        }
        KeyCode::Enter => {
            if let Some((sid, sess_cwd, title)) = filtered.get(app.session_selected) {
                let open = Open::Session {
                    id: sid.clone(),
                    cwd: sess_cwd.clone(),
                    title: title.clone(),
                };
                open_or_ask(app, backend, open).await;
            }
        }
        KeyCode::Char(c) if !ctrl => {
            app.session_query.push(c);
            app.session_selected = 0;
        }
        _ => {}
    }
}

async fn handle_model_picker_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let filtered = app.filtered_model_families();
    let vis_count = filtered.len();
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

    let cur_fi = filtered.get(app.model_picker_family).map(|(fi, _)| *fi);
    let is_orch = cur_fi
        .and_then(|fi| app.model_families.get(fi))
        .is_some_and(|f| f.is_orchestrator);

    if !is_orch && app.model_picker_focus != ModelPickerFocus::List {
        app.model_picker_focus = ModelPickerFocus::List;
    }

    if app.model_picker_focus != ModelPickerFocus::List {
        match key.code {
            KeyCode::Esc => {
                app.model_picker_focus = ModelPickerFocus::List;
                return;
            }
            KeyCode::Tab => {
                app.model_picker_focus = match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel => ModelPickerFocus::PlannerEffort,
                    ModelPickerFocus::PlannerEffort => ModelPickerFocus::ExecutorModel,
                    ModelPickerFocus::ExecutorModel => ModelPickerFocus::ExecutorEffort,
                    ModelPickerFocus::ExecutorEffort => ModelPickerFocus::List,
                    ModelPickerFocus::List => ModelPickerFocus::PlannerModel,
                };
                return;
            }
            KeyCode::BackTab => {
                app.model_picker_focus = match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel => ModelPickerFocus::List,
                    ModelPickerFocus::PlannerEffort => ModelPickerFocus::PlannerModel,
                    ModelPickerFocus::ExecutorModel => ModelPickerFocus::PlannerEffort,
                    ModelPickerFocus::ExecutorEffort => ModelPickerFocus::ExecutorModel,
                    ModelPickerFocus::List => ModelPickerFocus::ExecutorEffort,
                };
                return;
            }
            KeyCode::Up => {
                app.model_picker_focus = match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel | ModelPickerFocus::PlannerEffort => {
                        ModelPickerFocus::List
                    }
                    ModelPickerFocus::ExecutorModel => ModelPickerFocus::PlannerModel,
                    ModelPickerFocus::ExecutorEffort => ModelPickerFocus::PlannerEffort,
                    ModelPickerFocus::List => ModelPickerFocus::List,
                };
                return;
            }
            KeyCode::Down => {
                app.model_picker_focus = match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel => ModelPickerFocus::ExecutorModel,
                    ModelPickerFocus::PlannerEffort => ModelPickerFocus::ExecutorEffort,
                    other => other,
                };
                return;
            }
            KeyCode::Left | KeyCode::Right => {
                let forward = key.code == KeyCode::Right;
                let (cfg, all) = (&mut app.orch_config, &app.model_families);
                match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel => {
                        cfg.planner.step_family(all, forward);
                        if !cfg.planner.family.is_empty() {
                            app.orch_cleared_planner = false;
                        }
                    }
                    ModelPickerFocus::PlannerEffort => {
                        cfg.planner.step_effort(all, forward);
                        if !cfg.planner.family.is_empty() {
                            app.orch_cleared_planner = false;
                        }
                    }
                    ModelPickerFocus::ExecutorModel => {
                        cfg.executor.step_family(all, forward);
                        if !cfg.executor.family.is_empty() {
                            app.orch_cleared_executor = false;
                        }
                    }
                    ModelPickerFocus::ExecutorEffort => {
                        cfg.executor.step_effort(all, forward);
                        if !cfg.executor.family.is_empty() {
                            app.orch_cleared_executor = false;
                        }
                    }
                    ModelPickerFocus::List => {}
                }
                return;
            }
            KeyCode::Backspace | KeyCode::Delete => {
                match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel | ModelPickerFocus::PlannerEffort => {
                        app.orch_config.planner = ModelChoice::default();
                        app.orch_cleared_planner = true;
                    }
                    ModelPickerFocus::ExecutorModel | ModelPickerFocus::ExecutorEffort => {
                        app.orch_config.executor = ModelChoice::default();
                        app.orch_cleared_executor = true;
                    }
                    ModelPickerFocus::List => {}
                }
                return;
            }
            KeyCode::Enter => {}
            _ => return,
        }
    }

    if editing::handle_filter_key(&mut app.model_picker_query, key) {
        app.model_picker_family = 0;
        app.sync_model_filter_variant();
        return;
    }

    match key.code {
        KeyCode::Esc => {
            if !app.model_picker_query.is_empty() {
                app.model_picker_query.clear();
                app.model_picker_family = 0;
            } else {
                app.modal = ActiveModal::None;
            }
        }
        KeyCode::Up => {
            app.model_picker_family = app.model_picker_family.saturating_sub(1);
            app.sync_model_filter_variant();
        }
        KeyCode::Down => {
            if vis_count > 0 {
                app.model_picker_family = (app.model_picker_family + 1).min(vis_count - 1);
                app.sync_model_filter_variant();
            }
        }
        KeyCode::Left => {
            if !is_orch
                && let Some((fi, _)) = filtered.get(app.model_picker_family).copied()
                && let Some(var_idx) = app.model_picker_variants.get_mut(fi)
            {
                *var_idx = var_idx.saturating_sub(1);
            }
        }
        KeyCode::Right => {
            if is_orch {
                app.model_picker_focus = ModelPickerFocus::PlannerModel;
            } else if let Some((fi, _)) = filtered.get(app.model_picker_family).copied()
                && let Some(fam) = app.model_families.get(fi)
                && !fam.variants.is_empty()
                && let Some(var_idx) = app.model_picker_variants.get_mut(fi)
            {
                *var_idx = (*var_idx + 1).min(fam.variants.len() - 1);
            }
        }
        KeyCode::Tab => {
            if is_orch {
                app.model_picker_focus = ModelPickerFocus::PlannerModel;
            } else if let Some((fi, _)) = filtered.get(app.model_picker_family).copied()
                && let Some(fam) = app.model_families.get(fi)
                && !fam.variants.is_empty()
                && let Some(var_idx) = app.model_picker_variants.get_mut(fi)
            {
                *var_idx = (*var_idx + 1) % fam.variants.len();
            }
        }
        KeyCode::Char(d) if app.model_picker_query.is_empty() && ('1'..='9').contains(&d) => {
            let idx = (d as usize) - ('1' as usize);
            if idx < vis_count {
                app.model_picker_family = idx;
                app.sync_model_filter_variant();
            }
        }
        KeyCode::Char(c) if !ctrl => {
            app.model_picker_query.push(c);
            app.model_picker_family = 0;
            app.sync_model_filter_variant();
        }
        KeyCode::Enter => {
            if let Some((fi, _)) = filtered.get(app.model_picker_family).copied()
                && let Some(fam) = app.model_families.get(fi).cloned()
            {
                let (id, name) = if fam.is_orchestrator {
                    let id = resolve_orchestrator_model_id(&fam, &app.orch_config.planner.family);
                    let variant = fam.variants.iter().find(|v| v.model_id == id);
                    let name = variant.map_or_else(|| fam.name.clone(), |v| v.full_name.clone());
                    if let Some(path) = &app.orch_settings_path {
                        if let Err(e) = save_agy_orchestrator_settings_to(path, &app.orch_config) {
                            app.set_toast(format!("Not saved: {e}"));
                            return;
                        }
                        if app.orch_cleared_planner
                            && app.orch_config.planner.family.is_empty()
                            && let Err(e) = clear_agy_orchestrator_role_to(path, "planner")
                        {
                            app.set_toast(format!("Not saved: {e}"));
                            return;
                        }
                        if app.orch_cleared_executor
                            && app.orch_config.executor.family.is_empty()
                            && let Err(e) = clear_agy_orchestrator_role_to(path, "executor")
                        {
                            app.set_toast(format!("Not saved: {e}"));
                            return;
                        }
                    }
                    app.orch_cleared_planner = false;
                    app.orch_cleared_executor = false;
                    (id, name)
                } else {
                    let at = app.model_picker_variants.get(fi).copied().unwrap_or(0);
                    let Some(variant) = fam.variants.get(at) else {
                        return;
                    };
                    (variant.model_id.clone(), variant.full_name.clone())
                };
                choose_model(app, backend, id, name).await;
            }
            app.modal = ActiveModal::None;
        }
        _ => {}
    }
}

/// Use this model now and the next time.
async fn choose_model(app: &mut AppState, backend: &Arc<dyn AcpBackend>, id: String, name: String) {
    match app.session_id.clone() {
        Some(sid) => {
            if let Err(e) = backend.set_model(&sid, &id).await {
                app.set_toast(format!("Model not changed: {e}"));
                return;
            }
            app.start_model = None;
        }
        // Set when a conversation opens
        None => app.start_model = Some(id.clone()),
    }
    app.model_back = None;
    app.current_model_id = Some(id.clone());
    app.set_toast(format!("Model: {name}"));
    let (last, settings) = (&app.last_model_path, &app.orch_settings_path);
    if let Err(e) = save_session_model_to(
        last.as_deref(),
        settings.as_deref(),
        app.session_id.as_deref(),
        &id,
        &name,
    ) {
        app.set_toast(format!("Model: {name} · not saved for next time: {e}"));
    }
}

async fn handle_mode_picker_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => app.modal = ActiveModal::None,
        KeyCode::Up | KeyCode::Char('k') => {
            app.picker_selected = app.picker_selected.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if !app.modes.is_empty() {
                app.picker_selected = (app.picker_selected + 1).min(app.modes.len() - 1);
            }
        }
        KeyCode::Enter => {
            if let (Some(sid), Some(mode)) = (
                app.session_id.clone(),
                app.modes.get(app.picker_selected).cloned(),
            ) {
                match backend.set_mode(&sid, &mode.id).await {
                    Ok(()) => {
                        app.current_mode_id = Some(mode.id);
                        app.set_toast(format!("Mode: {}", mode.name));
                    }
                    Err(e) => app.set_toast(format!("Mode switch failed: {e}")),
                }
            }
            app.modal = ActiveModal::None;
        }
        _ => {}
    }
}

async fn handle_confirm_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let can_send = app.confirm.as_ref().is_some_and(|c| c.text.is_some());
    let has_job = app.confirm.as_ref().is_some_and(|c| c.job.is_some());
    match key.code {
        KeyCode::Enter | KeyCode::Char('y') if has_job => {
            app.modal = ActiveModal::None;
            app.job = app.confirm.take().and_then(|c| c.job);
        }
        KeyCode::Char('s') if can_send => {
            app.modal = ActiveModal::None;
            if let Some(text) = app.confirm.take().and_then(|c| c.text) {
                let images = std::mem::take(&mut app.composer.images);
                let media = std::mem::take(&mut app.composer.media);
                if !text.trim().is_empty()
                    && app.composer.history.last().map(String::as_str) != Some(text.as_str())
                {
                    app.composer.history.push(text.clone());
                }
                clear_composer_text(app);
                app.sync_draft_images();
                send_or_hold(
                    app,
                    backend,
                    Prompt {
                        text,
                        images,
                        media,
                        model: None,
                    },
                )
                .await;
            }
        }
        KeyCode::Enter | KeyCode::Esc | KeyCode::Char('n' | 'q') => {
            app.modal = ActiveModal::None;
            app.confirm = None;
        }
        _ => {}
    }
}

/// Scroll the pane under the mouse.
fn wheel_pane(app: &mut AppState, mouse: MouseEvent, step: isize) {
    app.selection = None;
    let at = (mouse.column, mouse.row).into();
    if app.sidebar_rect.is_some_and(|r| r.contains(at)) {
        if app.sidebar_tab == SidebarTab::Thinking {
            scroll_thinking(app, step * 3);
        } else if app.focus == Focus::Sidebar {
            move_view(app, step);
        } else {
            // The renderer clamps the scroll to the content
            app.sidebar_scroll = app.sidebar_scroll.saturating_add_signed(step * 2);
        }
    } else if app.diff_inspector_open {
        app.diff_scroll = scroll_by(app.diff_scroll, step * 3, app.diff_max_scroll);
    } else {
        scroll_conversation(app, step * 3);
    }
}

pub fn handle_mouse_event(app: &mut AppState, mouse: MouseEvent) {
    if matches!(mouse.kind, MouseEventKind::Down(_)) {
        app.unseen_turn_error = None;
        app.last_done_preview = None;
    }
    let wheel = match mouse.kind {
        MouseEventKind::ScrollUp => Some(-1),
        MouseEventKind::ScrollDown => Some(1),
        _ => None,
    };
    if let Some(step) = wheel {
        match app.modal {
            ActiveModal::None => {
                if let Some((popup, total)) = app.active_popup()
                    && total > 0
                {
                    popup.selected = scroll_by(popup.selected, step, total - 1);
                    return;
                }
            }
            ActiveModal::PermissionPrompt => {
                app.request_scroll = app.request_scroll.saturating_add_signed(step * 3);
                return;
            }
            ActiveModal::Help => {
                app.help_scroll = app.help_scroll.saturating_add_signed(step);
                return;
            }
            ActiveModal::Question => {
                if let Some(q) = app.question.as_mut() {
                    q.selected = scroll_by(q.selected, step, q.rows().saturating_sub(1));
                }
                return;
            }
            ActiveModal::Panel => {
                if let Some(panel) = app.panel.as_mut() {
                    panel.step(step);
                }
                return;
            }
            ActiveModal::Confirm | ActiveModal::DeleteSessions => return,
            ActiveModal::ImagePreview => {
                step_image_preview(app, step);
                return;
            }
            _ => {}
        }
    }

    match mouse.kind {
        MouseEventKind::ScrollUp => {
            app.hovered_link = None;
            match app.modal {
                ActiveModal::ModelPicker => {
                    app.model_picker_family = app.model_picker_family.saturating_sub(1);
                    app.sync_model_filter_variant();
                }
                ActiveModal::SessionSwitcher => {
                    app.session_selected = app.session_selected.saturating_sub(1);
                }
                ActiveModal::ModePicker => {
                    app.picker_selected = app.picker_selected.saturating_sub(1);
                }
                ActiveModal::ThemePicker => {
                    step_theme_picker(app, false);
                }
                ActiveModal::UsageModal => {
                    app.usage_scroll = app.usage_scroll.saturating_sub(3);
                }
                ActiveModal::InfoModal => {
                    app.info_modal_scroll = app.info_modal_scroll.saturating_sub(3);
                }
                _ => wheel_pane(app, mouse, -1),
            }
        }
        MouseEventKind::ScrollDown => {
            app.hovered_link = None;
            match app.modal {
                ActiveModal::ModelPicker => {
                    let vis = app.filtered_model_families().len();
                    if vis > 0 {
                        app.model_picker_family = (app.model_picker_family + 1).min(vis - 1);
                        app.sync_model_filter_variant();
                    }
                }
                ActiveModal::SessionSwitcher => {
                    let total = app.filtered_sessions().len();
                    if total > 0 {
                        app.session_selected = (app.session_selected + 1).min(total - 1);
                    }
                }
                ActiveModal::ModePicker => {
                    if !app.modes.is_empty() {
                        app.picker_selected = (app.picker_selected + 1).min(app.modes.len() - 1);
                    }
                }
                ActiveModal::ThemePicker => {
                    step_theme_picker(app, true);
                }
                ActiveModal::UsageModal => {
                    app.usage_scroll = (app.usage_scroll + 3).min(app.usage_max_scroll);
                }
                ActiveModal::InfoModal => {
                    app.info_modal_scroll = app
                        .info_modal_scroll
                        .saturating_add(3)
                        .min(app.info_modal_rows.saturating_sub(1));
                }
                _ => wheel_pane(app, mouse, 1),
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            let mx = mouse.column;
            let my = mouse.row;
            let hit = |r: ratatui::layout::Rect| {
                mx >= r.x && mx < r.x + r.width && my >= r.y && my < r.y + r.height
            };
            if app.modal == ActiveModal::ImagePreview {
                if app.preview_chat_image.is_none() && app.preview_remove_rect.is_some_and(hit) {
                    remove_previewed_image(app);
                } else if app.preview_prev_rects.iter().copied().any(hit) {
                    step_image_preview(app, -1);
                } else if app.preview_next_rects.iter().copied().any(hit) {
                    step_image_preview(app, 1);
                } else if let Some(&(idx, _)) =
                    app.preview_index_rects.iter().find(|(_, r)| hit(*r))
                {
                    jump_image_preview(app, idx);
                } else if app.preview_close_rect.is_some_and(hit)
                    || !app.preview_modal_rect.is_some_and(hit)
                {
                    app.modal = ActiveModal::None;
                    app.preview_chat_image = None;
                }
                return;
            }
            if app.modal == ActiveModal::ThemePicker {
                if let Some(&(cat_idx, _)) = app.theme_left_rects.iter().find(|(_, r)| hit(*r)) {
                    app.theme_bg_editing = false;
                    app.theme_bg_input.clear();
                    app.theme_picker_pane = ThemePickerPane::Left;
                    app.theme_picker_category = cat_idx;
                    app.sync_theme_picker_item_for_category();
                    app.preview_theme_picker_selection();
                } else if let Some(&(item_idx, _)) =
                    app.theme_right_rects.iter().find(|(_, r)| hit(*r))
                {
                    if app.theme_picker_category == 5 && item_idx == BackgroundPreset::ALL.len() {
                        app.theme_picker_pane = ThemePickerPane::Right;
                        app.theme_picker_item = item_idx;
                        app.start_theme_bg_edit();
                    } else if app.theme_picker_pane == ThemePickerPane::Right
                        && app.theme_picker_item == item_idx
                    {
                        app.commit_theme_picker();
                    } else {
                        app.theme_bg_editing = false;
                        app.theme_bg_input.clear();
                        app.theme_picker_pane = ThemePickerPane::Right;
                        app.theme_picker_item = item_idx;
                        app.preview_theme_picker_selection();
                    }
                } else if !app.theme_modal_rect.is_some_and(hit) {
                    app.cancel_theme_picker();
                }
                return;
            }
            if matches!(
                app.modal,
                ActiveModal::SessionSwitcher
                    | ActiveModal::DeleteSessions
                    | ActiveModal::Panel
                    | ActiveModal::PermissionPrompt
            ) && let Some(&(_, key)) = app.key_buttons.iter().find(|(r, _)| hit(*r))
            {
                app.clicked_key = Some(key);
                return;
            }
            if app.modal == ActiveModal::Panel {
                app.clicked_key = panel::click(app, mx, my);
                return;
            }
            if app.modal == ActiveModal::SessionSwitcher {
                if let Some(rows) = app.session_rows_rect.filter(|r| hit(*r)) {
                    let row = app.session_scroll + (my - rows.y) as usize;
                    if row < app.filtered_sessions().len() {
                        let again = app.session_selected == row;
                        app.session_selected = row;
                        if mx < rows.x + SESSION_STAR_COLS {
                            app.toggle_selected_favorite();
                        } else if !app.session_marks.is_empty()
                            || mouse.modifiers.contains(KeyModifiers::CONTROL)
                        {
                            app.toggle_selected_mark();
                        } else if again {
                            app.clicked_key = Some(ENTER);
                        }
                    }
                } else if !app.session_modal_rect.is_some_and(hit) {
                    app.modal = ActiveModal::None;
                }
                return;
            }
            if app.modal == ActiveModal::Question {
                if let Some(&(row_idx, _)) = app.question_row_rects.iter().find(|(_, r)| hit(*r))
                    && let Some(q) = app.question.as_mut()
                {
                    app.request_guard.clear();
                    q.selected = row_idx;
                    if q.field().is_some_and(|f| f.multiple) {
                        if !q.on_other()
                            && let Some(on) = q.checked.get_mut(row_idx)
                        {
                            *on = !*on;
                        }
                    } else if !q.on_other() {
                        app.clicked_key = Some(ENTER);
                    }
                }
                return;
            }
            if app.modal != ActiveModal::None {
                return;
            }
            if app.tab_chip_rect.is_some_and(hit) {
                app.toggle_sidebar();
                return;
            }
            if app.jump_rect.is_some_and(hit) {
                app.jump_to_bottom();
                return;
            }
            if let Some(rows) = app.popup_rows_rect.filter(|r| hit(*r))
                && let Some((popup, total)) = app.active_popup()
            {
                let idx = popup.scroll + (my - rows.y) as usize;
                if idx < total {
                    popup.selected = idx;
                    app.focus = Focus::Composer;
                    app.clicked_key = Some(ENTER);
                }
                return;
            }
            if let Some(&(block_idx, _)) = app.code_copy_rects.iter().find(|(_, r)| hit(*r)) {
                if let Some((code, lang, index)) = app
                    .transcript
                    .code_block(block_idx)
                    .map(|cb| (cb.code.clone(), cb.language.clone(), cb.index))
                {
                    copy_block(app, &code, &lang, index);
                }
                return;
            }
            if let Some(&(turn_idx, delta, max_offset, _)) =
                app.chat_image_nav_rects.iter().find(|(_, _, _, r)| hit(*r))
            {
                let cur = app.chat_image_offsets.get(&turn_idx).copied().unwrap_or(0);
                let next = (cur as isize + delta as isize).clamp(0, max_offset as isize) as usize;
                if next == 0 {
                    app.chat_image_offsets.remove(&turn_idx);
                } else {
                    app.chat_image_offsets.insert(turn_idx, next);
                }
                app.render_dirty = true;
                return;
            }
            if let Some(&(delta, max_offset, _)) = app
                .composer_image_nav_rects
                .iter()
                .find(|(_, _, r)| hit(*r))
            {
                app.composer.image_offset = (app.composer.image_offset as isize + delta as isize)
                    .clamp(0, max_offset as isize)
                    as usize;
                return;
            }
            if let Some(&(img_id, _)) = app.image_remove_rects.iter().find(|(_, r)| hit(*r)) {
                app.composer.images.retain(|img| img.id != img_id);
                app.composer.image_offset = app
                    .composer
                    .image_offset
                    .min(app.composer.images.len().saturating_sub(1));
                app.sync_draft_images();
                app.set_toast(format!("Removed Img #{img_id}"));
                return;
            }
            if let Some(&(idx, _)) = app.image_preview_rects.iter().find(|(_, r)| hit(*r)) {
                app.preview_chat_image = None;
                app.image_preview_idx = idx;
                app.modal = ActiveModal::ImagePreview;
                return;
            }
            if let Some(&(turn_idx, img_idx, _)) = app
                .chat_image_preview_rects
                .iter()
                .find(|(_, _, r)| hit(*r))
            {
                app.preview_chat_image = Some((turn_idx, img_idx));
                app.modal = ActiveModal::ImagePreview;
                return;
            }
            if let Some(&(tab, _)) = app.sidebar_tab_rects.iter().find(|(_, r)| hit(*r)) {
                app.focus = Focus::Sidebar;
                app.set_sidebar_tab(tab);
                app.sidebar_selected = 0;
                app.sidebar_scroll = 0;
                return;
            }
            if let Some(&(file_idx, _)) = app.sidebar_file_rects.iter().find(|(_, r)| hit(*r)) {
                app.focus = Focus::Sidebar;
                app.set_sidebar_tab(SidebarTab::Files);
                app.sidebar_selected = file_idx;
                open_diff_inspector(app);
                return;
            }
            if app.sidebar_diff_hint_rect.is_some_and(hit) {
                app.focus = Focus::Sidebar;
                app.set_sidebar_tab(SidebarTab::Files);
                open_diff_inspector(app);
                return;
            }
            if let Some(&(tool_idx, _)) = app.sidebar_tool_rects.iter().find(|(_, r)| hit(*r)) {
                app.focus = Focus::Sidebar;
                app.set_sidebar_tab(SidebarTab::Tools);
                app.sidebar_selected = tool_idx;
                return;
            }
            if let Some(&(tab, _)) = app.activity_tab_rects.iter().find(|(_, r)| hit(*r)) {
                app.set_activity_tab(tab);
                return;
            }
            app.selection = Some(TextSelection {
                anchor_x: mx,
                anchor_y: my,
                end_x: mx,
                end_y: my,
                active: true,
            });
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if let Some(sel) = app.selection.as_mut()
                && sel.active
            {
                sel.end_x = mouse.column;
                sel.end_y = mouse.row;
            }
        }
        MouseEventKind::Up(MouseButton::Left) => {
            if let Some(mut sel) = app.selection.take() {
                sel.end_x = mouse.column;
                sel.end_y = mouse.row;
                sel.active = false;
                if (sel.anchor_x, sel.anchor_y) != (sel.end_x, sel.end_y) {
                    let text = app.extract_selected_text(&sel);
                    if !text.is_empty() {
                        app.last_copied_text = Some(text.clone());
                        copy_to_clipboard(&text);
                        let chars = text.chars().count();
                        app.set_toast(format!("Copied {chars} chars"));
                        app.selection = Some(sel);
                    }
                } else if app.modal == ActiveModal::None {
                    if let Some(url) = link_at(app, mouse.column, mouse.row).map(str::to_string) {
                        activate_link(app, &url);
                    } else if app.composer_rect.contains((mouse.column, mouse.row).into()) {
                        app.focus = Focus::Composer;
                    }
                }
            }
        }
        MouseEventKind::Down(MouseButton::Right) => {
            if app.modal == ActiveModal::None
                && !app.diff_inspector_open
                && let Some(url) = link_at(app, mouse.column, mouse.row).map(str::to_string)
            {
                copy_link_target(app, &url);
            }
        }
        MouseEventKind::Moved => {
            app.hovered_link = if app.modal == ActiveModal::None && !app.diff_inspector_open {
                link_at(app, mouse.column, mouse.row).map(str::to_string)
            } else {
                None
            };
        }
        _ => {}
    }
}

fn link_at(app: &AppState, x: u16, y: u16) -> Option<&str> {
    app.link_rects
        .iter()
        .find(|(_, r)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
        .map(|(url, _)| url.as_str())
}

/// Parse a `file://` URI or local path with optional `#L123`, `#L123-L145`, or `:123` line anchor.
pub fn parse_file_link(raw: &str, cwd: &str) -> Option<(std::path::PathBuf, Option<usize>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (before_frag, frag) = match trimmed.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (trimmed, None),
    };
    let mut line = frag.and_then(parse_line_fragment);
    let base = before_frag.split('?').next().unwrap_or(before_frag);
    if base.is_empty() {
        return None;
    }

    let lower = base.to_ascii_lowercase();
    let mut path = if lower.starts_with("file://") {
        let rest = &base[7..];
        let auth = rest.split('/').next().unwrap_or("");
        if !auth.is_empty() && !auth.eq_ignore_ascii_case("localhost") {
            return None;
        }
        let normalized = if auth.eq_ignore_ascii_case("localhost") {
            format!("file://{}", &rest[auth.len()..])
        } else {
            base.to_string()
        };
        crate::app::tools::path_of_uri(&normalized)
    } else if base.contains("://") {
        return None;
    } else {
        let p = std::path::Path::new(base);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::path::Path::new(cwd).join(p)
        }
    };

    if line.is_none()
        && !path.exists()
        && let Some((stripped, parsed_line)) = strip_colon_line(&path)
        && stripped.exists()
    {
        path = stripped;
        line = Some(parsed_line);
    }

    Some((path, line))
}

fn parse_line_fragment(frag: &str) -> Option<usize> {
    let f = frag.trim();
    let rest = f
        .strip_prefix('L')
        .or_else(|| f.strip_prefix('l'))
        .unwrap_or(f);
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n: usize = digits.parse().ok()?;
    (n >= 1).then_some(n)
}

fn strip_colon_line(path: &std::path::Path) -> Option<(std::path::PathBuf, usize)> {
    let s = path.to_str()?;
    // Support `file.rs:42` and `file.rs:42:10` without mis-parsing Windows `C:\...`.
    let (head, tail) = s.rsplit_once(':')?;
    if !tail.chars().all(|c| c.is_ascii_digit()) || tail.is_empty() {
        return None;
    }
    if let Some((head2, line_str)) = head.rsplit_once(':')
        && !line_str.is_empty()
        && line_str.chars().all(|c| c.is_ascii_digit())
        && let Ok(n) = line_str.parse::<usize>()
        && n >= 1
    {
        let cand = std::path::PathBuf::from(head2);
        if cand.exists() {
            return Some((cand, n));
        }
    }
    let n: usize = tail.parse().ok()?;
    (n >= 1).then(|| (std::path::PathBuf::from(head), n))
}

fn is_external_media(path: &std::path::Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "ico"
            | "svg"
            | "pdf"
            | "mp4"
            | "webm"
            | "mov"
            | "mkv"
            | "avi"
            | "mp3"
            | "wav"
            | "ogg"
            | "flac"
            | "m4a"
            | "aac"
    )
}

fn activate_link(app: &mut AppState, raw_url: &str) {
    let url = raw_url.trim();
    if url.is_empty() {
        return;
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        app.job = Some(Job::OpenExternal {
            target: url.to_string(),
            fallback_edit: None,
        });
        return;
    }
    if let Some(rest) = lower.strip_prefix("conversation://") {
        let id = url[url.len() - rest.len()..].trim().trim_end_matches('/');
        if id.is_empty() {
            return;
        }
        let (cwd, title) = app
            .session_list
            .iter()
            .find(|s| s.session_id == id)
            .map(|s| {
                let t = s
                    .title
                    .clone()
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| id.to_string());
                (s.cwd.clone(), t)
            })
            .unwrap_or_else(|| (app.cwd.clone(), id.to_string()));
        job_or_ask(
            app,
            Job::Open(Open::Session {
                id: id.to_string(),
                cwd,
                title,
            }),
        );
        return;
    }
    if let Some((path, line)) = parse_file_link(url, &app.cwd) {
        if !path.exists() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| path.display().to_string());
            app.set_toast(format!("File not found: {name}"));
            return;
        }
        let target = path.to_string_lossy().into_owned();
        if path.is_dir() {
            let opener = app.config.ui.folder_opener.trim();
            if opener.is_empty() || opener.eq_ignore_ascii_case("system") {
                app.job = Some(Job::OpenExternal {
                    target,
                    fallback_edit: None,
                });
            } else {
                app.job = Some(Job::OpenWith {
                    command: opener.to_string(),
                    path,
                    line: None,
                });
            }
            return;
        }
        if is_external_media(&path) {
            app.job = Some(Job::OpenExternal {
                target,
                fallback_edit: None,
            });
            return;
        }
        let opener = app.config.ui.link_opener.trim();
        if opener.is_empty() || opener.eq_ignore_ascii_case("system") {
            app.job = Some(Job::OpenExternal {
                target,
                fallback_edit: Some((path, line)),
            });
        } else if opener.eq_ignore_ascii_case("editor") {
            app.job = Some(Job::Edit(path, line));
        } else {
            app.job = Some(Job::OpenWith {
                command: opener.to_string(),
                path,
                line,
            });
        }
        return;
    }
    copy_link_target(app, url);
}

/// Human-readable target for a link (decoded file path with `:line`, or URL).
pub fn link_display_target(raw_url: &str, cwd: &str) -> String {
    if let Some((path, line)) = parse_file_link(raw_url, cwd) {
        match line {
            Some(l) => format!("{}:{l}", path.display()),
            None => path.display().to_string(),
        }
    } else {
        raw_url.trim().to_string()
    }
}

fn copy_link_target(app: &mut AppState, raw_url: &str) {
    let target = link_display_target(raw_url, &app.cwd);
    app.last_copied_text = Some(target.clone());
    copy_to_clipboard(&target);
    let label = crate::app::state::display_path(&target, 48);
    app.set_toast(format!("Copied {label}"));
}

async fn cycle_agent_mode(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    if app.modes.is_empty() {
        return;
    }
    let cur_idx = app
        .current_mode_id
        .as_ref()
        .and_then(|id| app.modes.iter().position(|m| &m.id == id))
        .unwrap_or(0);
    let next_idx = (cur_idx + 1) % app.modes.len();
    let mode = app.modes[next_idx].clone();
    if let Some(sid) = app.session_id.clone() {
        match backend.set_mode(&sid, &mode.id).await {
            Ok(()) => {
                app.current_mode_id = Some(mode.id);
                app.set_toast(format!("Mode: {}", mode.name));
            }
            Err(e) => app.set_toast(format!("Mode switch failed: {e}")),
        }
    }
}

pub fn handle_paste_event(app: &mut AppState, text: &str) {
    if app.connecting {
        app.set_toast("Loading agy… please wait");
        return;
    }
    match app.modal {
        ActiveModal::SessionSwitcher => {
            let clean: String = text.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
            app.session_query.push_str(&clean);
            app.session_selected = 0;
        }
        ActiveModal::Panel => panel::paste(app, text),
        ActiveModal::ModelPicker => {
            let clean: String = text.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
            app.model_picker_query.push_str(&clean);
            app.model_picker_family = 0;
            app.sync_model_filter_variant();
        }
        ActiveModal::Question => {
            if let Some(q) = app.question.as_mut() {
                q.paste(text);
            }
        }
        ActiveModal::ThemePicker if app.theme_bg_editing => {
            let clean: String = text
                .chars()
                .filter(|c| c.is_ascii_hexdigit() || *c == '#')
                .take(7)
                .collect();
            if !clean.is_empty() {
                app.theme_bg_input = clean.to_ascii_lowercase();
                if let Some(spec) = parse_background_spec(&app.theme_bg_input) {
                    app.config.theme.background = spec.canonical_string();
                    app.config.theme.glass = false;
                    app.reload_theme();
                }
            }
        }
        ActiveModal::None => {
            if app.diff_inspector_open && app.diff_filter_editing {
                let clean: String = text.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
                app.diff_filter.push_str(&clean);
                snap_diff_selection(app);
                return;
            }
            app.focus = Focus::Composer;
            if app.config.ui.vim_mode {
                vim::prepare_paste(&mut app.composer);
            } else {
                vim::checkpoint(&mut app.composer, None);
            }
            app.composer.insert_str(text);
            refresh_composer_popups(app);
        }
        _ => {}
    }
}

fn paste_text_from_clipboard(app: &mut AppState) {
    if let Some(txt) = read_clipboard_text() {
        handle_paste_event(app, &txt);
    } else {
        app.set_toast("Clipboard has no text");
    }
}

fn paste_image_from_clipboard(app: &mut AppState) {
    app.focus = Focus::Composer;
    if let Some(heic_res) = read_clipboard_heic_path(app.composer.next_media_id)
        .or_else(|| read_clipboard_heic_mime(app.composer.next_media_id))
    {
        match heic_res {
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
            Err(media_err) => app.set_toast(media_err),
        }
        return;
    }
    let next_id = app.composer.next_image_id;
    match read_clipboard_image(next_id) {
        Ok(img) => {
            app.composer.next_image_id += 1;
            let msg = format!(
                "Attached Img #{} ({}×{}) · Alt+P zoom · Alt+X remove",
                img.id, img.width, img.height
            );
            let msg = keymap::with_current_keys(&app.config.keys, &msg);
            app.composer.images.push(img);
            app.sync_draft_images();
            app.set_toast(msg);
        }
        Err(e) => match read_clipboard_media(app.composer.next_media_id) {
            Some(Ok(att)) => {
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
            Some(Err(media_err)) => app.set_toast(media_err),
            None => app.set_toast(e),
        },
    }
}

fn remove_previewed_image(app: &mut AppState) {
    if app.preview_chat_image.is_some() {
        return;
    }
    let total = app.composer.images.len();
    if total == 0 {
        app.modal = ActiveModal::None;
        return;
    }
    let idx = app.image_preview_idx.min(total - 1);
    let removed = app.composer.images.remove(idx);
    app.sync_draft_images();
    app.set_toast(format!("Removed Img #{}", removed.id));
    if app.composer.images.is_empty() {
        app.composer.image_offset = 0;
        app.modal = ActiveModal::None;
    } else {
        app.composer.image_offset = app
            .composer
            .image_offset
            .min(app.composer.images.len().saturating_sub(1));
        app.image_preview_idx = idx.min(app.composer.images.len() - 1);
    }
}

fn step_image_preview(app: &mut AppState, delta: isize) {
    if let Some((ti, ii)) = app.preview_chat_image {
        let count = app
            .turns
            .get(ti)
            .and_then(|t| match t {
                crate::app::state::Turn::User { images, .. } => Some(images.len()),
                _ => None,
            })
            .unwrap_or(0);
        if count > 0 {
            let next = (ii as isize + delta).rem_euclid(count as isize) as usize;
            app.preview_chat_image = Some((ti, next));
        }
        return;
    }
    let total = app.composer.images.len();
    if total > 0 {
        app.image_preview_idx =
            (app.image_preview_idx as isize + delta).rem_euclid(total as isize) as usize;
    }
}

fn jump_image_preview(app: &mut AppState, target_idx: usize) {
    if let Some((ti, _)) = app.preview_chat_image {
        let count = app
            .turns
            .get(ti)
            .and_then(|t| match t {
                crate::app::state::Turn::User { images, .. } => Some(images.len()),
                _ => None,
            })
            .unwrap_or(0);
        if count > 0 {
            app.preview_chat_image = Some((ti, target_idx.min(count - 1)));
        }
        return;
    }
    let total = app.composer.images.len();
    if total > 0 {
        app.image_preview_idx = target_idx.min(total - 1);
    }
}

fn handle_image_preview_key(app: &mut AppState, key: KeyEvent) {
    let total = if let Some((ti, _)) = app.preview_chat_image {
        app.turns
            .get(ti)
            .and_then(|t| match t {
                crate::app::state::Turn::User { images, .. } => Some(images.len()),
                _ => None,
            })
            .unwrap_or(0)
    } else {
        app.composer.images.len()
    };
    match key.code {
        KeyCode::Esc | KeyCode::Char('q' | 'Q' | ' ') | KeyCode::Enter => {
            app.modal = ActiveModal::None;
            app.preview_chat_image = None;
        }
        KeyCode::Left | KeyCode::Char('h') if total > 0 => step_image_preview(app, -1),
        KeyCode::Right | KeyCode::Char('l') if total > 0 => step_image_preview(app, 1),
        KeyCode::Home if total > 0 => jump_image_preview(app, 0),
        KeyCode::End if total > 0 => jump_image_preview(app, total - 1),
        KeyCode::Char(c @ '1'..='9') if total > 0 => {
            let idx = (c as u8 - b'1') as usize;
            if idx < total {
                jump_image_preview(app, idx);
            }
        }
        KeyCode::Char('x' | 'X' | 'd' | 'D') | KeyCode::Delete | KeyCode::Backspace
            if app.preview_chat_image.is_none() =>
        {
            remove_previewed_image(app);
        }
        _ => {}
    }
}

async fn apply_saved_model(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    saved_id: Option<String>,
) {
    let Some(saved_id) = saved_id else {
        return;
    };
    if app.current_model_id.as_deref() == Some(saved_id.as_str()) {
        return;
    }
    if let Some(sid) = app.session_id.clone()
        && backend.set_model(&sid, &saved_id).await.is_ok()
    {
        app.current_model_id = Some(saved_id);
    }
}

/// Use the model of this run, or the one that was chosen last.
pub async fn restore_last_model(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let saved_id = app.start_model.clone().or_else(|| {
        load_last_model_from(
            app.last_model_path.as_deref(),
            app.orch_settings_path.as_deref(),
            &app.models,
        )
    });
    apply_saved_model(app, backend, saved_id).await;
}

/// Restore the resumed session's remembered model (or the global last model if unrecorded).
pub async fn restore_session_model(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let saved_id = app.start_model.clone().or_else(|| {
        let sid = app.session_id.as_deref().unwrap_or("");
        load_session_model_from(
            app.last_model_path.as_deref(),
            app.orch_settings_path.as_deref(),
            sid,
            &app.models,
        )
    });
    apply_saved_model(app, backend, saved_id).await;
}

pub(super) fn open_usage_modal(app: &mut AppState) {
    app.usage_scroll = 0;
    app.modal = ActiveModal::UsageModal;
    app.refresh_usage(0);
}

fn jump_prompt(app: &mut AppState, forward: bool) {
    let at = app.conv_scroll;
    let target = if forward {
        app.transcript.prompts().find(|&line| line > at + 1)
    } else {
        app.transcript.prompts().rev().find(|&line| line < at)
    };
    if let Some(line) = target {
        app.conv_scroll = line.min(app.conv_max_scroll);
        app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
    }
}

fn copy_block(app: &mut AppState, code: &str, language: &str, index: usize) {
    copy_to_clipboard(code);
    let lines = code.lines().count().max(1);
    let text = format!("Copied {language} code block #{index} ({lines} lines)");
    app.set_toast(text);
}

/// Copy the lowest code block on screen.
fn copy_code_block(app: &mut AppState) {
    let bottom = app.conv_scroll + app.main_pane_rect.height as usize;
    if let Some((code, lang, index)) = app
        .transcript
        .code_above(bottom)
        .map(|cb| (cb.code.clone(), cb.language.clone(), cb.index))
    {
        copy_block(app, &code, &lang, index);
    } else {
        app.set_toast("No code block to copy");
    }
}

pub(super) fn open_diff_inspector(app: &mut AppState) {
    if app.changed_files.is_empty() {
        app.set_toast("No file diffs in this session yet");
        return;
    }
    let last = app.changed_files.len() - 1;
    let file_idx = match (app.focus, app.sidebar_tab) {
        (Focus::Sidebar, SidebarTab::Files) => app.sidebar_selected.min(last),
        (Focus::Sidebar, SidebarTab::Tools) if !app.tool_calls.is_empty() => {
            let tool = &app.tool_calls[app.sidebar_selected.min(app.tool_calls.len() - 1)];
            let files = &app.changed_files;
            let changed = files
                .iter()
                .position(|f| f.tool_call_id == tool.id)
                .or_else(|| files.iter().position(|f| tool.locations.contains(&f.path)));
            let Some(i) = changed else {
                app.set_toast("This tool changed no file");
                return;
            };
            i
        }
        _ => last,
    };
    app.diff_selected_file = file_idx;
    app.diff_scroll = 0;
    app.diff_filter_editing = false;
    if !app.diff_filter.is_empty() && !app.filtered_changed_file_indices().contains(&file_idx) {
        app.diff_filter.clear();
    }
    app.diff_inspector_open = true;
    app.focus = Focus::DiffInspector;
}

fn snap_diff_selection(app: &mut AppState) {
    let matched = app.filtered_changed_file_indices();
    if let Some(&first) = matched.first()
        && !matched.contains(&app.diff_selected_file)
    {
        app.diff_selected_file = first;
    }
    app.diff_scroll = 0;
}

fn handle_diff_comment_key(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.diff_comment_editing = false;
            app.diff_comment_draft.clear();
            app.diff_comment_target = None;
        }
        KeyCode::Enter => {
            let text = app.diff_comment_draft.trim().to_string();
            if !text.is_empty()
                && let Some((path, line_ref, line_text)) = app.diff_comment_target.take()
            {
                app.diff_comments.push(DiffComment {
                    path,
                    line_ref,
                    line_text,
                    text,
                });
                let n = app.diff_comments.len();
                app.set_toast(format!("Added diff comment ({n} pending · S to send)"));
            }
            app.diff_comment_editing = false;
            app.diff_comment_draft.clear();
        }
        _ if editing::handle_filter_key(&mut app.diff_comment_draft, key) => {}
        KeyCode::Char(c)
            if !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT) =>
        {
            app.diff_comment_draft.push(c);
        }
        _ => {}
    }
}

fn handle_diff_filter_key(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Enter | KeyCode::Esc => {
            app.diff_filter_editing = false;
        }
        _ if editing::handle_filter_key(&mut app.diff_filter, key) => {
            snap_diff_selection(app);
        }
        KeyCode::Char(c)
            if !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT) =>
        {
            app.diff_filter.push(c);
            snap_diff_selection(app);
        }
        _ => {}
    }
}

fn step_theme_picker(app: &mut AppState, down: bool) {
    app.theme_bg_editing = false;
    app.theme_bg_input.clear();
    match app.theme_picker_pane {
        ThemePickerPane::Left => {
            let total = ThemeCategory::ALL.len();
            if down {
                app.theme_picker_category = (app.theme_picker_category + 1).min(total - 1);
            } else {
                app.theme_picker_category = app.theme_picker_category.saturating_sub(1);
            }
            app.sync_theme_picker_item_for_category();
        }
        ThemePickerPane::Right => {
            let cat =
                ThemeCategory::ALL[app.theme_picker_category.min(ThemeCategory::ALL.len() - 1)];
            let total = cat.right_item_count().max(1);
            if down {
                app.theme_picker_item = (app.theme_picker_item + 1).min(total - 1);
            } else {
                app.theme_picker_item = app.theme_picker_item.saturating_sub(1);
            }
        }
    }
    app.preview_theme_picker_selection();
}

fn handle_theme_picker_key(app: &mut AppState, key: KeyEvent) {
    if app.theme_bg_editing {
        match key.code {
            KeyCode::Esc => {
                app.theme_bg_editing = false;
                app.theme_bg_input.clear();
            }
            KeyCode::Enter => {
                if let Some(spec) = parse_background_spec(&app.theme_bg_input) {
                    app.config.theme.background = spec.canonical_string();
                    app.config.theme.glass = false;
                    app.theme_bg_editing = false;
                    app.commit_theme_picker();
                } else {
                    app.set_toast("Enter 6 hex digits like #1a2030");
                }
            }
            KeyCode::Backspace => {
                app.theme_bg_input.pop();
            }
            KeyCode::Char('#') => {
                app.theme_bg_input = "#".to_string();
            }
            KeyCode::Char(c)
                if c.is_ascii_hexdigit()
                    && app.theme_bg_input.trim_start_matches('#').len() < 6 =>
            {
                app.theme_bg_input.push(c.to_ascii_lowercase());
                if let Some(BackgroundSpec::CustomHex(_, hex)) =
                    parse_background_spec(&app.theme_bg_input)
                {
                    app.config.theme.background = hex;
                    app.config.theme.glass = false;
                    app.reload_theme();
                }
            }
            _ => {}
        }
        return;
    }

    let on_custom_bg_row = app.theme_picker_pane == ThemePickerPane::Right
        && app.theme_picker_category == 5
        && app.theme_picker_item == BackgroundPreset::ALL.len();

    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.cancel_theme_picker(),
        KeyCode::Enter if on_custom_bg_row => app.start_theme_bg_edit(),
        KeyCode::Enter => app.commit_theme_picker(),
        KeyCode::Left | KeyCode::Char('h') => {
            app.theme_picker_pane = ThemePickerPane::Left;
        }
        KeyCode::Right | KeyCode::Char('l') => {
            app.theme_picker_pane = ThemePickerPane::Right;
        }
        KeyCode::Tab | KeyCode::BackTab => {
            app.theme_picker_pane = match app.theme_picker_pane {
                ThemePickerPane::Left => ThemePickerPane::Right,
                ThemePickerPane::Right => ThemePickerPane::Left,
            };
        }
        KeyCode::Char(' ') => match app.theme_picker_pane {
            ThemePickerPane::Left => app.theme_picker_pane = ThemePickerPane::Right,
            ThemePickerPane::Right if on_custom_bg_row => app.start_theme_bg_edit(),
            ThemePickerPane::Right => app.commit_theme_picker(),
        },
        KeyCode::Char('g') => {
            app.config.theme.glass = !app.config.theme.glass;
            if matches!(app.theme_picker_category, 1..=3) {
                app.theme_picker_item = if app.config.theme.glass { 0 } else { 1 };
            }
            app.reload_theme();
        }
        KeyCode::Char('b') => {
            app.cycle_solid_background(true);
            if app.theme_picker_category == 5 {
                app.sync_theme_picker_item_for_category();
            }
        }
        KeyCode::Up | KeyCode::Char('k') => step_theme_picker(app, false),
        KeyCode::Down | KeyCode::Char('j') => step_theme_picker(app, true),
        _ => {}
    }
}
