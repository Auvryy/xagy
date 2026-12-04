use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::acp::AcpBackend;
use crate::acp::protocol::{PermissionDecision, PromptImage};
use crate::app::agy_data::{fetch_agy_usage, mock_usage_data};
use crate::app::agy_settings::{self, write_settings};
use crate::app::commands::{self, split_command};
use crate::app::editing;
use crate::app::models::{
    ModelPickerFocus, load_last_model_from, resolve_orchestrator_model_id,
    save_agy_orchestrator_settings_to, save_last_model_to,
};
use crate::app::run_command;
use crate::app::session_list::{load_favorites, unix_seconds};
use crate::app::state::{
    ActiveModal, AppState, Focus, Job, PopupState, SidebarTab, TextSelection, ThemeCategory,
    ThemePickerPane, UiAsyncEvent,
};
use crate::app::tools::{keybindings, rename};
use crate::app::vim::{self, VimAction, VimMode};
use crate::app::{delete_sessions, keymap, panel};
use crate::ui::clipboard::{
    ImageAttachment, copy_to_clipboard, read_clipboard_image, read_clipboard_text,
};
use crate::ui::layout::SIDEBAR_MIN_WIDTH;

const ENTER: KeyEvent = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);

/// Columns at the start of a row in the session list where a click sets the star.
pub const SESSION_STAR_COLS: u16 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    Model,
    /// Index into `AgySettings::specs`.
    Agy(usize),
    Theme,
    Glass,
    DiffStyle,
    LineNumbers,
    Vim,
}

/// The rows of `/settings`: what matters in xagy first, then what only changes agy's own screen.
pub fn setting_rows(app: &AppState) -> Vec<SettingRow> {
    let specs = &app.agy_settings.specs;
    let agy = |screen_only: bool| {
        (0..specs.len())
            .filter(move |&i| specs[i].agy_screen_only() == screen_only)
            .map(SettingRow::Agy)
    };
    let mut rows = vec![SettingRow::Model];
    rows.extend(agy(false));
    rows.extend([
        SettingRow::Theme,
        SettingRow::Glass,
        SettingRow::DiffStyle,
        SettingRow::LineNumbers,
        SettingRow::Vim,
    ]);
    rows.extend(agy(true));
    rows
}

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
        // Ctrl+C turns the request down and stops agy, so nobody is stuck here
        let stop = ctrl && key.code == KeyCode::Char('c');
        let key = if stop {
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
        } else {
            key
        };
        if app.modal == ActiveModal::PermissionPrompt {
            handle_permission_key(app, backend, key).await;
        } else {
            handle_question_key(app, backend, key).await;
        }
        if stop && app.streaming {
            interrupt(app, backend).await;
        }
        return;
    }

    // 2. Global shortcuts (available regardless of focus)
    if ctrl {
        match key.code {
            KeyCode::Char('c') => {
                if app.streaming {
                    interrupt(app, backend).await;
                } else {
                    app.should_quit = true;
                }
                return;
            }
            KeyCode::Char('p') => {
                open_session_switcher(app, backend, "").await;
                return;
            }
            KeyCode::Char('y') => {
                copy_latest_code_block(app);
                return;
            }
            KeyCode::Char('t') => {
                app.show_thinking();
                app.toggle_latest_thinking();
                return;
            }
            KeyCode::Char('v' | 'V') => {
                if shift {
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
                open_settings_modal(app);
                return;
            }
            KeyCode::Char('t') => {
                app.open_theme_picker();
                return;
            }
            KeyCode::Char('p') => {
                if app.modal == ActiveModal::ImagePreview {
                    app.modal = ActiveModal::None;
                } else if !app.composer.images.is_empty() {
                    app.image_preview_idx = app.composer.images.len() - 1;
                    app.modal = ActiveModal::ImagePreview;
                } else {
                    app.set_toast("No attached images to preview");
                }
                return;
            }
            KeyCode::Char('x' | 'X') => {
                if shift {
                    if !app.composer.images.is_empty() {
                        app.composer.images.clear();
                        app.set_toast("Cleared all attached images");
                    }
                    if app.modal == ActiveModal::ImagePreview {
                        app.modal = ActiveModal::None;
                    }
                } else if app.modal == ActiveModal::ImagePreview {
                    remove_previewed_image(app);
                } else if let Some(img) = app.composer.images.pop() {
                    app.set_toast(format!("Removed Img #{}", img.id));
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
        ActiveModal::ThemePicker => {
            handle_theme_picker_key(app, key);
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
                KeyCode::Char('r') => trigger_usage_fetch(app),
                _ => {}
            }
            return;
        }
        ActiveModal::SettingsModal => {
            handle_settings_modal_key(app, key);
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
        ActiveModal::PermissionPrompt | ActiveModal::Question | ActiveModal::None => {}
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

    if app.config.ui.vim_mode && app.focus != Focus::Composer && handle_vim_view_key(app, key) {
        return;
    }

    // 4. Diff Inspector focus
    if app.diff_inspector_open && app.focus == Focus::DiffInspector {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.diff_inspector_open = false;
                app.focus = if app.sidebar_open {
                    Focus::Sidebar
                } else {
                    Focus::Conversation
                };
            }
            KeyCode::Char('s') => {
                app.diff_style = app.diff_style.toggle();
                app.set_toast(format!("Diff view: {}", app.diff_style.label()));
            }
            KeyCode::Char('j') | KeyCode::Down => {
                app.diff_scroll = app.diff_scroll.saturating_add(1).min(app.diff_max_scroll);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                app.diff_scroll = app.diff_scroll.saturating_sub(1);
            }
            KeyCode::PageDown => {
                app.diff_scroll = app.diff_scroll.saturating_add(16).min(app.diff_max_scroll);
            }
            KeyCode::PageUp => {
                app.diff_scroll = app.diff_scroll.saturating_sub(16);
            }
            KeyCode::Char('n') if !app.changed_files.is_empty() => {
                app.diff_selected_file = (app.diff_selected_file + 1) % app.changed_files.len();
                app.diff_scroll = 0;
            }
            KeyCode::Char('p') if !app.changed_files.is_empty() => {
                app.diff_selected_file = if app.diff_selected_file == 0 {
                    app.changed_files.len() - 1
                } else {
                    app.diff_selected_file - 1
                };
                app.diff_scroll = 0;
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
            app.sidebar_tab = SidebarTab::Thinking;
        }
        KeyCode::Char('2') if app.focus == Focus::Sidebar => {
            app.sidebar_tab = SidebarTab::Tools;
            app.sidebar_selected = 0;
        }
        KeyCode::Char('3') if app.focus == Focus::Sidebar => {
            app.sidebar_tab = SidebarTab::Files;
            app.sidebar_selected = 0;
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
        KeyCode::Char('d') | KeyCode::Enter
            if app.focus == Focus::Sidebar || !app.changed_files.is_empty() =>
        {
            open_diff_inspector(app);
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if app.focus == Focus::Sidebar {
                match app.sidebar_tab {
                    SidebarTab::Thinking => {
                        app.thinking_scroll = app.thinking_scroll.saturating_add(1);
                    }
                    SidebarTab::Tools => {
                        if !app.tool_calls.is_empty() {
                            app.sidebar_selected =
                                (app.sidebar_selected + 1).min(app.tool_calls.len() - 1);
                        }
                    }
                    SidebarTab::Files => {
                        if !app.changed_files.is_empty() {
                            app.sidebar_selected =
                                (app.sidebar_selected + 1).min(app.changed_files.len() - 1);
                        }
                    }
                }
            } else {
                app.conv_scroll = app.conv_scroll.saturating_add(1).min(app.conv_max_scroll);
                app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            if app.focus == Focus::Sidebar {
                if app.sidebar_tab == SidebarTab::Thinking {
                    app.thinking_follow_tail = false;
                    app.thinking_scroll = app.thinking_scroll.saturating_sub(1);
                } else {
                    app.sidebar_selected = app.sidebar_selected.saturating_sub(1);
                }
            } else {
                app.conv_follow_tail = false;
                app.conv_scroll = app.conv_scroll.saturating_sub(1);
            }
        }
        KeyCode::PageDown => {
            app.conv_scroll = app.conv_scroll.saturating_add(18).min(app.conv_max_scroll);
            app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
        }
        KeyCode::PageUp => {
            app.conv_follow_tail = false;
            app.conv_scroll = app.conv_scroll.saturating_sub(18);
        }
        KeyCode::Char('G') | KeyCode::End => {
            app.conv_follow_tail = true;
        }
        KeyCode::Home => {
            app.conv_follow_tail = false;
            app.conv_scroll = 0;
        }
        KeyCode::Char('g') => {
            app.toggle_glass();
        }
        KeyCode::Right | KeyCode::Char('l') if app.focus == Focus::Sidebar => {
            app.sidebar_tab = match app.sidebar_tab {
                SidebarTab::Thinking => SidebarTab::Tools,
                SidebarTab::Tools => SidebarTab::Files,
                SidebarTab::Files => SidebarTab::Thinking,
            };
            app.sidebar_selected = 0;
            app.sidebar_scroll = 0;
        }
        KeyCode::Left | KeyCode::Char('h') if app.focus == Focus::Sidebar => {
            app.focus = Focus::Conversation;
        }
        KeyCode::Right | KeyCode::Char('l')
            if app.focus == Focus::Conversation && app.sidebar_open && app.show_inspector =>
        {
            app.focus = Focus::Sidebar;
        }
        KeyCode::Esc => {
            app.focus = Focus::Composer;
        }
        _ => {}
    }
}

pub async fn interrupt(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(sid) = app.session_id.clone() else {
        return;
    };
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

fn scroll_conversation(app: &mut AppState, delta: isize) {
    app.conv_scroll = scroll_by(app.conv_scroll, delta, app.conv_max_scroll);
    app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
}

/// `gg`, `G`, Ctrl+D/U and Ctrl+F/B while reading the chat, sidebar or a diff.
fn handle_vim_view_key(app: &mut AppState, key: KeyEvent) -> bool {
    let had_g = std::mem::take(&mut app.composer.vim.view_g);
    let page = app.main_pane_rect.height.max(2) as isize;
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
            KeyCode::Char('g') if key.modifiers.is_empty() => {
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

    match app.focus {
        Focus::DiffInspector => {
            app.diff_scroll = scroll_by(app.diff_scroll, delta, app.diff_max_scroll);
        }
        Focus::Sidebar if app.sidebar_tab == SidebarTab::Thinking => {
            // The renderer clamps the scroll to the content
            app.thinking_follow_tail = delta == isize::MAX;
            app.thinking_scroll = scroll_by(app.thinking_scroll, delta, u16::MAX as usize);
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
        let matches = app.filtered_popup_files();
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
            KeyCode::Tab | KeyCode::Enter => {
                if let Some(&picked) = matches.get(app.composer.file_popup.selected) {
                    let replacement = format!("@{picked} ");
                    let row = app.composer.file_popup.trigger_row;
                    let col = app.composer.file_popup.trigger_col;
                    app.composer.vim.drop_recording();
                    checkpoint_unless_vim(app, None);
                    app.composer.replace_trigger_span(row, col, &replacement);
                }
                app.composer.file_popup.active = false;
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
                        clear_composer_text(app);
                        run_command::execute(app, backend, command, "").await;
                        return;
                    }
                    if matches!(name.as_str(), "compact" | "learn") {
                        app.composer.clear();
                        send_prompt_text(app, backend, format!("/{name}")).await;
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
    if key.code == KeyCode::Backspace
        && !app.composer.has_text()
        && let Some(img) = app.composer.images.pop()
    {
        app.set_toast(format!("Removed Img #{}", img.id));
        return;
    }
    let before = (!vim_mode).then(|| app.composer.clone());
    if editing::handle_key(&mut app.composer, key) {
        if let Some(mut before) = before
            && before.lines != app.composer.lines
        {
            vim::checkpoint(&mut before, None);
            app.composer.vim = before.vim;
        }
        refresh_composer_popups(app);
        return;
    }

    match key.code {
        KeyCode::Tab => {
            app.toggle_sidebar();
        }
        KeyCode::Esc => {
            app.focus = Focus::Conversation;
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
            if !app.composer.move_up() {
                recall_history(app, false);
            }
        }
        KeyCode::Down => {
            if !app.composer.move_down() {
                recall_history(app, true);
            }
        }
        KeyCode::PageUp | KeyCode::PageDown => {
            let page = app.main_pane_rect.height.saturating_sub(2).max(1) as isize;
            let down = key.code == KeyCode::PageDown;
            scroll_conversation(app, if down { page } else { -page });
        }
        KeyCode::Char(ch) if !ctrl && !alt => {
            checkpoint_unless_vim(app, Some(ch));
            app.composer.insert_char(ch);
            if ch == '@' {
                app.composer.file_popup = PopupState {
                    active: true,
                    trigger_row: app.composer.row,
                    trigger_col: app.composer.col - 1,
                    ..Default::default()
                };
                app.composer.cmd_popup.active = false;
            } else if ch == '/' && app.composer.row == 0 && app.composer.col == 1 {
                open_command_popup(app);
            } else {
                refresh_composer_popups(app);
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
    if trimmed.is_empty() && app.composer.images.is_empty() {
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

    if app.agent_lost.is_some() {
        // The prompt stays in the editor until agy is back
        app.job = Some(Job::Reconnect);
        return;
    }
    if app.streaming
        && app.composer.images.is_empty()
        && app.agy_settings.text("queuedMessages") == "queue"
    {
        app.composer.history.push(trimmed.clone());
        app.composer.clear();
        app.queued.push(trimmed);
        return;
    }

    let attached = std::mem::take(&mut app.composer.images);
    let prompt_images: Vec<PromptImage> = attached
        .iter()
        .map(|img| PromptImage {
            mime_type: img.mime_type.clone(),
            data_base64: img.data_base64.clone(),
        })
        .collect();

    if !trimmed.is_empty() {
        app.composer.history.push(trimmed.clone());
    }
    app.composer.clear();
    send_prompt_with_images(app, backend, trimmed, prompt_images, attached).await;
}

/// Empty the editor but keep attached images, which belong to the next prompt.
fn clear_composer_text(app: &mut AppState) {
    let images = std::mem::take(&mut app.composer.images);
    app.composer.clear();
    app.composer.images = images;
}

pub(super) async fn send_prompt_text(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    text: String,
) {
    send_prompt_with_images(app, backend, text, Vec::new(), Vec::new()).await;
}

async fn send_prompt_with_images(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    text: String,
    images: Vec<PromptImage>,
    attachments: Vec<ImageAttachment>,
) {
    let Some(sid) = app.session_id.clone() else {
        app.job = Some(Job::Reconnect);
        return;
    };
    let sent = std::mem::take(&mut app.shell_context) + &text;

    app.push_user_turn_with_images(text.clone(), attachments);
    app.begin_prompt();

    if let Err(e) = backend.start_prompt(&sid, &sent, &images).await {
        app.end_prompt();
        run_command::report_error(app, "Send failed", &e);
    }
}

pub(super) async fn open_session_switcher(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    query: &str,
) {
    match backend.list_sessions(&app.cwd).await {
        Ok(mut list) => {
            // Newest first. agy sends them in another order.
            list.sort_by_key(|s| std::cmp::Reverse(s.updated_at.as_deref().and_then(unix_seconds)));
            app.session_list = list;
            app.session_query = query.trim().to_string();
            app.session_view = false;
            app.session_marks.clear();
            if let Some(path) = &app.favorites_path {
                app.favorites = load_favorites(path).unwrap_or_default();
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
        KeyCode::Char('n') if ctrl => run_command::start_new_session(app, backend).await,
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
                match backend.load_session(sid, sess_cwd).await {
                    Ok(init) => {
                        // The history follows as events
                        app.apply_session_init(init, true);
                        app.session_title = title.clone();
                        if std::path::Path::new(sess_cwd).is_dir() {
                            app.set_workspace(sess_cwd.clone());
                        }
                        app.modal = ActiveModal::None;
                        app.set_toast(format!("Resumed: {title}"));
                    }
                    Err(e) => run_command::report_error(app, "Resume failed", &e),
                }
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
                let non_orch: Vec<_> = app
                    .model_families
                    .iter()
                    .filter(|f| !f.is_orchestrator)
                    .collect();
                if non_orch.is_empty() {
                    return;
                }
                match app.model_picker_focus {
                    ModelPickerFocus::PlannerModel => {
                        let cur = non_orch
                            .iter()
                            .position(|f| f.name == app.orch_config.planner_family)
                            .unwrap_or(0);
                        let next = if forward {
                            (cur + 1) % non_orch.len()
                        } else {
                            (cur + non_orch.len() - 1) % non_orch.len()
                        };
                        let fam = non_orch[next];
                        app.orch_config.planner_family = fam.name.clone();
                        if !fam.variants.iter().any(|v| {
                            v.label
                                .eq_ignore_ascii_case(&app.orch_config.planner_effort)
                        }) && let Some(first) = fam.variants.first()
                        {
                            app.orch_config.planner_effort = first.label.clone();
                        }
                    }
                    ModelPickerFocus::ExecutorModel => {
                        let cur = non_orch
                            .iter()
                            .position(|f| f.name == app.orch_config.executor_family)
                            .unwrap_or(0);
                        let next = if forward {
                            (cur + 1) % non_orch.len()
                        } else {
                            (cur + non_orch.len() - 1) % non_orch.len()
                        };
                        let fam = non_orch[next];
                        app.orch_config.executor_family = fam.name.clone();
                        if !fam.variants.iter().any(|v| {
                            v.label
                                .eq_ignore_ascii_case(&app.orch_config.executor_effort)
                        }) && let Some(first) = fam.variants.first()
                        {
                            app.orch_config.executor_effort = first.label.clone();
                        }
                    }
                    ModelPickerFocus::PlannerEffort => {
                        let labels: Vec<String> = non_orch
                            .iter()
                            .find(|f| f.name == app.orch_config.planner_family)
                            .map(|f| f.variants.iter().map(|v| v.label.clone()).collect())
                            .filter(|v: &Vec<String>| !v.is_empty())
                            .unwrap_or_else(|| {
                                vec!["Low".into(), "Medium".into(), "High".into(), "XHigh".into()]
                            });
                        let cur = labels
                            .iter()
                            .position(|l| l.eq_ignore_ascii_case(&app.orch_config.planner_effort))
                            .unwrap_or(0);
                        let next = if forward {
                            (cur + 1).min(labels.len() - 1)
                        } else {
                            cur.saturating_sub(1)
                        };
                        app.orch_config.planner_effort = labels[next].clone();
                    }
                    ModelPickerFocus::ExecutorEffort => {
                        let labels: Vec<String> = non_orch
                            .iter()
                            .find(|f| f.name == app.orch_config.executor_family)
                            .map(|f| f.variants.iter().map(|v| v.label.clone()).collect())
                            .filter(|v: &Vec<String>| !v.is_empty())
                            .unwrap_or_else(|| {
                                vec!["Low".into(), "Medium".into(), "High".into(), "XHigh".into()]
                            });
                        let cur = labels
                            .iter()
                            .position(|l| l.eq_ignore_ascii_case(&app.orch_config.executor_effort))
                            .unwrap_or(0);
                        let next = if forward {
                            (cur + 1).min(labels.len() - 1)
                        } else {
                            cur.saturating_sub(1)
                        };
                        app.orch_config.executor_effort = labels[next].clone();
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
                if fam.is_orchestrator {
                    let target_id =
                        resolve_orchestrator_model_id(&fam, &app.orch_config.planner_family);
                    let target_name = fam
                        .variants
                        .iter()
                        .find(|v| v.model_id == target_id)
                        .map_or_else(|| "Orchestrator".to_string(), |v| v.full_name.clone());
                    if let Some(ref path) = app.orch_settings_path {
                        let _ = save_agy_orchestrator_settings_to(path, &app.orch_config);
                    }
                    if let Some(sid) = app.session_id.clone() {
                        match backend.set_model(&sid, &target_id).await {
                            Ok(()) => {
                                app.current_model_id = Some(target_id.clone());
                                save_last_model_to(
                                    app.last_model_path.as_deref(),
                                    app.orch_settings_path.as_deref(),
                                    &target_id,
                                    &target_name,
                                );
                                app.set_toast(format!(
                                    "Orchestrator: {} / {}",
                                    app.orch_config.planner_family, app.orch_config.executor_family
                                ));
                            }
                            Err(e) => app.set_toast(format!("Model switch failed: {e}")),
                        }
                    } else {
                        app.current_model_id = Some(target_id.clone());
                        save_last_model_to(
                            app.last_model_path.as_deref(),
                            app.orch_settings_path.as_deref(),
                            &target_id,
                            &target_name,
                        );
                    }
                } else {
                    let var_idx = app.model_picker_variants.get(fi).copied().unwrap_or(0);
                    if let Some(variant) = fam.variants.get(var_idx).cloned()
                        && let Some(sid) = app.session_id.clone()
                    {
                        match backend.set_model(&sid, &variant.model_id).await {
                            Ok(()) => {
                                app.current_model_id = Some(variant.model_id.clone());
                                save_last_model_to(
                                    app.last_model_path.as_deref(),
                                    app.orch_settings_path.as_deref(),
                                    &variant.model_id,
                                    &variant.full_name,
                                );
                                app.set_toast(format!("Model: {}", variant.full_name));
                            }
                            Err(e) => app.set_toast(format!("Model switch failed: {e}")),
                        }
                    }
                }
            }
            app.modal = ActiveModal::None;
        }
        _ => {}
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

async fn handle_permission_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let Some(req) = app.pending_permission.clone() else {
        app.modal = ActiveModal::None;
        return;
    };

    let decision = match key.code {
        KeyCode::Esc | KeyCode::Char('n') => Some(PermissionDecision::Cancelled),
        KeyCode::Char('y') | KeyCode::Enter => req
            .options
            .get(app.picker_selected)
            .or_else(|| req.options.first())
            .map(|o| PermissionDecision::Selected(o.option_id.clone())),
        KeyCode::Up | KeyCode::Char('k') => {
            app.picker_selected = app.picker_selected.saturating_sub(1);
            None
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if !req.options.is_empty() {
                app.picker_selected = (app.picker_selected + 1).min(req.options.len() - 1);
            }
            None
        }
        KeyCode::Char(d) if ('1'..='9').contains(&d) => {
            let idx = (d as usize) - ('1' as usize);
            req.options
                .get(idx)
                .map(|o| PermissionDecision::Selected(o.option_id.clone()))
        }
        _ => None,
    };

    if let Some(dec) = decision {
        let _ = backend.respond_permission(&req, dec).await;
        app.request_answered();
    }
}

async fn handle_question_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let Some(question) = app.question.as_mut() else {
        app.modal = ActiveModal::None;
        return;
    };
    if let Some(answer) = question.handle_key(key) {
        let request = question.request.clone();
        if let Err(e) = backend.respond_question(&request, answer).await {
            run_command::report_error(app, "Answer failed", &e);
        }
        app.request_answered();
    }
}

async fn handle_confirm_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    match key.code {
        KeyCode::Enter | KeyCode::Char('y') => {
            app.modal = ActiveModal::None;
            if let Some(c) = app.confirm.take() {
                if c.text.is_some() {
                    clear_composer_text(app);
                }
                app.job = Some(c.job);
            }
        }
        KeyCode::Char('s') if app.confirm.as_ref().is_some_and(|c| c.text.is_some()) => {
            app.modal = ActiveModal::None;
            if let Some(text) = app.confirm.take().and_then(|c| c.text) {
                clear_composer_text(app);
                send_prompt_text(app, backend, text).await;
            }
        }
        KeyCode::Esc | KeyCode::Char('n' | 'q') => {
            app.modal = ActiveModal::None;
            app.confirm = None;
        }
        _ => {}
    }
}

pub fn handle_mouse_event(app: &mut AppState, mouse: MouseEvent) {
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
            ActiveModal::SettingsModal => {
                let last = setting_rows(app).len() - 1;
                app.settings_selected = scroll_by(app.settings_selected, step, last);
                return;
            }
            ActiveModal::PermissionPrompt => {
                let total = app
                    .pending_permission
                    .as_ref()
                    .map_or(0, |r| r.options.len());
                app.picker_selected = scroll_by(app.picker_selected, step, total.saturating_sub(1));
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
            ActiveModal::UsageModal | ActiveModal::ImagePreview => return,
            _ => {}
        }
    }

    match mouse.kind {
        MouseEventKind::ScrollUp => match app.modal {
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
            ActiveModal::InfoModal => {
                app.info_modal_scroll = app.info_modal_scroll.saturating_sub(3);
            }
            _ => {
                app.selection = None;
                if let Some(sr) = app.sidebar_rect
                    && mouse.column >= sr.x
                    && mouse.column < sr.x + sr.width
                    && mouse.row >= sr.y
                    && mouse.row < sr.y + sr.height
                {
                    if app.sidebar_tab == SidebarTab::Thinking {
                        app.thinking_follow_tail = false;
                        app.thinking_scroll = app.thinking_scroll.saturating_sub(3);
                    } else {
                        app.sidebar_scroll = app.sidebar_scroll.saturating_sub(2);
                    }
                    return;
                }
                if app.diff_inspector_open {
                    app.diff_scroll = app.diff_scroll.saturating_sub(3);
                } else {
                    app.conv_follow_tail = false;
                    app.conv_scroll = app.conv_scroll.saturating_sub(3);
                }
            }
        },
        MouseEventKind::ScrollDown => match app.modal {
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
            ActiveModal::InfoModal => {
                app.info_modal_scroll = app
                    .info_modal_scroll
                    .saturating_add(3)
                    .min(app.info_modal_rows.saturating_sub(1));
            }
            _ => {
                app.selection = None;
                if let Some(sr) = app.sidebar_rect
                    && mouse.column >= sr.x
                    && mouse.column < sr.x + sr.width
                    && mouse.row >= sr.y
                    && mouse.row < sr.y + sr.height
                {
                    if app.sidebar_tab == SidebarTab::Thinking {
                        app.thinking_scroll = app.thinking_scroll.saturating_add(3);
                    } else {
                        app.sidebar_scroll = app.sidebar_scroll.saturating_add(2);
                    }
                    return;
                }
                if app.diff_inspector_open {
                    app.diff_scroll = app.diff_scroll.saturating_add(3).min(app.diff_max_scroll);
                } else {
                    app.conv_scroll = app.conv_scroll.saturating_add(3).min(app.conv_max_scroll);
                    app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
                }
            }
        },
        MouseEventKind::Down(MouseButton::Left) => {
            let mx = mouse.column;
            let my = mouse.row;
            let hit = |r: ratatui::layout::Rect| {
                mx >= r.x && mx < r.x + r.width && my >= r.y && my < r.y + r.height
            };
            if app.modal == ActiveModal::ImagePreview {
                if app.preview_remove_rect.is_some_and(hit) {
                    remove_previewed_image(app);
                } else if app.preview_close_rect.is_some_and(hit)
                    || !app.preview_modal_rect.is_some_and(hit)
                {
                    app.modal = ActiveModal::None;
                }
                return;
            }
            if app.modal == ActiveModal::ThemePicker {
                if let Some(&(cat_idx, _)) = app.theme_left_rects.iter().find(|(_, r)| hit(*r)) {
                    app.theme_picker_pane = ThemePickerPane::Left;
                    app.theme_picker_category = cat_idx;
                    app.sync_theme_picker_item_for_category();
                    app.preview_theme_picker_selection();
                } else if let Some(&(item_idx, _)) =
                    app.theme_right_rects.iter().find(|(_, r)| hit(*r))
                {
                    if app.theme_picker_pane == ThemePickerPane::Right
                        && app.theme_picker_item == item_idx
                    {
                        app.commit_theme_picker();
                    } else {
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
                ActiveModal::SessionSwitcher | ActiveModal::DeleteSessions | ActiveModal::Panel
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
            if app.modal != ActiveModal::None {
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
            if let Some(&(img_id, _)) = app.image_remove_rects.iter().find(|(_, r)| hit(*r)) {
                app.composer.images.retain(|img| img.id != img_id);
                app.set_toast(format!("Removed Img #{img_id}"));
                return;
            }
            if let Some(&(idx, _)) = app.image_preview_rects.iter().find(|(_, r)| hit(*r)) {
                app.image_preview_idx = idx;
                app.modal = ActiveModal::ImagePreview;
                return;
            }
            if let Some(&(tab, _)) = app.sidebar_tab_rects.iter().find(|(_, r)| hit(*r)) {
                app.sidebar_tab = tab;
                app.sidebar_selected = 0;
                app.sidebar_scroll = 0;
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
                }
            }
        }
        _ => {}
    }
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
    match app.modal {
        ActiveModal::SessionSwitcher => {
            let clean: String = text.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
            app.session_query.push_str(&clean);
            app.session_selected = 0;
        }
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
        ActiveModal::None => {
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
    let next_id = app.composer.next_image_id;
    match read_clipboard_image(next_id) {
        Ok(img) => {
            app.composer.next_image_id += 1;
            let msg = format!(
                "Attached Img #{} ({}×{}) · Alt+P zoom · Alt+X remove",
                img.id, img.width, img.height
            );
            app.composer.images.push(img);
            app.set_toast(msg);
        }
        Err(e) => {
            app.set_toast(e);
        }
    }
}

fn remove_previewed_image(app: &mut AppState) {
    let total = app.composer.images.len();
    if total == 0 {
        app.modal = ActiveModal::None;
        return;
    }
    let idx = app.image_preview_idx.min(total - 1);
    let removed = app.composer.images.remove(idx);
    app.set_toast(format!("Removed Img #{}", removed.id));
    if app.composer.images.is_empty() {
        app.modal = ActiveModal::None;
    } else {
        app.image_preview_idx = idx.min(app.composer.images.len() - 1);
    }
}

fn handle_image_preview_key(app: &mut AppState, key: KeyEvent) {
    let total = app.composer.images.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q' | 'Q' | ' ') | KeyCode::Enter => {
            app.modal = ActiveModal::None;
        }
        KeyCode::Left | KeyCode::Char('h') if total > 0 => {
            app.image_preview_idx = (app.image_preview_idx + total - 1) % total;
        }
        KeyCode::Right | KeyCode::Char('l') if total > 0 => {
            app.image_preview_idx = (app.image_preview_idx + 1) % total;
        }
        KeyCode::Char('x' | 'X' | 'd' | 'D') | KeyCode::Delete | KeyCode::Backspace => {
            remove_previewed_image(app);
        }
        _ => {}
    }
}

pub async fn restore_last_model(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    let Some(saved_id) = load_last_model_from(
        app.last_model_path.as_deref(),
        app.orch_settings_path.as_deref(),
        &app.models,
    ) else {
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

pub fn prefetch_usage(app: &mut AppState) {
    if !app.usage_loading {
        trigger_usage_fetch(app);
    }
}

pub(super) fn open_usage_modal(app: &mut AppState) {
    app.modal = ActiveModal::UsageModal;
    let is_stale = app.usage_data.is_none()
        || app
            .usage_fetched_at
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(30));
    if is_stale && !app.usage_loading {
        trigger_usage_fetch(app);
    }
}

fn trigger_usage_fetch(app: &mut AppState) {
    if let Some(tx) = app.ui_tx.clone() {
        app.usage_loading = true;
        app.usage_error = None;
        let is_demo = app.is_demo;
        tokio::spawn(async move {
            let res = fetch_agy_usage(is_demo).await;
            let _ = tx.send(UiAsyncEvent::UsageLoaded(res));
        });
    } else if app.is_demo || app.usage_data.is_none() {
        app.usage_loading = false;
        app.usage_error = None;
        app.usage_data = Some(mock_usage_data());
        app.usage_fetched_at = Some(std::time::Instant::now());
    }
}

pub(super) fn open_settings_modal(app: &mut AppState) {
    app.reload_agy_settings();
    app.modal = ActiveModal::SettingsModal;
}

fn handle_settings_modal_key(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.modal = ActiveModal::None,
        KeyCode::Up | KeyCode::Char('k') => {
            app.settings_selected = app.settings_selected.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.settings_selected = (app.settings_selected + 1).min(setting_rows(app).len() - 1);
        }
        KeyCode::Char('e') => {
            if let Some(path) = app.orch_settings_path.clone() {
                app.job = Some(Job::Edit(path, None));
            }
        }
        KeyCode::Char('r') => refresh_settings_list(app),
        KeyCode::Left | KeyCode::Char('h') => apply_setting_step(app, false),
        KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ' | 'l') => apply_setting_step(app, true),
        _ => {}
    }
}

/// Download the list of settings Google publishes for agy.
fn refresh_settings_list(app: &mut AppState) {
    let (Some(tx), Some(path)) = (app.ui_tx.clone(), app.settings_schema_path.clone()) else {
        return;
    };
    app.set_toast("Asking Google for the current list…");
    tokio::spawn(async move {
        let res = async {
            let out = tokio::process::Command::new("curl")
                .args(["-fsSL", "--max-time", "20", agy_settings::SCHEMA_URL])
                .stdin(std::process::Stdio::null())
                .output()
                .await
                .map_err(|_| "curl is not installed".to_string())?;
            let raw = String::from_utf8_lossy(&out.stdout);
            if !out.status.success() || agy_settings::parse_schema(&raw).is_none() {
                return Err("no usable answer from antigravity.google".to_string());
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, raw.as_bytes()).map_err(|e| e.to_string())
        }
        .await;
        let _ = tx.send(UiAsyncEvent::SettingsListRefreshed(res));
    });
}

fn apply_setting_step(app: &mut AppState, forward: bool) {
    let rows = setting_rows(app);
    match rows[app.settings_selected.min(rows.len() - 1)] {
        SettingRow::Model => app.open_model_picker(""),
        SettingRow::Agy(i) => step_agy_setting(app, i, forward),
        SettingRow::Glass => app.toggle_glass(),
        SettingRow::Theme => app.open_theme_picker(),
        SettingRow::DiffStyle => {
            app.diff_style = app.diff_style.toggle();
            app.config.ui.diff_style = app.diff_style;
            app.save_config();
        }
        SettingRow::LineNumbers => {
            app.config.ui.show_line_numbers = !app.config.ui.show_line_numbers;
            app.save_config();
            app.render_dirty = true;
        }
        SettingRow::Vim => app.toggle_vim_mode(),
    }
}

fn step_agy_setting(app: &mut AppState, index: usize, forward: bool) {
    let spec = app.agy_settings.specs[index].clone();
    let Some(value) = app.agy_settings.stepped(&spec, forward) else {
        app.set_toast("Press e to edit this one in settings.json");
        return;
    };
    if let Some(path) = &app.orch_settings_path
        && let Err(e) = write_settings(path, &[(&spec.key, value.clone())])
    {
        app.set_toast(format!("Not saved: {e}"));
        return;
    }
    app.agy_settings.values.insert(spec.key, value);
}

fn jump_prompt(app: &mut AppState, forward: bool) {
    if app.prompt_line_offsets.is_empty() {
        return;
    }
    app.conv_follow_tail = false;
    if forward {
        if let Some(&target) = app
            .prompt_line_offsets
            .iter()
            .find(|&&off| off > app.conv_scroll + 1)
        {
            app.conv_scroll = target;
        }
    } else if let Some(&target) = app
        .prompt_line_offsets
        .iter()
        .rev()
        .find(|&&off| off < app.conv_scroll)
    {
        app.conv_scroll = target;
    }
}

fn copy_latest_code_block(app: &mut AppState) {
    if let Some(cb) = app.code_blocks.last() {
        copy_to_clipboard(&cb.code);
        let line_count = cb.code.lines().count().max(1);
        app.set_toast(format!(
            "Copied {} code block #{} ({line_count} lines)",
            cb.language, cb.index
        ));
    } else {
        app.set_toast("No code block to copy");
    }
}

pub(super) fn open_diff_inspector(app: &mut AppState) {
    if app.changed_files.is_empty() {
        app.set_toast("No file diffs in this session yet");
        return;
    }
    let file_idx = if app.focus == Focus::Sidebar && app.sidebar_tab == SidebarTab::Files {
        app.sidebar_selected.min(app.changed_files.len() - 1)
    } else if app.focus == Focus::Sidebar && app.sidebar_selected < app.tool_calls.len() {
        let tc = &app.tool_calls[app.sidebar_selected];
        app.changed_files
            .iter()
            .position(|f| f.tool_call_id == tc.id)
            .or_else(|| {
                app.changed_files
                    .iter()
                    .position(|f| tc.locations.iter().any(|loc| loc == &f.path))
            })
            .unwrap_or(0)
    } else {
        app.sidebar_selected
            .saturating_sub(app.tool_calls.len())
            .min(app.changed_files.len() - 1)
    };
    app.diff_selected_file = file_idx;
    app.diff_scroll = 0;
    app.diff_inspector_open = true;
    app.focus = Focus::DiffInspector;
}

impl AppState {
    pub fn sidebar_item_count(&self) -> usize {
        self.tool_calls.len() + self.changed_files.len()
    }
}

fn step_theme_picker(app: &mut AppState, down: bool) {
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
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.cancel_theme_picker(),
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
            ThemePickerPane::Right => app.commit_theme_picker(),
        },
        KeyCode::Char('g') => {
            app.config.theme.glass = !app.config.theme.glass;
            if matches!(app.theme_picker_category, 1..=3) {
                app.theme_picker_item = if app.config.theme.glass { 0 } else { 1 };
            }
            app.reload_theme();
        }
        KeyCode::Up | KeyCode::Char('k') => step_theme_picker(app, false),
        KeyCode::Down | KeyCode::Char('j') => step_theme_picker(app, true),
        _ => {}
    }
}
