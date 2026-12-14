//! `/settings`: what xagy and agy can be set to.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::app::agy_settings::{self, SettingKind, SettingSpec, update_json};
use crate::app::panel::{Panel, Row, key, letter};
use crate::app::state::{AppState, Job, UiAsyncEvent};
use crate::app::tools::{ESC, Tool};

/// In front of the name of one of agy's settings.
const AGY: &str = "agy:";

pub fn open(app: &mut AppState) {
    app.reload_agy_settings();
    let panel = panel(app);
    app.show_panel(panel);
}

fn panel(app: &AppState) -> Panel {
    let on_off = |on: bool| if on { "on" } else { "off" };
    let ui = &app.config.ui;
    let settings = &app.agy_settings;
    let mut rows = vec![Row::heading("agy")];
    rows.push(
        Row::new("model", "Model")
            .detail(app.current_model_label())
            .help("Alt+M opens the list from anywhere"),
    );
    // The others only change agy's own screen
    for spec in settings.specs.iter().filter(|s| !s.agy_screen_only()) {
        rows.push(
            Row::new(format!("{AGY}{}", spec.key), &spec.label)
                .detail(settings.display(spec))
                .help(&spec.help),
        );
    }
    rows.push(Row::heading("xagy"));
    rows.push(
        Row::new("theme", "Theme")
            .detail(app.config.theme.display_label())
            .help("Alt+T opens the list from anywhere"),
    );
    let bg_value = if app.palette.glass {
        format!("{} (glass is on)", app.config.theme.background_label())
    } else {
        app.config.theme.background_label()
    };
    for (id, text, value, help) in [
        (
            "glass",
            "Transparent background",
            on_off(app.palette.glass).to_string(),
            "Show the terminal's own background (Ctrl+G)",
        ),
        (
            "background",
            "Solid background",
            bg_value,
            "Color when transparent background is off · ←→ cycle · Enter type #hex",
        ),
        (
            "panels",
            "Side panels",
            on_off(app.sidebar_open).to_string(),
            "Tab shows or hides them at any time (remembered across restarts)",
        ),
        (
            "diff",
            "Diff style",
            ui.diff_style.label().to_string(),
            "Old and new below each other, or side by side",
        ),
        (
            "numbers",
            "Code line numbers",
            on_off(ui.show_line_numbers).to_string(),
            "In front of code in the chat",
        ),
        (
            "thinking",
            "Expand thinking",
            on_off(ui.expand_thinking_by_default).to_string(),
            "Show all of agy's thinking in the chat",
        ),
        (
            "vim",
            "Vim mode",
            on_off(ui.vim_mode).to_string(),
            "Vim keys in the prompt and the chat",
        ),
    ] {
        rows.push(Row::new(id, text).detail(value).help(help));
    }
    rows.push(Row::heading("Notifications"));
    let notif = &app.config.notifications;
    for (id, text, value, help) in [
        (
            "notif_mode",
            "Delivery",
            notif.mode.label(),
            "auto (desktop/terminal), desktop, terminal, bell, or off",
        ),
        (
            "notif_when",
            "Notify when",
            notif.when.label(),
            "Only when the terminal is unfocused, or always",
        ),
        (
            "notif_preview",
            "Message preview",
            on_off(notif.preview),
            "Include what agy finished or asked in the notification",
        ),
        (
            "notif_bell",
            "Terminal bell",
            on_off(notif.bell),
            "Ring the terminal bell alongside notifications",
        ),
        (
            "notif_test",
            "Test notification",
            "Enter to send",
            "Send a sample notification right now",
        ),
    ] {
        rows.push(Row::new(id, text).detail(value).help(help));
    }
    let mut panel = Panel::new(Tool::Settings, "Settings")
        .button("←→ change", key(KeyCode::Right))
        .button("/ search", letter('/'))
        .button("e open file", letter('e'))
        .button("r update list", letter('r'))
        .button("Esc close", ESC);
    panel.rows = rows;
    panel
}

pub fn refresh(app: &mut AppState) {
    let panel = panel(app);
    app.refresh_panel(panel);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: Option<&str>) -> bool {
    let forward = match key.code {
        KeyCode::Left | KeyCode::Char('h') => false,
        KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ' | 'l') => true,
        KeyCode::Char('e') => {
            if let Some(path) = app.orch_settings_path.clone() {
                app.job = Some(Job::Edit(path, None));
            }
            return true;
        }
        KeyCode::Char('r') => {
            update_list(app);
            return true;
        }
        _ => return false,
    };
    match id {
        Some("model") => {
            app.open_model_picker("");
            return true;
        }
        Some("theme") => {
            app.open_theme_picker();
            return true;
        }
        Some("glass") => app.toggle_glass(),
        Some("background") => {
            if key.code == KeyCode::Enter {
                if let Some(panel) = app.panel.as_mut() {
                    panel.ask(
                        "xagy:background",
                        "Solid background (#rrggbb or preset name)",
                        &app.config.theme.background,
                    );
                }
                return true;
            }
            app.cycle_solid_background(forward);
            app.save_config();
        }
        Some("panels") => {
            app.sidebar_open = !app.sidebar_open;
            if app.sidebar_open && !app.show_inspector && !app.show_activity {
                app.show_inspector = true;
                app.show_activity = true;
            }
            app.leave_hidden_sidebar();
            app.save_sidebar_state();
        }
        Some("diff") => {
            app.diff_style = app.diff_style.toggle();
            app.config.ui.diff_style = app.diff_style;
            app.save_config();
        }
        Some("numbers") => {
            app.config.ui.show_line_numbers = !app.config.ui.show_line_numbers;
            app.render_dirty = true;
            app.save_config();
        }
        Some("thinking") => app.toggle_all_thinking(),
        Some("vim") => app.toggle_vim_mode(),
        Some("notif_mode") => {
            app.config.notifications.mode = app.config.notifications.mode.step(forward);
            app.save_config();
        }
        Some("notif_when") => {
            app.config.notifications.when = app.config.notifications.when.toggle();
            app.save_config();
        }
        Some("notif_preview") => {
            app.config.notifications.preview = !app.config.notifications.preview;
            app.save_config();
        }
        Some("notif_bell") => {
            app.config.notifications.bell = !app.config.notifications.bell;
            app.save_config();
        }
        Some("notif_test") => {
            app.send_test_notification();
            app.set_toast("Sent test notification");
            return true;
        }
        Some(id) => {
            let Some(spec) = find(app, id) else {
                return false;
            };
            match app.agy_settings.stepped(&spec, forward) {
                // Enter on a free text types it
                Some(value) if key.code != KeyCode::Enter || !spec.is_text() => {
                    save(app, &spec, Some(value));
                }
                _ => {
                    let now = match app.agy_settings.get(&spec.key) {
                        Value::String(s) => s,
                        Value::Null => String::new(),
                        other => other.to_string(),
                    };
                    if let Some(panel) = app.panel.as_mut() {
                        panel.ask(&spec.key, &spec.label, &now);
                    }
                    return true;
                }
            }
        }
        None => return false,
    }
    refresh(app);
    true
}

fn find(app: &AppState, id: &str) -> Option<SettingSpec> {
    let key = id.strip_prefix(AGY)?;
    let mut specs = app.agy_settings.specs.iter();
    specs.find(|s| s.key == key).cloned()
}

pub fn typed(app: &mut AppState, key: &str, text: &str) {
    if key == "xagy:background" {
        let trimmed = text.trim();
        let next = if trimmed.is_empty() {
            crate::config::BackgroundSpec::Preset(crate::config::BackgroundPreset::Auto)
        } else {
            let Some(spec) = crate::config::parse_background_spec(trimmed) else {
                app.set_toast(
                    "Enter a #rrggbb hex color or preset (e.g. midnight, black, paper, auto)",
                );
                return;
            };
            spec
        };
        app.config.theme.background = next.canonical_string();
        if !matches!(
            next,
            crate::config::BackgroundSpec::Preset(crate::config::BackgroundPreset::Auto)
        ) {
            if app.config.theme.mode == crate::config::ThemeMode::Ansi {
                app.config.theme.mode = crate::config::ThemeMode::Dark;
            }
            app.config.theme.glass = false;
        }
        app.reload_theme();
        app.save_config();
        app.set_toast(format!("Background: {}", next.display_label()));
        refresh(app);
        return;
    }
    let Some(spec) = find(app, &format!("{AGY}{key}")) else {
        return;
    };
    let text = text.trim();
    let value = match (text.is_empty(), &spec.kind) {
        (true, _) => None,
        (false, SettingKind::Number) => {
            match serde_json::from_str(text).ok().filter(Value::is_number) {
                Some(number) => Some(number),
                None => {
                    app.set_toast("This has to be a number");
                    return;
                }
            }
        }
        _ => Some(json!(text)),
    };
    save(app, &spec, value);
    refresh(app);
}

/// Write one of agy's settings. None goes back to agy's default.
fn save(app: &mut AppState, spec: &SettingSpec, value: Option<Value>) {
    let change = |map: &mut serde_json::Map<String, Value>| match &value {
        Some(value) => {
            map.insert(spec.key.clone(), value.clone());
        }
        None => {
            map.shift_remove(&spec.key);
        }
    };
    if let Some(path) = &app.orch_settings_path
        && let Err(e) = update_json(path, change)
    {
        app.set_toast(format!("Not saved: {e}"));
        return;
    }
    change(&mut app.agy_settings.values);
}

/// Download the list of settings Google publishes for agy.
fn update_list(app: &mut AppState) {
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
            agy_settings::write_file(&path, &raw).map_err(|e| e.to_string())
        }
        .await;
        let _ = tx.send(UiAsyncEvent::SettingsListRefreshed(res));
    });
}
