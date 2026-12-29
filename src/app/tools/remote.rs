//! `/remote-control`: connect this computer to Antigravity Mobile and `antigravity.google.com`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::agy_data::run_agy;
use crate::app::panel::{Panel, Row, Tone, letter};
use crate::app::send::job_or_ask;
use crate::app::state::{AppState, Job};
use crate::app::tools::{Question, Tool};
use crate::ui::clipboard::copy_to_clipboard;

const PAGE: &str = "https://antigravity.google.com";
const MAX_NAME_LEN: usize = 64;
const USAGE: &str =
    "Use /remote-control [on|persist|off|status|live|reload|name <host>|pair|unpair <n>]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub number: usize,
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteStatus {
    pub active: bool,
    pub persistent: Option<bool>,
    pub instance_name: Option<String>,
    pub paired_devices: Vec<PairedDevice>,
    pub raw_lines: Vec<String>,
}

fn is_placeholder_name(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with("not assigned")
        || matches!(
            lower.as_str(),
            "none" | "(none)" | "<none>" | "n/a" | "unknown" | "-"
        )
}

fn is_active_status(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower == "active"
        || lower
            .strip_prefix("active")
            .is_some_and(|rest| rest.starts_with([' ', '(']))
}

/// Parse the text printed by `agy remote-control status`.
pub fn parse_status(text: &str) -> RemoteStatus {
    let mut status = RemoteStatus::default();
    let mut in_devices = false;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        status.raw_lines.push(trimmed.to_string());

        if let Some((_, rest)) = trimmed.split_once("Daemon status:") {
            let active = is_active_status(rest);
            status.active = active;
            if !active {
                status.instance_name = None;
                status.persistent = None;
                status.paired_devices.clear();
            }
            in_devices = false;
            continue;
        }
        if let Some((_, rest)) = trimmed.split_once("Instance name:") {
            let value = rest.trim();
            if is_placeholder_name(value) {
                status.instance_name = None;
            } else {
                status.instance_name = Some(value.to_string());
            }
            in_devices = false;
            continue;
        }

        let lower = trimmed.to_ascii_lowercase();
        if status.active
            && let Some(val) = [
                "service:",
                "service type:",
                "mode:",
                "scope:",
                "persistence:",
                "daemon mode:",
                "unit:",
            ]
            .into_iter()
            .find_map(|prefix| lower.strip_prefix(prefix))
        {
            if val.contains("login-scoped") || val.contains("--session") {
                status.persistent = Some(false);
            } else if !val.contains("not persistent")
                && !val.contains("non-persistent")
                && (val.contains("at boot") || val.contains("persistent"))
            {
                status.persistent = Some(true);
            }
        }

        if (lower.contains("paired device") || lower.contains("connected device"))
            && lower.ends_with(':')
        {
            status.paired_devices.clear();
            in_devices = true;
            continue;
        }
        if in_devices {
            if let Some(device) = parse_numbered_device(trimmed) {
                status.paired_devices.push(device);
            } else {
                in_devices = false;
            }
        }
    }

    status
}

fn parse_numbered_device(line: &str) -> Option<PairedDevice> {
    let digits_len = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 {
        return None;
    }
    let after_digits = &line[digits_len..];
    let rest = after_digits
        .strip_prefix('.')
        .or_else(|| after_digits.strip_prefix(')'))?
        .trim();
    if rest.is_empty() {
        return None;
    }
    let number = line[..digits_len].parse::<usize>().ok()?;
    (number > 0).then(|| PairedDevice {
        number,
        label: rest.to_string(),
    })
}

/// Extract the first `https://antigravity.google.com/...` or `https://antigravity.google/...` URL.
pub fn extract_remote_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let candidate = token.trim_start_matches(['(', '[', '<', '"', '\'']);
        let cleaned = candidate.trim_end_matches(['.', ',', ')', ']', '>', '"', '\'', ';']);
        let valid_com = cleaned
            .strip_prefix("https://antigravity.google.com")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']));
        let valid_root = cleaned.starts_with("https://antigravity.google/");
        if valid_com || valid_root {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn is_forbidden_format_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
}

/// Validate a machine name passed to `agy remote-control start --name`.
pub fn validate_name(raw: &str) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Machine name cannot be empty");
    }
    if name.chars().any(is_forbidden_format_char) {
        return Err("Machine name cannot contain control or invisible format characters");
    }
    if name.starts_with('-') {
        return Err("Machine name cannot start with '-'");
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err("Machine name must be 64 characters or fewer");
    }
    Ok(name.to_string())
}

pub fn open(app: &mut AppState) {
    open_with_arg(app, "");
}

pub fn open_with_arg(app: &mut AppState, arg: &str) {
    if app.is_demo {
        app.set_toast("Not available in the demo");
        return;
    }
    let trimmed = arg.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("status") {
        show(app, "Loading…", true);
        run(app, &["status"]);
        return;
    }
    let (sub, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((head, tail)) => (head.to_ascii_lowercase(), tail.trim()),
        None => (trimmed.to_ascii_lowercase(), ""),
    };
    match sub.as_str() {
        "on" | "session" => {
            show(app, "Checking current status…", true);
            run(app, &["status"]);
            ask_start(app, false, None);
        }
        "persist" | "persistent" | "boot" => {
            show(app, "Checking current status…", true);
            run(app, &["status"]);
            ask_start(app, true, None);
        }
        "off" | "stop" => {
            show(app, "Turning it off…", true);
            run(app, &["stop"]);
        }
        "live" | "handoff" => live_handoff(app),
        "reload" | "sync" => {
            app.close_tool(Tool::Remote);
            job_or_ask(app, Job::Reconnect);
        }
        "pair" => pair(app),
        "unpair" => match rest.parse::<usize>().ok().filter(|&n| n > 0) {
            Some(num) => {
                show(app, &format!("Unpairing device #{num}…"), true);
                unpair(app, num);
            }
            None => app.set_toast("Use /remote-control unpair <number>"),
        },
        "name" => match validate_name(rest) {
            Ok(name) => rename_host(app, &name),
            Err(msg) => app.set_toast(msg),
        },
        _ => app.set_toast(USAGE),
    }
}

/// Check `agy remote-control status` once in the background without opening the panel.
pub fn refresh_status_background(app: &AppState) {
    if app.is_demo {
        return;
    }
    let rc_gen = app.remote_control_gen;
    let args = vec!["remote-control".to_string(), "status".to_string()];
    app.spawn(async move {
        let text = run_agy(&args, false).await.ok()?;
        if !text.contains("Daemon status:") {
            return None;
        }
        let parsed = parse_status(&text);
        Some(move |app: &mut AppState| {
            if app.remote_control_gen != rc_gen {
                return;
            }
            apply_status(app, &parsed);
        })
    });
}

fn apply_status(app: &mut AppState, parsed: &RemoteStatus) {
    app.remote_control_active = parsed.active;
    if parsed.persistent.is_some() || !parsed.active {
        app.remote_control_persistent = parsed.persistent;
    }
    if parsed.instance_name.is_some() || !parsed.active {
        app.remote_control_name.clone_from(&parsed.instance_name);
    }
}

fn run(app: &mut AppState, args: &[&str]) {
    app.remote_control_gen = app.remote_control_gen.wrapping_add(1);
    let rc_gen = app.remote_control_gen;
    let args: Vec<String> = std::iter::once("remote-control")
        .chain(args.iter().copied())
        .map(str::to_string)
        .collect();
    let is_status = args.get(1).is_some_and(|a| a == "status");
    let is_start = args.get(1).is_some_and(|a| a == "start");
    let is_stop = args.get(1).is_some_and(|a| a == "stop");
    let started_persistent = is_start.then(|| !args.iter().any(|a| a == "--session"));
    app.spawn(async move {
        let first = run_agy(&args, false).await;
        let (ok, text) = match first {
            Ok(out) if is_status => (true, out),
            Ok(out) => {
                let status = ["remote-control", "status"].map(str::to_string);
                let now = run_agy(&status, false).await.unwrap_or_else(|e| e);
                (true, format!("{out}\n{now}"))
            }
            Err(err) => (false, err),
        };
        Some(move |app: &mut AppState| {
            if app.remote_control_gen != rc_gen {
                return;
            }
            let parsed = parse_status(&text);
            if text.contains("Daemon status:") {
                apply_status(app, &parsed);
                if ok && parsed.active && started_persistent.is_some() {
                    app.remote_control_persistent = started_persistent;
                }
                if is_stop && ok && !parsed.active {
                    app.remote_control_persistent = None;
                }
            }
            if !ok {
                let first_line = text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("command failed");
                app.set_toast(format!("Remote Control: {}", first_line.trim()));
            }
            refresh_remote_panel(app, &text);
        })
    });
}

fn show(app: &mut AppState, status: &str, loading: bool) {
    let panel = build_panel(app, status, loading);
    app.show_panel(panel);
}

fn refresh_remote_panel(app: &mut AppState, text: &str) {
    if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Remote) {
        show(app, text, false);
    } else if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Question)
        && app
            .tools
            .question
            .as_ref()
            .is_some_and(|(_, back)| back.tool == Tool::Remote)
    {
        let panel = build_panel(app, text, false);
        super::update_remote_back_panel(app, panel);
    }
}

fn build_panel(app: &mut AppState, status: &str, loading: bool) -> Panel {
    let parsed = parse_status(status);
    let has_status = status.contains("Daemon status:");
    if !loading && has_status {
        apply_status(app, &parsed);
    }
    let show_active = if !loading && has_status {
        parsed.active
    } else {
        app.remote_control_active
    };
    let name_detail = parsed
        .instance_name
        .as_deref()
        .or(app.remote_control_name.as_deref())
        .unwrap_or("auto");
    let summary = if loading {
        status.trim().to_string()
    } else if show_active {
        match parsed
            .instance_name
            .as_deref()
            .or(app.remote_control_name.as_deref())
        {
            Some(name) => format!("Daemon active · {name}"),
            None => "Daemon active".to_string(),
        }
    } else {
        "Daemon inactive".to_string()
    };

    let mut panel = Panel::new(Tool::Remote, "Remote Control & Mobile")
        .button("Enter choose", super::ENTER)
        .button("l live Mobile", letter('l'))
        .button("n rename", letter('n'));
    if show_active {
        panel = panel.button("p pair QR", letter('p'));
    }
    panel = panel
        .button("r refresh", letter('r'))
        .button("Esc close", super::ESC);

    panel.notes = vec![
        summary,
        "Antigravity Mobile & web connect to this machine over encrypted WebRTC. Use Live handoff (l) to steer this open chat in real time without conflicts.".to_string(),
    ];

    if show_active {
        panel.rows = vec![
            Row::new("live", "Live handoff for this conversation (Mobile/Web)")
                .detail("agy --remote-control")
                .help("Closes xagy's hold on this chat, opens live bidirectional tunnel + /r/ link, then returns to xagy"),
            Row::new("reload", "Reload this conversation from disk")
                .help("Sync turns made from Antigravity Mobile while daemon was running"),
            Row::new("stop", "Turn off background daemon")
                .tone(Tone::Warning)
                .help("Stops and unregisters the headless Remote Control daemon"),
            Row::new("rename", "Rename this machine")
                .detail(name_detail)
                .help("Sets --name shown in Antigravity Mobile's device picker"),
            Row::new("pair", "Pair a device (QR code & link)")
                .detail("Business / Workspace")
                .help("Runs agy remote-control pair and copies the pairing link"),
        ];
    } else {
        panel.rows = vec![
            Row::new("live", "Live handoff for this conversation (Mobile/Web)")
                .detail("agy --remote-control")
                .help("Real-time steering & direct /r/ link for Antigravity Mobile; closes when you /exit"),
            Row::new("start_session", "Turn on daemon for this login")
                .detail("--session")
                .help("Reaches this machine from Mobile/Web until logout; also acts as shared local server"),
            Row::new("start_persist", "Turn on always-on daemon")
                .detail("starts at boot")
                .help("Stays connected across logouts and reboots (systemd / LaunchAgent / Scheduled Task)"),
            Row::new("rename", "Set machine name & start")
                .detail(name_detail)
                .help("Sets --name shown in Antigravity Mobile"),
        ];
    }

    panel.rows.push(
        Row::new("page", format!("Open {PAGE}")).help("Antigravity Remote Control web dashboard"),
    );

    if !parsed.paired_devices.is_empty() {
        panel
            .rows
            .push(Row::heading("Paired devices (Enter to unpair)"));
        for device in &parsed.paired_devices {
            panel.rows.push(
                Row::new(format!("unpair:{}", device.number), &device.label)
                    .detail(format!("#{}", device.number))
                    .help("Disconnect this paired device from Remote Control"),
            );
        }
    }

    panel.rows.push(Row::heading("Daemon status"));
    panel
        .rows
        .extend(parsed.raw_lines.into_iter().map(Row::note));
    panel
}

fn ask_start(app: &mut AppState, persistent: bool, name: Option<String>) {
    let (title, scope_line, button) = match (persistent, name.as_deref()) {
        (true, Some(n)) => (
            format!("Start always-on remote control as '{n}'?"),
            "It registers as an OS service and stays on across logouts and reboots until you turn it off.",
            "Start always-on",
        ),
        (false, Some(n)) => (
            format!("Start remote control for this login as '{n}'?"),
            "It stays on until you turn it off here, or until you log out.",
            "Start for this login",
        ),
        (true, None) => (
            "Turn on always-on remote control?".to_string(),
            "It registers as an OS service and stays on across logouts and reboots until you turn it off.",
            "Turn it on (always-on)",
        ),
        (false, None) => (
            "Turn on remote control for this login?".to_string(),
            "It stays on until you turn it off here, or until you log out.",
            "Turn it on (this login)",
        ),
    };
    if app.panel.is_none() {
        show(app, "Daemon inactive", false);
    }
    super::ask(
        app,
        Question::StartRemote { persistent, name },
        &title,
        &[
            "Anyone signed in to your Google account can then use agy on this computer: run commands, and read and change files.",
            scope_line,
            "Avoid sending prompts simultaneously in xagy and Mobile while daemon mode is active; use Live handoff (l) for the open chat.",
        ],
        button,
    );
}

fn live_handoff(app: &mut AppState) {
    app.close_tool(Tool::Remote);
    job_or_ask(app, Job::OpenAgy(vec!["--remote-control".to_string()]));
}

fn open_rename_input(app: &mut AppState) {
    let current = app.remote_control_name.clone().unwrap_or_default();
    if let Some(panel) = app.panel.as_mut() {
        panel.ask("remote:name", "Machine name", &current);
    }
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: Option<&str>) -> bool {
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let filtering = app.panel.as_ref().is_some_and(|p| p.filter.is_some());
    if plain && !filtering {
        match key.code {
            KeyCode::Char('r') => {
                show(app, "Refreshing…", true);
                run(app, &["status"]);
                return true;
            }
            KeyCode::Char('l') => {
                live_handoff(app);
                return true;
            }
            KeyCode::Char('n') => {
                open_rename_input(app);
                return true;
            }
            KeyCode::Char('p') if app.remote_control_active => {
                pair(app);
                return true;
            }
            _ => {}
        }
    }
    if key.code != KeyCode::Enter {
        return false;
    }
    let Some(id) = id else {
        return false;
    };
    match id {
        "live" => live_handoff(app),
        "reload" => {
            app.close_tool(Tool::Remote);
            job_or_ask(app, Job::Reconnect);
        }
        "stop" => {
            show(app, "Turning it off…", true);
            run(app, &["stop"]);
        }
        "start_session" => ask_start(app, false, None),
        "start_persist" => ask_start(app, true, None),
        "rename" => open_rename_input(app),
        "pair" => pair(app),
        "page" => super::open_link(app, PAGE),
        other => {
            let Some(num) = other
                .strip_prefix("unpair:")
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|&n| n > 0)
            else {
                return false;
            };
            super::ask(
                app,
                Question::UnpairRemote(num),
                &format!("Unpair device #{num}?"),
                &["That device will need to pair again before connecting to this computer."],
                "Unpair device",
            );
        }
    }
    true
}

pub fn typed(app: &mut AppState, purpose: &str, text: &str) {
    if purpose != "remote:name" {
        return;
    }
    match validate_name(text) {
        Ok(name) => rename_host(app, &name),
        Err(msg) => {
            app.set_toast(msg);
            if let Some(panel) = app.panel.as_mut() {
                panel.ask("remote:name", "Machine name", text);
            }
        }
    }
}

pub fn start(app: &mut AppState, persistent: bool, name: Option<&str>) {
    show(app, "Turning it on…", true);
    let mut args = vec!["start"];
    if !persistent {
        args.push("--session");
    }
    if let Some(n) = name {
        args.push("--name");
        args.push(n);
    }
    run(app, &args);
}

fn rename_host(app: &mut AppState, name: &str) {
    if !app.remote_control_active {
        // Require explicit security confirmation before starting the daemon.
        ask_start(app, false, Some(name.to_string()));
        return;
    }
    let Some(persistent) = app.remote_control_persistent else {
        // Avoid silently downgrading a persistent OS service to --session (or vice versa).
        if app.panel.is_none() {
            show(app, "Remote Control is active.", false);
        }
        super::ask(
            app,
            Question::StartRemote {
                persistent: true,
                name: Some(name.to_string()),
            },
            &format!("Restart daemon as always-on named '{name}'?"),
            &[
                "Remote Control is already running, but xagy cannot tell whether it is login-scoped or always-on.",
                "Confirm to restart it as an always-on daemon with the new name, or run `xagy remote-control start --session --name <name>` for login-scoped mode.",
            ],
            "Restart as always-on",
        );
        return;
    };
    show(app, &format!("Setting machine name to {name}…"), true);
    app.remote_control_gen = app.remote_control_gen.wrapping_add(1);
    let rc_gen = app.remote_control_gen;
    let args: Vec<String> = if persistent {
        vec![
            "remote-control".to_string(),
            "start".to_string(),
            "--name".to_string(),
            name.to_string(),
        ]
    } else {
        vec![
            "remote-control".to_string(),
            "start".to_string(),
            "--session".to_string(),
            "--name".to_string(),
            name.to_string(),
        ]
    };
    let name_owned = name.to_string();
    app.spawn(async move {
        let first = run_agy(&args, false).await;
        let (ok, text) = match first {
            Ok(out) => {
                let status = ["remote-control", "status"].map(str::to_string);
                let now = run_agy(&status, false).await.unwrap_or_else(|e| e);
                (true, format!("{out}\n{now}"))
            }
            Err(err) => (false, err),
        };
        Some(move |app: &mut AppState| {
            if app.remote_control_gen != rc_gen {
                return;
            }
            let parsed = parse_status(&text);
            if text.contains("Daemon status:") {
                apply_status(app, &parsed);
                if ok && parsed.active {
                    app.remote_control_persistent = Some(persistent);
                    if app.remote_control_name.is_none() {
                        app.remote_control_name = Some(name_owned);
                    }
                }
            }
            if !ok {
                let first_line = text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("rename failed");
                app.set_toast(format!("Remote Control: {}", first_line.trim()));
            }
            refresh_remote_panel(app, &text);
        })
    });
}

pub fn pair(app: &mut AppState) {
    if app.is_demo {
        app.set_toast("Not available in the demo");
        return;
    }
    app.set_toast("Generating pairing QR code…");
    let args = vec!["remote-control".to_string(), "pair".to_string()];
    app.spawn(async move {
        let result = run_agy(&args, false).await;
        Some(move |app: &mut AppState| {
            let text = match result {
                Ok(out) => out,
                Err(e) => {
                    app.open_info(
                        "Remote Control pairing",
                        vec![
                            "Could not generate a pairing code.".to_string(),
                            String::new(),
                            e,
                        ],
                    );
                    return;
                }
            };
            let lines: Vec<String> = text.lines().map(str::to_string).collect();
            let link = extract_remote_url(&text);
            app.open_info("Remote Control pairing", lines);
            if let Some(url) = link {
                copy_to_clipboard(&url);
                app.set_toast("Pairing link copied · scan QR with Antigravity Mobile");
            }
        })
    });
}

pub fn unpair(app: &mut AppState, number: usize) {
    if number == 0 {
        app.set_toast("Use /remote-control unpair <number>");
        return;
    }
    show(app, &format!("Unpairing device #{number}…"), true);
    app.remote_control_gen = app.remote_control_gen.wrapping_add(1);
    let rc_gen = app.remote_control_gen;
    let args = vec![
        "remote-control".to_string(),
        "unpair".to_string(),
        number.to_string(),
    ];
    app.spawn(async move {
        let first = run_agy(&args, false).await;
        let (ok, text) = match first {
            Ok(out) => {
                let status = ["remote-control", "status"].map(str::to_string);
                let now = run_agy(&status, false).await.unwrap_or_else(|e| e);
                (true, format!("{out}\n{now}"))
            }
            Err(err) => (false, err),
        };
        Some(move |app: &mut AppState| {
            if app.remote_control_gen != rc_gen {
                return;
            }
            let parsed = parse_status(&text);
            if text.contains("Daemon status:") {
                apply_status(app, &parsed);
            }
            if !ok {
                let first_line = text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("unpair failed");
                app.set_toast(format!("Remote Control: {}", first_line.trim()));
            }
            refresh_remote_panel(app, &text);
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tools::{ENTER, test_app};

    #[test]
    fn parses_inactive_active_instance_name_and_paired_devices() {
        let inactive = "Daemon status: inactive\n\
                        Check logs with: journalctl --user -u antigravity-cli-daemon.service -n 50\n\
                        Instance name: not assigned yet; the daemon generates one on its first start.\n";
        let st = parse_status(inactive);
        assert!(!st.active);
        assert_eq!(st.instance_name, None);
        assert!(st.paired_devices.is_empty());

        let placeholder = "Daemon status: active (running)\nInstance name: (none)\n";
        let st_p = parse_status(placeholder);
        assert!(st_p.active);
        assert_eq!(st_p.instance_name, None);

        let active = "Daemon status: active\n\
                      Instance name: devbox-aurora\n\
                      Paired devices:\n\
                        1. Phone (connected)\n\
                        2) Tablet\n\
                      Next steps:\n\
                        1. Run something else\n\
                      Paired devices:\n\
                        1. Phone (connected)\n";
        let st = parse_status(active);
        assert!(st.active);
        assert_eq!(st.instance_name.as_deref(), Some("devbox-aurora"));
        assert_eq!(
            st.paired_devices,
            vec![PairedDevice {
                number: 1,
                label: "Phone (connected)".to_string(),
            }]
        );

        let stopped = "Instance name: oldbox\nDaemon status: inactive\n";
        assert_eq!(parse_status(stopped).instance_name, None);

        assert!(!parse_status("Daemon status: activating").active);
        let newest = parse_status("Daemon status: inactive\nDaemon status: active\n");
        assert!(newest.active);
        assert!(!parse_status("").active);
    }

    #[test]
    fn extracts_remote_url_and_validates_machine_names() {
        let pair_out =
            "Code: ABCD-1234\nOpen (https://antigravity.google.com/r/inst-1?p=c%2Fabc),\n";
        assert_eq!(
            extract_remote_url(pair_out).as_deref(),
            Some("https://antigravity.google.com/r/inst-1?p=c%2Fabc")
        );
        assert_eq!(
            extract_remote_url("Visit https://antigravity.google/remote/xyz.").as_deref(),
            Some("https://antigravity.google/remote/xyz")
        );
        assert_eq!(
            extract_remote_url("https://antigravity.google.com.evil.example/r/123"),
            None
        );
        assert_eq!(extract_remote_url("https://example.com/other"), None);

        assert!(validate_name("devbox-1").is_ok());
        assert!(validate_name("   ").is_err());
        assert!(validate_name("--evil").is_err());
        assert!(validate_name("\u{200b}-evil").is_err());
        assert!(validate_name("bad\u{202e}name").is_err());
        assert!(validate_name("bad\nname").is_err());
        assert!(validate_name(&"a".repeat(MAX_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn turning_it_on_asks_with_correct_scope_and_live_handoff_schedules_job() {
        let mut app = test_app();
        show(&mut app, "Daemon status: inactive", false);
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == "start_session")
        );
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == "start_persist")
        );
        assert!(
            !app.panel
                .as_ref()
                .unwrap()
                .buttons
                .iter()
                .any(|(label, _)| label == "p pair QR")
        );

        assert!(handle_key(&mut app, ENTER, Some("start_session")));
        assert_eq!(app.panel.as_ref().unwrap().tool, Tool::Question);
        assert_eq!(app.panel.as_ref().unwrap().current().unwrap().id, "no");
        assert!(matches!(
            app.tools.question.as_ref().map(|(q, _)| q),
            Some(Question::StartRemote {
                persistent: false,
                name: None
            })
        ));

        show(&mut app, "Daemon status: inactive", false);
        assert!(handle_key(&mut app, ENTER, Some("start_persist")));
        assert!(matches!(
            app.tools.question.as_ref().map(|(q, _)| q),
            Some(Question::StartRemote {
                persistent: true,
                name: None
            })
        ));

        // Renaming while inactive asks for confirmation instead of silently starting.
        show(&mut app, "Daemon status: inactive", false);
        typed(&mut app, "remote:name", "my-box");
        assert_eq!(app.panel.as_ref().unwrap().tool, Tool::Question);
        assert!(matches!(
            app.tools.question.as_ref().map(|(q, _)| q),
            Some(Question::StartRemote {
                persistent: false,
                name: Some(n)
            }) if n == "my-box"
        ));

        // Invalid name keeps the input box open so the user can edit it.
        show(&mut app, "Daemon status: inactive", false);
        typed(&mut app, "remote:name", "--bad");
        assert_eq!(
            app.panel
                .as_ref()
                .unwrap()
                .input
                .as_ref()
                .map(|i| i.text.as_str()),
            Some("--bad")
        );

        // Modified Ctrl/Alt shortcuts do NOT fire panel letter hotkeys while filtering.
        show(&mut app, "Daemon status: inactive", false);
        let ctrl_l = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
        assert!(!handle_key(&mut app, ctrl_l, None));
        assert_eq!(app.job, None);

        show(
            &mut app,
            "Daemon status: inactive\nDaemon status: active\nInstance name: workstation-1",
            false,
        );
        assert!(app.remote_control_active);
        assert_eq!(app.remote_control_name.as_deref(), Some("workstation-1"));
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .buttons
                .iter()
                .any(|(label, _)| label == "p pair QR")
        );
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == "stop")
        );
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == "reload")
        );

        // Loading state preserves active rows instead of flashing inactive rows.
        show(&mut app, "Refreshing…", true);
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == "stop")
        );

        assert!(handle_key(&mut app, ENTER, Some("live")));
        assert_eq!(
            app.job,
            Some(Job::OpenAgy(vec!["--remote-control".to_string()]))
        );

        app.job = None;
        show(&mut app, "Daemon status: active", false);
        assert!(handle_key(&mut app, ENTER, Some("reload")));
        assert_eq!(app.job, Some(Job::Reconnect));
    }

    #[test]
    fn slash_subcommands_dispatch_and_validate() {
        let mut app = test_app();
        open_with_arg(&mut app, "live");
        assert_eq!(
            app.job,
            Some(Job::OpenAgy(vec!["--remote-control".to_string()]))
        );

        app.job = None;
        open_with_arg(&mut app, "reload");
        assert_eq!(app.job, Some(Job::Reconnect));

        open_with_arg(&mut app, "unpair abc");
        assert!(
            app.toast
                .as_ref()
                .unwrap()
                .message
                .contains("unpair <number>")
        );

        open_with_arg(&mut app, "name --bad");
        assert!(app.toast.as_ref().unwrap().message.contains("'-'"));

        open_with_arg(&mut app, "bogus");
        assert!(
            app.toast
                .as_ref()
                .unwrap()
                .message
                .contains("/remote-control")
        );
    }

    #[test]
    fn parses_persistence_only_from_structured_active_fields() {
        let tip = "Daemon status: active\n\
                   Tip: pass --session for login-scoped mode, or keep persistent enabled.\n\
                   Mode: not persistent\n";
        assert_eq!(parse_status(tip).persistent, None);

        let negated_with_scope = "Daemon status: active\nMode: not persistent (login-scoped)\n";
        assert_eq!(parse_status(negated_with_scope).persistent, Some(false));

        let non_persistent = "Daemon status: active\nPersistence: non-persistent\n";
        assert_eq!(parse_status(non_persistent).persistent, None);

        let persistent = "Daemon status: active\nMode: persistent\n";
        assert_eq!(parse_status(persistent).persistent, Some(true));

        let scoped = "Daemon status: active\nScope: login-scoped\n";
        assert_eq!(parse_status(scoped).persistent, Some(false));

        let inactive = "Daemon status: inactive\nMode: persistent\n";
        assert_eq!(parse_status(inactive).persistent, None);
    }

    #[test]
    fn error_text_preserves_active_state_and_chat_rename_opens_question() {
        let mut app = test_app();
        app.remote_control_active = true;
        app.remote_control_persistent = Some(true);
        app.remote_control_name = Some("devbox-1".to_string());

        show(&mut app, "network timeout", false);
        assert!(app.remote_control_active);
        assert_eq!(app.remote_control_persistent, Some(true));
        assert_eq!(app.remote_control_name.as_deref(), Some("devbox-1"));
        assert!(
            app.panel
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == "stop")
        );

        app.panel = None;
        app.remote_control_persistent = None;
        rename_host(&mut app, "renamed-box");
        assert_eq!(app.panel.as_ref().unwrap().tool, Tool::Question);
        assert!(matches!(
            app.tools.question.as_ref().map(|(q, b)| (q, b.tool)),
            Some((
                Question::StartRemote {
                    persistent: true,
                    name: Some(n)
                },
                Tool::Remote
            )) if n == "renamed-box"
        ));
    }

    #[test]
    fn refresh_remote_panel_updates_question_back_panel_only_for_remote() {
        let mut app = test_app();
        show(&mut app, "Checking current status…", true);
        ask_start(&mut app, false, None);
        assert_eq!(app.panel.as_ref().unwrap().tool, Tool::Question);

        refresh_remote_panel(
            &mut app,
            "Daemon status: active\nInstance name: studio-box\n",
        );
        assert!(app.remote_control_active);
        let (_, back) = app.tools.question.as_ref().unwrap();
        assert_eq!(back.tool, Tool::Remote);
        assert!(back.rows.iter().any(|r| r.id == "stop"));
        assert!(
            back.notes
                .iter()
                .any(|n| n.contains("Daemon active · studio-box"))
        );

        // Non-Remote back panels must not be overwritten.
        let mcp_panel = Panel::new(Tool::Mcp, "MCP");
        app.tools.question = Some((Question::RemoveMcp("foo".to_string()), mcp_panel));
        refresh_remote_panel(&mut app, "Daemon status: inactive\n");
        let (_, back) = app.tools.question.as_ref().unwrap();
        assert_eq!(back.tool, Tool::Mcp);
        assert_eq!(back.title, "MCP");
    }
}
