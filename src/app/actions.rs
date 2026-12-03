use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};

use crate::acp::AcpBackend;
use crate::acp::protocol::PermissionDecision;
use crate::app::files::fuzzy_filter;
use crate::app::state::{ActiveModal, AppState, Focus};
use crate::ui::clipboard::copy_to_clipboard;

pub async fn handle_key_event(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // 1. Permission modal has highest priority
    if app.modal == ActiveModal::PermissionPrompt {
        handle_permission_key(app, backend, key).await;
        return;
    }

    // 2. Global shortcuts (available regardless of focus)
    if ctrl {
        match key.code {
            KeyCode::Char('c') => {
                if app.streaming {
                    if let Some(sid) = app.session_id.clone() {
                        let _ = backend.cancel(&sid).await;
                        app.set_toast("Cancelling generation...");
                    }
                } else {
                    app.should_quit = true;
                }
                return;
            }
            KeyCode::Char('p') => {
                open_session_switcher(app, backend).await;
                return;
            }
            KeyCode::Char('y') => {
                copy_latest_code_block(app);
                return;
            }
            KeyCode::Char('t') => {
                app.toggle_latest_thinking();
                return;
            }
            KeyCode::Char('v') => {
                cycle_visualizer(app);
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
            KeyCode::Char('[') => {
                jump_prompt(app, false);
                return;
            }
            KeyCode::Char(']') => {
                jump_prompt(app, true);
                return;
            }
            KeyCode::Char('m') => {
                app.open_model_picker();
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
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q')
            ) {
                app.modal = ActiveModal::None;
            }
            return;
        }
        ActiveModal::VisualizerFull => {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('v') | KeyCode::Char('q')
            ) {
                app.visualizer_mode = app.visualizer_mode.cycle();
                app.modal = ActiveModal::None;
                app.set_toast(format!("Visualizer: {}", app.visualizer_mode.label()));
            } else if key.code == KeyCode::Char('g') {
                app.toggle_glass();
            }
            return;
        }
        ActiveModal::PermissionPrompt | ActiveModal::None => {}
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
            app.sidebar_open = !app.sidebar_open;
            if !app.sidebar_open && app.focus == Focus::Sidebar {
                app.focus = Focus::Conversation;
            }
        }
        KeyCode::Char('i') => {
            app.focus = Focus::Composer;
        }
        KeyCode::Char('?') => {
            app.modal = ActiveModal::Help;
        }
        KeyCode::Char('t') => {
            app.toggle_latest_thinking();
        }
        KeyCode::Char('v') => {
            cycle_visualizer(app);
        }
        KeyCode::Char('m') => {
            app.open_model_picker();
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
                let total = app.sidebar_item_count();
                if total > 0 {
                    app.sidebar_selected = (app.sidebar_selected + 1).min(total - 1);
                }
            } else {
                app.conv_scroll = app.conv_scroll.saturating_add(1).min(app.conv_max_scroll);
                app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            if app.focus == Focus::Sidebar {
                app.sidebar_selected = app.sidebar_selected.saturating_sub(1);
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
        KeyCode::Left | KeyCode::Char('h') if app.focus == Focus::Sidebar => {
            app.focus = Focus::Conversation;
        }
        KeyCode::Right | KeyCode::Char('l')
            if app.focus == Focus::Conversation && app.sidebar_open =>
        {
            app.focus = Focus::Sidebar;
        }
        KeyCode::Esc => {
            app.focus = Focus::Composer;
        }
        _ => {}
    }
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
        let matches = fuzzy_filter(&app.composer.file_popup.query, &app.workspace_files, 10);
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
                    let row = app.composer.file_popup.trigger_row;
                    let col = app.composer.file_popup.trigger_col;
                    let replacement = format!("@{picked} ");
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
                if let Some(picked) = matches.get(app.composer.cmd_popup.selected) {
                    let row = app.composer.cmd_popup.trigger_row;
                    let col = app.composer.cmd_popup.trigger_col;
                    let replacement = format!("/{} ", picked.name);
                    app.composer.replace_trigger_span(row, col, &replacement);
                }
                app.composer.cmd_popup.active = false;
                return;
            }
            KeyCode::Enter if !shift && !alt => {
                if let Some(picked) = matches.get(app.composer.cmd_popup.selected) {
                    let name = picked.name.clone();
                    app.composer.cmd_popup.active = false;
                    if picked.is_local {
                        app.composer.clear();
                        execute_local_command(app, backend, &name).await;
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

    match key.code {
        KeyCode::Tab => {
            app.sidebar_open = !app.sidebar_open;
        }
        KeyCode::Esc => {
            app.focus = Focus::Conversation;
        }
        KeyCode::Enter if shift || alt => {
            app.composer.insert_newline();
        }
        KeyCode::Char('j') if ctrl => {
            app.composer.insert_newline();
        }
        KeyCode::Enter => {
            submit_composer(app, backend).await;
        }
        KeyCode::Backspace => {
            app.composer.backspace();
            refresh_composer_popups(app);
        }
        KeyCode::Delete => {
            app.composer.delete();
            refresh_composer_popups(app);
        }
        KeyCode::Left => app.composer.move_left(),
        KeyCode::Right => app.composer.move_right(),
        KeyCode::Up => {
            if !app.composer.move_up() && !app.composer.history.is_empty() {
                let next_idx = match app.composer.history_idx {
                    None => app.composer.history.len() - 1,
                    Some(i) => i.saturating_sub(1),
                };
                app.composer.history_idx = Some(next_idx);
                let hist = app.composer.history[next_idx].clone();
                app.composer.lines = hist.lines().map(str::to_string).collect();
                if app.composer.lines.is_empty() {
                    app.composer.lines.push(String::new());
                }
                app.composer.row = 0;
                app.composer.col = app.composer.lines[0].chars().count();
            }
        }
        KeyCode::Down => {
            app.composer.move_down();
        }
        KeyCode::Home => app.composer.col = 0,
        KeyCode::End => app.composer.col = app.composer.lines[app.composer.row].chars().count(),
        KeyCode::Char('u') if ctrl => {
            app.composer.clear();
        }
        KeyCode::Char(ch) if !ctrl && !alt => {
            app.composer.insert_char(ch);
            if ch == '@' {
                app.composer.file_popup.active = true;
                app.composer.file_popup.trigger_row = app.composer.row;
                app.composer.file_popup.trigger_col = app.composer.col - 1;
                app.composer.file_popup.query.clear();
                app.composer.file_popup.selected = 0;
                app.composer.cmd_popup.active = false;
            } else if ch == '/' && app.composer.row == 0 && app.composer.col == 1 {
                app.composer.cmd_popup.active = true;
                app.composer.cmd_popup.trigger_row = 0;
                app.composer.cmd_popup.trigger_col = 0;
                app.composer.cmd_popup.query.clear();
                app.composer.cmd_popup.selected = 0;
                app.composer.file_popup.active = false;
            } else {
                refresh_composer_popups(app);
            }
        }
        _ => {}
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
    if trimmed.is_empty() {
        return;
    }

    if let Some(cmd) = trimmed.strip_prefix('/') {
        let cmd_name = cmd.split_whitespace().next().unwrap_or("");
        if matches!(
            cmd_name,
            "model" | "mode" | "theme" | "glass" | "new" | "sessions" | "help"
        ) {
            app.composer.clear();
            execute_local_command(app, backend, cmd_name).await;
            return;
        }
    }

    let Some(sid) = app.session_id.clone() else {
        app.set_toast("No active ACP session");
        return;
    };

    app.composer.history.push(trimmed.clone());
    app.composer.clear();
    app.push_user_turn(trimmed.clone());
    app.streaming = true;

    if let Err(e) = backend.start_prompt(&sid, &trimmed).await {
        app.streaming = false;
        app.set_toast(format!("Send failed: {e}"));
    }
}

async fn execute_local_command(app: &mut AppState, backend: &Arc<dyn AcpBackend>, name: &str) {
    match name {
        "model" => {
            app.open_model_picker();
        }
        "mode" => {
            app.picker_selected = app
                .current_mode_id
                .as_ref()
                .and_then(|id| app.modes.iter().position(|m| &m.id == id))
                .unwrap_or(0);
            app.modal = ActiveModal::ModePicker;
        }
        "theme" => {
            app.cycle_theme_mode();
        }
        "glass" => {
            app.toggle_glass();
        }
        "sessions" => {
            open_session_switcher(app, backend).await;
        }
        "help" => {
            app.modal = ActiveModal::Help;
        }
        "new" => match backend.new_session(&app.cwd).await {
            Ok(init) => {
                app.apply_session_init(init, true);
                app.session_title = "New Session".to_string();
                app.set_toast("Started new session");
            }
            Err(e) => app.set_toast(format!("New session failed: {e}")),
        },
        _ => {}
    }
}

async fn open_session_switcher(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    match backend.list_sessions(&app.cwd).await {
        Ok(list) => {
            app.session_list = list;
            app.session_query.clear();
            app.session_selected = 0;
            app.modal = ActiveModal::SessionSwitcher;
        }
        Err(e) => app.set_toast(format!("Failed to list sessions: {e}")),
    }
}

async fn handle_session_switcher_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
) {
    let filtered_ids: Vec<String> = app
        .filtered_sessions()
        .into_iter()
        .map(|s| s.session_id.clone())
        .collect();
    let total_rows = filtered_ids.len() + 1; // +1 for "+ New Session"

    match key.code {
        KeyCode::Esc => {
            app.modal = ActiveModal::None;
        }
        KeyCode::Up => {
            app.session_selected = app.session_selected.saturating_sub(1);
        }
        KeyCode::Down => {
            if total_rows > 0 {
                app.session_selected = (app.session_selected + 1).min(total_rows - 1);
            }
        }
        KeyCode::Backspace => {
            app.session_query.pop();
            app.session_selected = 0;
        }
        KeyCode::Enter => {
            if app.session_selected == 0 {
                match backend.new_session(&app.cwd).await {
                    Ok(init) => {
                        app.apply_session_init(init, true);
                        app.session_title = "New Session".to_string();
                        app.modal = ActiveModal::None;
                        app.set_toast("Started new session");
                    }
                    Err(e) => app.set_toast(format!("Failed: {e}")),
                }
            } else if let Some(sid) = filtered_ids.get(app.session_selected - 1) {
                let title = app
                    .session_list
                    .iter()
                    .find(|s| &s.session_id == sid)
                    .and_then(|s| s.title.clone())
                    .unwrap_or_else(|| sid.clone());
                app.turns.clear();
                app.tool_calls.clear();
                app.tool_index.clear();
                app.changed_files.clear();
                app.prompt_count = 0;
                app.conv_scroll = 0;
                match backend.load_session(sid, &app.cwd).await {
                    Ok(init) => {
                        app.apply_session_init(init, false);
                        app.session_title = title;
                        app.modal = ActiveModal::None;
                        app.set_toast("Session loaded");
                    }
                    Err(e) => app.set_toast(format!("Load failed: {e}")),
                }
            }
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.session_query.push(c);
            app.session_selected = 0;
        }
        _ => {}
    }
}

async fn handle_model_picker_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let fam_count = app.model_families.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.modal = ActiveModal::None,
        KeyCode::Up | KeyCode::Char('k') => {
            app.model_picker_family = app.model_picker_family.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if fam_count > 0 {
                app.model_picker_family = (app.model_picker_family + 1).min(fam_count - 1);
            }
        }
        KeyCode::Left | KeyCode::Char('h') => {
            if let Some(var_idx) = app.model_picker_variants.get_mut(app.model_picker_family) {
                *var_idx = var_idx.saturating_sub(1);
            }
        }
        KeyCode::Right | KeyCode::Char('l') => {
            if let Some(fam) = app.model_families.get(app.model_picker_family)
                && !fam.variants.is_empty()
                && let Some(var_idx) = app.model_picker_variants.get_mut(app.model_picker_family)
            {
                *var_idx = (*var_idx + 1).min(fam.variants.len() - 1);
            }
        }
        KeyCode::Tab => {
            if let Some(fam) = app.model_families.get(app.model_picker_family)
                && !fam.variants.is_empty()
                && let Some(var_idx) = app.model_picker_variants.get_mut(app.model_picker_family)
            {
                *var_idx = (*var_idx + 1) % fam.variants.len();
            }
        }
        KeyCode::Enter => {
            if let (Some(sid), Some(fam)) = (
                app.session_id.clone(),
                app.model_families.get(app.model_picker_family),
            ) {
                let var_idx = app
                    .model_picker_variants
                    .get(app.model_picker_family)
                    .copied()
                    .unwrap_or(0);
                if let Some(variant) = fam.variants.get(var_idx).cloned() {
                    match backend.set_model(&sid, &variant.model_id).await {
                        Ok(()) => {
                            app.current_model_id = Some(variant.model_id);
                            app.set_toast(format!("Model: {}", variant.full_name));
                        }
                        Err(e) => app.set_toast(format!("Model switch failed: {e}")),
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
        app.pending_permission = None;
        app.modal = ActiveModal::None;
    }
}

pub fn handle_mouse_event(app: &mut AppState, mouse: MouseEvent) {
    match mouse.kind {
        MouseEventKind::ScrollUp => match app.modal {
            ActiveModal::ModelPicker => {
                app.model_picker_family = app.model_picker_family.saturating_sub(1);
            }
            ActiveModal::SessionSwitcher => {
                app.session_selected = app.session_selected.saturating_sub(1);
            }
            ActiveModal::ModePicker => {
                app.picker_selected = app.picker_selected.saturating_sub(1);
            }
            _ => {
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
                if !app.model_families.is_empty() {
                    app.model_picker_family =
                        (app.model_picker_family + 1).min(app.model_families.len() - 1);
                }
            }
            ActiveModal::SessionSwitcher => {
                let total = app.filtered_sessions().len() + 1;
                if total > 0 {
                    app.session_selected = (app.session_selected + 1).min(total - 1);
                }
            }
            ActiveModal::ModePicker => {
                if !app.modes.is_empty() {
                    app.picker_selected = (app.picker_selected + 1).min(app.modes.len() - 1);
                }
            }
            _ => {
                if app.diff_inspector_open {
                    app.diff_scroll = app.diff_scroll.saturating_add(3).min(app.diff_max_scroll);
                } else {
                    app.conv_scroll = app.conv_scroll.saturating_add(3).min(app.conv_max_scroll);
                    app.conv_follow_tail = app.conv_scroll >= app.conv_max_scroll;
                }
            }
        },
        _ => {}
    }
}

fn cycle_visualizer(app: &mut AppState) {
    app.visualizer_mode = app.visualizer_mode.cycle();
    if app.visualizer_mode == crate::config::VisualizerMode::Full {
        app.modal = ActiveModal::VisualizerFull;
    } else if app.modal == ActiveModal::VisualizerFull {
        app.modal = ActiveModal::None;
    }
    app.set_toast(format!("Visualizer: {}", app.visualizer_mode.label()));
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

fn open_diff_inspector(app: &mut AppState) {
    if app.changed_files.is_empty() {
        app.set_toast("No file diffs in this session yet");
        return;
    }
    let file_idx = if app.focus == Focus::Sidebar && app.sidebar_selected < app.tool_calls.len() {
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
