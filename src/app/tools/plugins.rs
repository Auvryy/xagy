//! `/plugins`: browse, install, toggle, validate, and review hooks of agy plugins.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::Value;

use crate::app::agy_data::run_agy;
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::state::AppState;
use crate::app::tools::{Question, Tool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginHook {
    pub event: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub name: String,
    pub marketplace: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub needs_review: bool,
    pub hooks: Vec<PluginHook>,
}

impl PluginEntry {
    pub fn qualified_id(&self) -> String {
        if self.marketplace.is_empty() {
            self.name.clone()
        } else {
            format!("{}@{}", self.name, self.marketplace)
        }
    }
}

/// Pending plugin action waiting for explicit `y` hook-review approval (matches agy 1.6.4).
#[derive(Debug, Clone)]
pub struct PendingHookReview {
    pub target: String,
    pub is_install: bool,
    pub hooks: Vec<PluginHook>,
}

/// Parse `agy plugin list --json` output.
pub fn parse_plugin_list_json(raw: &str) -> Option<Vec<PluginEntry>> {
    let val: Value = serde_json::from_str(raw.trim()).ok()?;
    let arr = val
        .as_array()
        .or_else(|| val.get("plugins").and_then(Value::as_array))?;
    let mut out = Vec::new();
    for item in arr {
        let str_of = |keys: &[&str]| -> String {
            for k in keys {
                if let Some(s) = item.get(*k).and_then(Value::as_str)
                    && !s.is_empty()
                {
                    return s.to_string();
                }
            }
            String::new()
        };
        let name = str_of(&["name", "id"]);
        if name.is_empty() {
            continue;
        }
        let marketplace = str_of(&["marketplace", "source"]);
        let version = str_of(&["version"]);
        let description = str_of(&["description"]);
        let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let needs_review = item
            .get("needsReview")
            .or_else(|| item.get("needs_review"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut hooks = Vec::new();
        if let Some(harr) = item.get("hooks").and_then(Value::as_array) {
            for h in harr {
                let event = h
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or("Hook")
                    .to_string();
                let command = h
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !command.is_empty() {
                    hooks.push(PluginHook { event, command });
                }
            }
        }
        out.push(PluginEntry {
            name,
            marketplace,
            version,
            description,
            enabled,
            needs_review,
            hooks,
        });
    }
    Some(out)
}

fn panel(plugins: &[PluginEntry], note: Option<String>) -> Panel {
    let mut panel = Panel::new(Tool::Plugins, "Plugins")
        .button("Enter toggle", super::ENTER)
        .button("i install", letter('i'))
        .button("v validate", letter('v'))
        .button("x uninstall", letter('x'))
        .button("r refresh", letter('r'))
        .button("Esc close", super::ESC);
    if let Some(n) = note {
        panel.notes.push(n);
    }
    panel.empty =
        "No plugins installed. Press i to install (name, name@marketplace, or GitHub URL).".into();
    for pl in plugins {
        let (mark, tone, status) = if pl.needs_review {
            ("!", Tone::Warning, "needs review".to_string())
        } else if pl.enabled {
            ("●", Tone::Good, "enabled".to_string())
        } else {
            ("○", Tone::Dim, "disabled".to_string())
        };
        let mut detail = status;
        if !pl.version.is_empty() {
            detail = format!("v{} · {detail}", pl.version);
        }
        if !pl.hooks.is_empty() {
            detail = format!("{detail} · {} hooks", pl.hooks.len());
        }
        let row = Row::new(pl.qualified_id(), pl.qualified_id())
            .mark(mark)
            .tone(tone)
            .detail(detail);
        panel.rows.push(row);
        if !pl.description.is_empty() {
            panel.rows.push(Row::note(format!("  {}", pl.description)));
        }
    }
    panel
}

fn hooks_review_panel(review: &PendingHookReview) -> Panel {
    let action = if review.is_install {
        "install"
    } else {
        "enable"
    };
    let mut panel = Panel::new(
        Tool::PluginHooksReview,
        format!("Review hooks before {action}: {}", review.target),
    )
    .button("y approve", letter('y'))
    .button("Esc cancel", super::ESC);
    panel.notes = vec![
        "This plugin runs shell commands via hooks. Press y to confirm (Enter will not approve)."
            .to_string(),
    ];
    for (i, h) in review.hooks.iter().enumerate() {
        panel.rows.push(
            Row::new(i.to_string(), format!("{}: {}", h.event, h.command))
                .mark("▸")
                .tone(Tone::Warning),
        );
    }
    panel.empty = "No hook commands listed. Press y to continue or Esc to cancel.".to_string();
    panel
}

pub fn open(app: &mut AppState) {
    if app.is_demo {
        if app.tools.plugins.is_empty() {
            app.tools.plugins = vec![
                PluginEntry {
                    name: "code-guard".into(),
                    marketplace: "official".into(),
                    version: "1.1.0".into(),
                    description: "Checks formatting and security hooks on tool calls".into(),
                    enabled: false,
                    needs_review: true,
                    hooks: vec![PluginHook {
                        event: "PreToolUse".into(),
                        command: "code-guard check --stdin".into(),
                    }],
                },
                PluginEntry {
                    name: "docs-helper".into(),
                    marketplace: "official".into(),
                    version: "0.4.2".into(),
                    description: "Quick documentation lookup skills".into(),
                    enabled: true,
                    needs_review: false,
                    hooks: vec![],
                },
            ];
        }
        let p = panel(&app.tools.plugins, None);
        app.show_panel(p);
        return;
    }
    let mut loading = panel(&app.tools.plugins, None);
    if loading.rows.is_empty() {
        loading.empty = "Loading plugins…".into();
    }
    app.show_panel(loading);
    load(app);
}

fn load(app: &AppState) {
    let is_demo = app.is_demo;
    app.spawn(async move {
        let res = run_agy(&["plugin".into(), "list".into(), "--json".into()], is_demo).await;
        Some(move |app: &mut AppState| {
            let note = match res {
                Ok(out) => match parse_plugin_list_json(&out) {
                    Some(list) => {
                        app.tools.plugins = list;
                        None
                    }
                    None => {
                        app.tools.plugins.clear();
                        let trimmed = out.trim();
                        if trimmed.is_empty() || trimmed.contains("No plugins") {
                            None
                        } else {
                            Some(trimmed.to_string())
                        }
                    }
                },
                Err(e) => Some(format!("Could not list plugins: {e}")),
            };
            let p = panel(&app.tools.plugins, note);
            app.refresh_panel(p);
        })
    });
}

fn apply_toggle(app: &mut AppState, id: &str, enable: bool) {
    if app.is_demo {
        if let Some(pl) = app
            .tools
            .plugins
            .iter_mut()
            .find(|p| p.qualified_id() == id)
        {
            pl.enabled = enable;
            if enable {
                pl.needs_review = false;
            }
        }
        let p = panel(&app.tools.plugins, None);
        app.show_panel(p);
        app.set_toast(format!(
            "{} `{id}`",
            if enable { "Enabled" } else { "Disabled" }
        ));
        return;
    }
    let verb = if enable { "enable" } else { "disable" };
    let target = id.to_string();
    let is_demo = app.is_demo;
    app.set_toast(format!(
        "{} `{target}`…",
        if enable { "Enabling" } else { "Disabling" }
    ));
    app.spawn(async move {
        let res = run_agy(&["plugin".into(), verb.into(), target.clone()], is_demo).await;
        Some(move |app: &mut AppState| {
            match res {
                Ok(_) => app.set_toast(format!(
                    "{} `{target}`",
                    if enable { "Enabled" } else { "Disabled" }
                )),
                Err(e) => app.set_toast(format!("Plugin {verb} failed: {e}")),
            }
            load(app);
        })
    });
}

fn run_install(app: &mut AppState, target: &str) {
    if app.is_demo {
        app.tools.plugins.push(PluginEntry {
            name: target.to_string(),
            marketplace: String::new(),
            version: "1.0.0".into(),
            description: "Installed in demo".into(),
            enabled: true,
            needs_review: false,
            hooks: vec![],
        });
        let p = panel(&app.tools.plugins, None);
        app.show_panel(p);
        app.set_toast(format!("Installed `{target}`"));
        return;
    }
    let target = target.to_string();
    let is_demo = app.is_demo;
    app.set_toast(format!("Installing `{target}`…"));
    app.spawn(async move {
        let res = run_agy(
            &["plugin".into(), "install".into(), target.clone()],
            is_demo,
        )
        .await;
        Some(move |app: &mut AppState| {
            match res {
                Ok(out) => {
                    let msg = out.lines().next().unwrap_or("Installed");
                    app.set_toast(format!("{target}: {msg}"));
                }
                Err(e) => app.set_toast(format!("Install failed: {e}")),
            }
            load(app);
        })
    });
}

pub fn handle_key(app: &mut AppState, tool: Tool, key: KeyEvent, id: Option<&str>) -> bool {
    if tool == Tool::PluginHooksReview {
        match key.code {
            // Matches agy 1.6.4: require explicit y/Y so repeated Enter cannot approve hooks.
            KeyCode::Char('y' | 'Y') => {
                if let Some(review) = app.tools.pending_hook_review.take() {
                    if review.is_install {
                        run_install(app, &review.target);
                    } else {
                        apply_toggle(app, &review.target, true);
                    }
                }
            }
            KeyCode::Esc | KeyCode::Char('n' | 'N' | 'q') => {
                app.tools.pending_hook_review = None;
                let p = panel(&app.tools.plugins, None);
                app.show_panel(p);
                app.set_toast("Cancelled hook approval");
            }
            KeyCode::Enter => {
                app.set_toast("Press y to approve plugin hooks, or Esc to cancel");
            }
            _ => return false,
        }
        return true;
    }

    match key.code {
        KeyCode::Enter | KeyCode::Char(' ') => {
            let Some(qid) = id.map(str::to_string) else {
                return true;
            };
            let Some(pl) = app
                .tools
                .plugins
                .iter()
                .find(|p| p.qualified_id() == qid)
                .cloned()
            else {
                return true;
            };
            let enable = !pl.enabled || pl.needs_review;
            if enable && (pl.needs_review || !pl.hooks.is_empty()) {
                let review = PendingHookReview {
                    target: qid,
                    is_install: false,
                    hooks: pl.hooks,
                };
                let p = hooks_review_panel(&review);
                app.tools.pending_hook_review = Some(review);
                app.show_panel(p);
                return true;
            }
            apply_toggle(app, &qid, enable);
        }
        KeyCode::Char('i') => {
            if let Some(p) = app.panel.as_mut() {
                p.ask(
                    "install",
                    "Plugin name, name@marketplace, or GitHub URL",
                    "",
                );
            }
        }
        KeyCode::Char('v') => {
            let Some(qid) = id.map(str::to_string) else {
                return true;
            };
            if app.is_demo {
                app.set_toast(format!("Validated `{qid}`: OK"));
                return true;
            }
            let is_demo = app.is_demo;
            app.set_toast(format!("Validating `{qid}`…"));
            app.spawn(async move {
                let res =
                    run_agy(&["plugin".into(), "validate".into(), qid.clone()], is_demo).await;
                Some(move |app: &mut AppState| match res {
                    Ok(out) => app.open_info(
                        &format!("Plugin validation: {qid}"),
                        out.lines().map(str::to_string).collect(),
                    ),
                    Err(e) => app.set_toast(format!("Validate failed: {e}")),
                })
            });
        }
        KeyCode::Char('x') => {
            if let Some(qid) = id {
                let msg = format!("Uninstall plugin `{qid}`?");
                super::ask(
                    app,
                    Question::UninstallPlugin(qid.to_string()),
                    "Uninstall plugin?",
                    &[&msg],
                    "Uninstall",
                );
            }
        }
        KeyCode::Char('r') => {
            if !app.is_demo {
                app.set_toast("Refreshing plugins…");
                load(app);
            }
        }
        _ => return false,
    }
    true
}

pub fn typed(app: &mut AppState, purpose: &str, text: &str) {
    if purpose == "install" {
        let target = text.trim();
        if !target.is_empty() {
            run_install(app, target);
        }
    }
}

pub fn uninstall(app: &mut AppState, id: &str) {
    if app.is_demo {
        app.tools.plugins.retain(|p| p.qualified_id() != id);
        let p = panel(&app.tools.plugins, None);
        app.refresh_panel(p);
        app.set_toast(format!("Uninstalled `{id}`"));
        return;
    }
    let target = id.to_string();
    let is_demo = app.is_demo;
    app.spawn(async move {
        let res = run_agy(
            &["plugin".into(), "uninstall".into(), target.clone()],
            is_demo,
        )
        .await;
        Some(move |app: &mut AppState| {
            match res {
                Ok(_) => app.set_toast(format!("Uninstalled `{target}`")),
                Err(e) => app.set_toast(format!("Uninstall failed: {e}")),
            }
            load(app);
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plugin_list_json_with_hooks_and_review_flag() {
        let raw = r#"[
            {
                "name": "sec-hooks",
                "marketplace": "official",
                "version": "1.2.0",
                "description": "Security checks",
                "enabled": false,
                "needsReview": true,
                "hooks": [
                    { "event": "PreToolUse", "command": "sec-hooks check" }
                ]
            }
        ]"#;
        let list = parse_plugin_list_json(raw).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].qualified_id(), "sec-hooks@official");
        assert!(list[0].needs_review);
        assert_eq!(list[0].hooks.len(), 1);
        assert_eq!(list[0].hooks[0].event, "PreToolUse");
    }
}
