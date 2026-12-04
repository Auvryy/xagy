//! `/permissions`: rules for what agy may do without asking.

use std::path::PathBuf;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use crate::acp::AcpBackend;
use crate::acp::protocol::PermissionRequest;
use crate::app::agy_settings::{read_settings, update_json};
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::run_command::report_error;
use crate::app::state::AppState;
use crate::app::tools::Tool;

const ACTIONS: &[&str] = &[
    "command",
    "read_file",
    "write_file",
    "read_url",
    "execute_url",
    "download_url",
    "mcp",
    "unsandboxed",
];
/// Name in the files, title, and key that adds one.
const LISTS: &[(&str, &str)] = &[
    ("deny", "Never allowed"),
    ("ask", "Ask every time"),
    ("allow", "Always allowed"),
];

/// Where a rule applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// All conversations.
    Shared,
    Project,
    /// Only agy's own screen. `agy acp` does not read these.
    Terminal,
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Project => "project",
            Self::Terminal => "terminal",
        }
    }
}

#[derive(Debug, Default)]
pub struct Permissions {
    /// agy's project of this conversation, as agy sent it.
    project: Option<Value>,
}

/// Where the rules for all conversations are. None in the demo.
fn shared_file(app: &AppState) -> Option<PathBuf> {
    Some(super::gemini_folder(app)?.join("config/config.json"))
}

/// `npm test` → `command(npm test)`. Says what is wrong if it cannot be a rule.
fn rule(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Type a rule, such as command(npm test)".to_string());
    }
    let action = text.split('(').next().unwrap_or("");
    let shaped = text.ends_with(')') && text.len() > action.len() + 2;
    if shaped && ACTIONS.contains(&action) {
        return Ok(text.to_string());
    }
    let named = action.contains('_') && text.contains('(');
    if named || ACTIONS.contains(&text) {
        return Err(format!("Write it as {}(…)", ACTIONS.join("(…), ")));
    }
    Ok(format!("command({text})"))
}

fn strings(value: &Value) -> Vec<String> {
    let items = value.as_array().into_iter().flatten();
    items
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

pub async fn open(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    if shared_file(app).is_none() {
        app.set_toast("Not available in the demo");
        return;
    }
    app.tools.permissions.project = None;
    if let Some(id) = app.session_id.clone() {
        let request = json!({ "conversationId": id });
        if let Ok(answer) = backend.api("GetConversationMetadata", request).await
            && let Some(id) = answer["metadata"]["projectId"].as_str()
            && let Ok(answer) = backend.api("ReadProject", json!({ "id": id })).await
        {
            app.tools.permissions.project = Some(answer["project"].clone());
        }
    }
    show(app);
}

fn show(app: &mut AppState) {
    let mut panel = Panel::new(Tool::Permissions, "Permissions")
        .button("a allow", letter('a'))
        .button("n never", letter('n'))
        .button("s ask", letter('s'))
        .button("e edit", letter('e'))
        .button("x remove", letter('x'));
    let project = app.tools.permissions.project.clone().unwrap_or_default();
    let default = matches!(
        project["id"].as_str(),
        None | Some("default-cli-project" | "outside-of-project")
    );
    if !default {
        panel = panel.button("p add to project", letter('p'));
    }
    panel = panel.button("Esc close", super::ESC);

    let mut shared = Value::Null;
    match shared_file(app).map(|f| read_settings(&f)) {
        Some(Ok(root)) => {
            shared = root
                .get("userSettings")
                .map_or(Value::Null, |u| u["globalPermissionGrants"].clone());
        }
        Some(Err(e)) => panel.notes.push(e.to_string()),
        None => {}
    }
    let terminal = app.agy_settings.values.get("permissions").cloned();
    let mut scopes = vec![(Scope::Shared, String::new(), shared)];
    if !default {
        let name = project["name"].as_str().unwrap_or("this project");
        let grants = project["permissionGrants"]["permissionGrants"].clone();
        scopes.push((Scope::Project, format!(" in {name}"), grants));
    }
    scopes.push((
        Scope::Terminal,
        " on agy's own screen, not in xagy (c copies a rule)".to_string(),
        terminal.unwrap_or_default(),
    ));
    for (scope, place, grants) in scopes {
        for (list, title) in LISTS {
            let rules = strings(&grants[*list]);
            if rules.is_empty() {
                continue;
            }
            panel.rows.push(Row::heading(format!("{title}{place}")));
            for rule in rules {
                let row = Row::new(format!("{}:{list}:{rule}", scope.name()), rule);
                panel.rows.push(match (scope, *list) {
                    (Scope::Terminal, _) => row.tone(Tone::Dim),
                    (_, "deny") => row.tone(Tone::Bad),
                    (_, "ask") => row.tone(Tone::Warning),
                    _ => row,
                });
            }
        }
    }
    panel.empty = "No rules yet. agy asks by its permission setting (/settings). Press a and type a command, such as npm test, to allow it without asking.".to_string();
    app.show_panel(panel);
}

/// Add or remove a rule. A rule is only ever in one list.
async fn change(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    scope: &str,
    remove: Option<&str>,
    add: Option<(&str, &str)>,
) -> bool {
    let edit = |grants: &mut Value| {
        if !grants.is_object() {
            *grants = json!({});
        }
        for (list, _) in LISTS {
            let mut rules = strings(&grants[*list]);
            let before = rules.clone();
            let here = add.filter(|(l, _)| l == list).map(|(_, r)| r.to_string());
            let at = remove.and_then(|r| rules.iter().position(|x| x == r));
            match (at, here) {
                // Editing keeps the place in the list
                (Some(i), Some(new)) => rules[i] = new,
                (Some(i), None) => {
                    rules.remove(i);
                }
                (None, Some(new)) => rules.push(new),
                (None, None) => {}
            }
            if let Some((_, r)) = add.filter(|(l, _)| l != list) {
                rules.retain(|x| x != r);
            }
            let mut seen = std::collections::HashSet::new();
            rules.retain(|r| seen.insert(r.clone()));
            if rules != before {
                grants[*list] = json!(rules);
            }
        }
    };
    let result = match scope {
        "project" => {
            let mut project = app.tools.permissions.project.clone().unwrap_or_default();
            if !project["permissionGrants"].is_object() {
                project["permissionGrants"] = json!({});
            }
            edit(&mut project["permissionGrants"]["permissionGrants"]);
            let saved = backend
                .api("UpdateProject", json!({ "project": project }))
                .await;
            saved.map(|_| app.tools.permissions.project = Some(project))
        }
        "terminal" => {
            let path = app.orch_settings_path.clone().unwrap_or_default();
            let saved = update_json(&path, |root| {
                edit(root.entry("permissions").or_insert(json!({})));
            });
            app.reload_agy_settings();
            saved.map_err(Into::into)
        }
        _ => {
            let path = shared_file(app).unwrap_or_default();
            update_json(&path, |root| {
                let user = root.entry("userSettings").or_insert(json!({}));
                if !user.is_object() {
                    *user = json!({});
                }
                edit(&mut user["globalPermissionGrants"]);
            })
            .map_err(Into::into)
        }
    };
    if let Err(e) = result {
        report_error(app, "Not saved", &e);
        return false;
    }
    true
}

pub async fn handle_key(
    app: &mut AppState,
    backend: &Arc<dyn AcpBackend>,
    key: KeyEvent,
    id: Option<&str>,
) -> bool {
    let mut parts = id.unwrap_or("").splitn(3, ':');
    let (scope, list, old) = (parts.next(), parts.next(), parts.next());
    let new = match key.code {
        KeyCode::Char('a') => Some(("shared", "allow", "Allow without asking")),
        KeyCode::Char('n') => Some(("shared", "deny", "Never allow")),
        KeyCode::Char('s') => Some(("shared", "ask", "Ask every time")),
        KeyCode::Char('p') => Some(("project", "allow", "Allow in this project")),
        _ => None,
    };
    if let (Some((scope, list, label)), Some(p)) = (new, app.panel.as_mut()) {
        p.ask(&format!("{scope}:{list}:"), label, "");
        p.notes = vec![
            "A command, such as npm test, also covers what follows it. Other rules: read_file(/path), write_file(/path), read_url(example.com), mcp(server/tool). * means all.".to_string(),
        ];
        return true;
    }
    let (Some(scope), Some(list), Some(old)) = (scope, list, old) else {
        return false;
    };
    match key.code {
        KeyCode::Char('e') | KeyCode::Enter => {
            if let Some(p) = app.panel.as_mut() {
                p.ask(&format!("{scope}:{list}:{old}"), "Rule", old);
            }
        }
        KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace => {
            if change(app, backend, scope, Some(old), None).await {
                app.set_toast(format!("Removed {old}"));
            }
            show(app);
        }
        KeyCode::Char('c') if scope == "terminal" => {
            if change(app, backend, "shared", None, Some((list, old))).await {
                app.set_toast(format!("{old} works in xagy too now"));
            }
            show(app);
        }
        _ => return false,
    }
    true
}

pub async fn typed(app: &mut AppState, backend: &Arc<dyn AcpBackend>, purpose: &str, text: &str) {
    let mut parts = purpose.splitn(3, ':');
    let scope = parts.next().unwrap_or("shared");
    let list = parts.next().unwrap_or("ask");
    let old = parts.next().filter(|o| !o.is_empty());
    match rule(text) {
        Ok(rule) => {
            if change(app, backend, scope, old, Some((list, &rule))).await {
                app.set_toast(format!("Saved {rule}"));
            }
            show(app);
        }
        Err(reason) => {
            app.set_toast(reason);
            if let Some(p) = app.panel.as_mut() {
                p.ask(purpose, "Rule", text);
            }
        }
    }
}

/// The rule that would cover a request from now on. None if it would not be clear what it covers.
pub fn rule_for(request: &PermissionRequest) -> Option<String> {
    let call = request.tool_call.as_ref()?;
    let input = call.raw_input.as_ref()?;
    let text = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| input[*n].as_str())
            .map(|t| t.trim().to_string())
    };
    if let Some(command) = text(&["CommandLine", "command", "command_line"]) {
        // agy wants an exact match for anything that can hide another command
        let plain = |c: char| c.is_alphanumeric() || " -_./:=@,+".contains(c);
        let fits = !command.is_empty() && command.len() <= 120 && command.chars().all(plain);
        return fits.then(|| format!("command({command})"));
    }
    let url = text(&["Url", "url"])?;
    let host = url
        .split("://")
        .nth(1)?
        .split(['/', '?', '#', '@'])
        .next()?;
    let host = host.split(':').next().filter(|h| h.contains('.'))?;
    call.name
        .as_deref()
        .is_some_and(|n| n.contains("read_url"))
        .then(|| format!("read_url({host})"))
}

/// Save the rule for "Always allow".
pub async fn always_allow(app: &mut AppState, backend: &Arc<dyn AcpBackend>, rule: &str) {
    if change(app, backend, "shared", None, Some(("allow", rule))).await {
        app.set_toast(format!("{rule} is always allowed now · /permissions"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_what_people_type() {
        assert_eq!(rule(" npm test ").as_deref(), Ok("command(npm test)"));
        assert_eq!(rule("mcp(github/*)").as_deref(), Ok("mcp(github/*)"));
        assert_eq!(rule("echo (hi)").as_deref(), Ok("command(echo (hi))"));
        for bad in ["", "read_file", "read_fil(/x)", "read_file()"] {
            assert!(rule(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn offers_a_rule_only_for_plain_commands() {
        let request = |name: &str, input: Value| {
            let call = json!({ "toolCallId": "1", "name": name, "rawInput": input });
            PermissionRequest {
                rpc_id: json!(1),
                session_id: String::new(),
                tool_call: serde_json::from_value(call).ok(),
                options: Vec::new(),
            }
        };
        let run = |c: &str| rule_for(&request("run_command", json!({ "CommandLine": c })));
        assert_eq!(
            run("npm run test").as_deref(),
            Some("command(npm run test)")
        );
        for risky in ["", "a && b", "echo $(id)", "cat x | sh", "a; b", "a\nb"] {
            assert_eq!(run(risky), None, "{risky}");
        }
        let read = request("read_url_content", json!({ "Url": "https://docs.rs/x?y" }));
        assert_eq!(rule_for(&read).as_deref(), Some("read_url(docs.rs)"));
        assert_eq!(
            rule_for(&request("write_file", json!({ "Path": "/x" }))),
            None
        );
    }
}
