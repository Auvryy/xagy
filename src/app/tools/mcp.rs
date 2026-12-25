//! `/mcp`: inspect, enable, disable, remove, and edit configured MCP servers.

use crossterm::event::{KeyCode, KeyEvent};

use crate::app::agy_data::run_agy;
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::state::{AppState, Job};
use crate::app::tools::{Question, Tool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub transport: String,
    pub status: String,
    pub target: String,
    pub error: Option<String>,
}

impl McpServer {
    pub fn is_enabled(&self) -> bool {
        !self.status.eq_ignore_ascii_case("disabled")
    }
}

/// Parse the tabular output of `agy mcp list`.
pub fn parse_mcp_list(raw: &str) -> Vec<McpServer> {
    let mut servers = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("NAME ")
            || trimmed.starts_with("NAME\t")
            || trimmed.eq_ignore_ascii_case("No MCP servers configured.")
            || trimmed.starts_with("No MCP servers")
        {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let transport = parts.next().unwrap_or("stdio").to_string();
        let status = parts.next().unwrap_or("enabled").to_string();
        let rest: Vec<&str> = parts.collect();
        let target = rest.join(" ");
        let error = if status.to_ascii_lowercase().contains("error")
            || status.to_ascii_lowercase().contains("fail")
        {
            Some(target.clone())
        } else {
            None
        };
        servers.push(McpServer {
            name: name.to_string(),
            transport,
            status,
            target,
            error,
        });
    }
    servers
}

fn panel(servers: &[McpServer], note: Option<String>) -> Panel {
    let mut panel = Panel::new(Tool::Mcp, "MCP servers")
        .button("Enter toggle", super::ENTER)
        .button("r refresh", letter('r'))
        .button("x remove", letter('x'))
        .button("e edit config", letter('e'))
        .button("Esc close", super::ESC);
    if let Some(n) = note {
        panel.notes.push(n);
    }
    panel.empty = "No MCP servers configured. Run `/mcp add <name> ...` or press e to edit.".into();
    for s in servers {
        let (mark, tone) = if s.error.is_some() {
            ("✗", Tone::Bad)
        } else if s.is_enabled() {
            ("●", Tone::Good)
        } else {
            ("○", Tone::Dim)
        };
        let detail = format!("{} · {}", s.transport, s.status);
        let row = Row::new(&s.name, &s.name)
            .mark(mark)
            .tone(tone)
            .detail(detail);
        panel.rows.push(row);
        if !s.target.is_empty() {
            let mut sub = Row::note(format!("  {}", s.target));
            if s.error.is_some() {
                sub.tone = Tone::Bad;
            }
            panel.rows.push(sub);
        }
    }
    panel
}

pub fn open(app: &mut AppState) {
    if app.is_demo {
        if app.tools.mcp_servers.is_empty() {
            app.tools.mcp_servers = vec![
                McpServer {
                    name: "filesystem".into(),
                    transport: "stdio".into(),
                    status: "enabled".into(),
                    target: "npx -y @modelcontextprotocol/server-filesystem".into(),
                    error: None,
                },
                McpServer {
                    name: "postgres".into(),
                    transport: "stdio".into(),
                    status: "disabled".into(),
                    target: "npx -y @modelcontextprotocol/server-postgres".into(),
                    error: None,
                },
            ];
        }
        let p = panel(&app.tools.mcp_servers, None);
        app.show_panel(p);
        return;
    }
    let mut loading = panel(&app.tools.mcp_servers, None);
    if loading.rows.is_empty() {
        loading.empty = "Loading MCP servers…".into();
    }
    app.show_panel(loading);
    load(app);
}

fn load(app: &AppState) {
    let is_demo = app.is_demo;
    app.spawn(async move {
        let res = run_agy(&["mcp".into(), "list".into()], is_demo).await;
        Some(move |app: &mut AppState| {
            let note = match res {
                Ok(out) => {
                    app.tools.mcp_servers = parse_mcp_list(&out);
                    None
                }
                Err(e) => Some(format!("Could not list MCP servers: {e}")),
            };
            let p = panel(&app.tools.mcp_servers, note);
            app.refresh_panel(p);
        })
    });
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: Option<&str>) -> bool {
    match key.code {
        KeyCode::Enter | KeyCode::Char(' ') => {
            let Some(name) = id.map(str::to_string) else {
                return true;
            };
            let Some(server) = app.tools.mcp_servers.iter_mut().find(|s| s.name == name) else {
                return true;
            };
            let enable = !server.is_enabled();
            if app.is_demo {
                server.status = if enable { "enabled" } else { "disabled" }.into();
                let p = panel(&app.tools.mcp_servers, None);
                app.refresh_panel(p);
                app.set_toast(format!(
                    "{} MCP server `{name}`",
                    if enable { "Enabled" } else { "Disabled" }
                ));
                return true;
            }
            let verb = if enable { "enable" } else { "disable" };
            app.set_toast(format!(
                "{} `{name}`…",
                if enable { "Enabling" } else { "Disabling" }
            ));
            let is_demo = app.is_demo;
            app.spawn(async move {
                let res = run_agy(&["mcp".into(), verb.into(), name.clone()], is_demo).await;
                Some(move |app: &mut AppState| {
                    match res {
                        Ok(_) => app.set_toast(format!(
                            "{} `{name}`",
                            if enable { "Enabled" } else { "Disabled" }
                        )),
                        Err(e) => app.set_toast(format!("MCP {verb} failed: {e}")),
                    }
                    load(app);
                })
            });
        }
        KeyCode::Char('r') => {
            if !app.is_demo {
                app.set_toast("Refreshing MCP servers…");
                load(app);
            }
        }
        KeyCode::Char('x') => {
            if let Some(name) = id {
                let msg = format!("Remove MCP server `{name}` from agy's configuration?");
                super::ask(
                    app,
                    Question::RemoveMcp(name.to_string()),
                    "Remove MCP server?",
                    &[&msg],
                    "Remove",
                );
            }
        }
        KeyCode::Char('e') => {
            if let Some(dir) = super::gemini_folder(app) {
                app.job = Some(Job::Edit(dir.join("config/mcp_config.json"), None));
            } else {
                app.set_toast("No mcp_config.json path in demo mode");
            }
        }
        _ => return false,
    }
    true
}

pub fn remove(app: &mut AppState, name: &str) {
    if app.is_demo {
        app.tools.mcp_servers.retain(|s| s.name != name);
        let p = panel(&app.tools.mcp_servers, None);
        app.refresh_panel(p);
        app.set_toast(format!("Removed `{name}`"));
        return;
    }
    let name = name.to_string();
    let is_demo = app.is_demo;
    app.spawn(async move {
        let res = run_agy(&["mcp".into(), "remove".into(), name.clone()], is_demo).await;
        Some(move |app: &mut AppState| {
            match res {
                Ok(_) => app.set_toast(format!("Removed `{name}`")),
                Err(e) => app.set_toast(format!("Remove failed: {e}")),
            }
            load(app);
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_mcp_list_table() {
        let raw = "\
NAME                    TYPE   STATUS    COMMAND/URL
bagoo-security-auditor  stdio  disabled  node /home/andy/.gemini/config/sidecars/bagoo.js
rea                     stdio  enabled   /usr/bin/rea mcp
broken                  http   error     https://example.com/mcp
";
        let list = parse_mcp_list(raw);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "bagoo-security-auditor");
        assert!(!list[0].is_enabled());
        assert!(list[1].is_enabled());
        assert_eq!(list[1].target, "/usr/bin/rea mcp");
        assert!(list[2].error.is_some());
    }
}
