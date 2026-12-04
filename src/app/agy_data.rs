use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

pub fn short_bucket_name(name: &str) -> String {
    match name.trim() {
        "Weekly Limit Remaining" => "Weekly Limit".to_string(),
        "Five Hour Limit Remaining" => "5-Hour Limit".to_string(),
        other => other
            .strip_suffix(" Remaining")
            .unwrap_or(other)
            .to_string(),
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_rfc3339_utc_secs(iso: &str) -> Option<i64> {
    let s = iso.trim();
    if s.len() < 19 || s.starts_with("1970-01-01") {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: i64 = s[5..7].parse().ok()?;
    let d: i64 = s[8..10].parse().ok()?;
    let hh: i64 = s[11..13].parse().ok()?;
    let mm: i64 = s[14..16].parse().ok()?;
    let ss: i64 = s[17..19].parse().ok()?;
    let days = days_from_civil(y, m, d);
    Some(days * 86_400 + hh * 3_600 + mm * 60 + ss)
}

pub fn format_reset_countdown(reset_time: &str, description: &str) -> String {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    format_reset_countdown_from(reset_time, description, now_secs)
}

pub fn format_reset_countdown_from(reset_time: &str, description: &str, now_secs: i64) -> String {
    if let Some(target_secs) = parse_rfc3339_utc_secs(reset_time) {
        let diff = target_secs - now_secs;
        if diff > 0 {
            let days = diff / 86_400;
            let hours = (diff % 86_400) / 3_600;
            let mins = (diff % 3_600) / 60;
            return if days > 0 && hours > 0 {
                format!("resets in {days}d {hours}h")
            } else if days > 0 {
                format!("resets in {days}d")
            } else if hours > 0 && mins > 0 {
                format!("resets in {hours}h {mins}m")
            } else if hours > 0 {
                format!("resets in {hours}h")
            } else {
                format!("resets in {}m", mins.max(1))
            };
        }
    }
    if let Some(pos) = description.find(" in ") {
        let tail = description[pos + 4..].trim_end_matches('.').trim();
        if !tail.is_empty() && tail.len() <= 24 {
            return format!("resets in {tail}");
        }
    }
    String::new()
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaBucket {
    pub id: String,
    pub name: String,
    pub description: String,
    pub window: String,
    pub remaining_fraction: f64,
    pub reset_time: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaGroup {
    pub name: String,
    pub description: String,
    pub buckets: Vec<QuotaBucket>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageData {
    pub description: String,
    pub groups: Vec<QuotaGroup>,
}

impl UsageData {
    /// What is left of the quota that runs out first, in percent.
    pub fn lowest_remaining(&self) -> Option<f64> {
        self.groups
            .iter()
            .flat_map(|g| &g.buckets)
            .map(|b| b.remaining_fraction * 100.0)
            .reduce(f64::min)
    }
}

pub fn parse_agy_usage_json(raw: &str) -> Option<UsageData> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let data = val.pointer("/command/data")?;
    let description = data
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let groups_arr = data.get("groups")?.as_array()?;
    let mut groups = Vec::new();
    for g in groups_arr {
        let name = g
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Models")
            .to_string();
        let g_desc = g
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut buckets = Vec::new();
        if let Some(arr) = g.get("buckets").and_then(Value::as_array) {
            for b in arr {
                buckets.push(QuotaBucket {
                    id: b
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    name: b
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Limit Remaining")
                        .to_string(),
                    description: b
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    window: b
                        .get("window")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    remaining_fraction: b
                        .get("remaining_fraction")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0),
                    reset_time: b
                        .get("reset_time")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }
        groups.push(QuotaGroup {
            name,
            description: g_desc,
            buckets,
        });
    }

    Some(UsageData {
        description,
        groups,
    })
}

pub fn mock_usage_data() -> UsageData {
    UsageData {
        description: "Demo quota overview (live account quota is fetched from `agy usage --json`)."
            .to_string(),
        groups: vec![
            QuotaGroup {
                name: "Gemini Models".to_string(),
                description: "Gemini 4 Neon / Carbon / Hydrogen & Orchestrator".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "gemini-weekly".to_string(),
                        name: "Weekly Limit Remaining".to_string(),
                        description: "Refreshes over a rolling 7-day window.".to_string(),
                        window: "weekly".to_string(),
                        remaining_fraction: 0.72,
                        reset_time: "2026-12-08T06:51:30Z".to_string(),
                    },
                    QuotaBucket {
                        id: "gemini-5h".to_string(),
                        name: "Five Hour Limit Remaining".to_string(),
                        description: "Refreshes on a 5-hour rolling window.".to_string(),
                        window: "5h".to_string(),
                        remaining_fraction: 0.85,
                        reset_time: "2026-12-03T18:00:00Z".to_string(),
                    },
                ],
            },
            QuotaGroup {
                name: "Claude and GPT models".to_string(),
                description: "Claude Opus 5.5, Claude Sonnet 5.5".to_string(),
                buckets: vec![
                    QuotaBucket {
                        id: "3p-weekly".to_string(),
                        name: "Weekly Limit Remaining".to_string(),
                        description: "Full quota available.".to_string(),
                        window: "weekly".to_string(),
                        remaining_fraction: 1.0,
                        reset_time: String::new(),
                    },
                    QuotaBucket {
                        id: "3p-5h".to_string(),
                        name: "Five Hour Limit Remaining".to_string(),
                        description: "Full quota available.".to_string(),
                        window: "5h".to_string(),
                        remaining_fraction: 1.0,
                        reset_time: String::new(),
                    },
                ],
            },
        ],
    }
}

pub async fn fetch_agy_usage(is_demo: bool) -> Result<UsageData, String> {
    if is_demo {
        return Ok(mock_usage_data());
    }
    let out = tokio::process::Command::new(agy_program())
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Failed to launch `agy usage --json`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("`agy usage --json` exited with {}", out.status)
        } else {
            stderr
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_agy_usage_json(&stdout).ok_or_else(|| "Unable to parse `agy usage --json`".to_string())
}

pub async fn run_agy(args: &[String], is_demo: bool) -> Result<String, String> {
    if is_demo {
        return Ok(if args.first().is_some_and(|a| a == "mcp") {
            "NAME      TYPE   STATUS   COMMAND\nrea       stdio  enabled  /usr/bin/rea mcp\n"
                .to_string()
        } else {
            "Installed plugins (demo):\n- flutter (enabled, 1.0.5)\n".to_string()
        });
    }
    let out = tokio::process::Command::new(agy_program())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Failed to run `agy {}`: {e}", args.join(" ")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() && stdout.trim().is_empty() {
        return Err(stderr.trim().to_string());
    }
    Ok(strip_ansi(if stdout.trim().is_empty() {
        &stderr
    } else {
        &stdout
    }))
}

/// IDs that are safe to give to `agy conversations clean`.
fn checked_ids(ids: &[String]) -> Result<(), String> {
    let ok = |id: &String| {
        !id.is_empty()
            && !id.starts_with('-')
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    };
    if ids.is_empty() || !ids.iter().all(ok) {
        return Err("unexpected conversation ID".to_string());
    }
    Ok(())
}

async fn clean_conversations(option: &str, ids: &[String]) -> Result<String, String> {
    checked_ids(ids)?;
    let out = tokio::process::Command::new(agy_program())
        .args(["conversations", "clean", option])
        .args(ids)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let text = [out.stderr, out.stdout].concat();
    let text = strip_ansi(String::from_utf8_lossy(&text).trim());
    Err(match text.lines().next() {
        Some(line) => line.trim_start_matches("Error: ").to_string(),
        None => "agy gave no reason".to_string(),
    })
}

/// `Matched 2 conversation(s) to delete (1.1 MB on disk):`
fn parse_size(text: &str) -> Option<String> {
    let (before, _) = text.split_once(" on disk)")?;
    Some(before.rsplit_once('(')?.1.to_string())
}

/// Space these conversations use, such as `1.1 MB`. Changes nothing.
pub async fn deletion_size(ids: &[String], is_demo: bool) -> Option<String> {
    if is_demo {
        return Some("1.1 MB".to_string());
    }
    parse_size(&clean_conversations("--dry-run", ids).await.ok()?)
}

/// Delete conversations in a process of its own, which also finishes when xagy ends.
pub fn delete_in_background(ids: &[String]) {
    if checked_ids(ids).is_err() {
        return;
    }
    // One each: agy deletes nothing if one of several is gone
    for id in ids {
        let mut command = std::process::Command::new(agy_program());
        command
            .args(["conversations", "clean", "--yes", id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        if let Ok(mut child) = command.spawn() {
            std::thread::spawn(move || child.wait());
        }
    }
}

/// Delete conversations for good.
pub async fn delete_conversations(ids: &[String], is_demo: bool) -> Result<(), String> {
    if is_demo {
        return Ok(());
    }
    let mut ids = ids.to_vec();
    loop {
        let Err(e) = clean_conversations("--yes", &ids).await else {
            return Ok(());
        };
        // agy deletes nothing if one of them is already gone, so go on without that one
        let before = ids.len();
        if e.contains("not found") {
            ids.retain(|id| !e.contains(id.as_str()));
        }
        if ids.is_empty() {
            return Ok(());
        }
        if ids.len() == before {
            return Err(e);
        }
    }
}

/// Where Google's installer puts agy, which is not always on the PATH yet.
fn default_agy_path() -> Option<PathBuf> {
    let path = if cfg!(windows) {
        dirs::data_local_dir()?
            .join("agy")
            .join("bin")
            .join("agy.exe")
    } else {
        dirs::home_dir()?.join(".local/bin/agy")
    };
    path.is_file().then_some(path)
}

pub fn find_on_path(command: &str) -> Option<PathBuf> {
    if command.contains(['/', '\\']) {
        let path = PathBuf::from(command);
        return path.is_file().then_some(path);
    }
    let names: Vec<String> = if cfg!(windows) && !command.contains('.') {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| format!("{command}.{ext}"))
            .collect()
    } else {
        vec![command.to_string()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// The program to start. `agy` is also found in its install folder when the PATH lacks it.
pub fn resolve_command(command: &str) -> PathBuf {
    find_on_path(command)
        .or_else(|| (command == "agy").then(default_agy_path).flatten())
        .unwrap_or_else(|| PathBuf::from(command))
}

static AGY: OnceLock<String> = OnceLock::new();

/// Use the configured program for `agy usage` and the like too, if it is some path to agy.
pub fn remember_agy(command: &str) {
    if Path::new(command).file_stem().is_some_and(|s| s == "agy") {
        let _ = AGY.set(command.to_string());
    }
}

pub fn agy_program() -> PathBuf {
    resolve_command(AGY.get().map_or("agy", String::as_str))
}

/// Printed after a command, followed by the folder the shell ended up in.
const CWD_MARK: &str = "\u{1e}xagy-cwd:";

#[cfg(windows)]
fn shell_command(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("cmd");
    // `arg` would escape the quotes inside the command. /S removes only the outer ones.
    c.raw_arg(format!("/S /C \"{command} && echo {CWD_MARK}&& cd\""));
    c
}

#[cfg(not(windows))]
fn shell_command(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("sh");
    // On its own line, so a mistake in the command does not stop it. The exit code stays.
    let mark = format!("trap 'printf \"{CWD_MARK}%s\" \"$PWD\"' EXIT\n{command}");
    c.args(["-c", &mark]);
    c
}

#[derive(Debug, Clone)]
pub struct ShellResult {
    pub output: String,
    pub ok: bool,
    /// Folder the shell was in at the end, for `cd`.
    pub cwd: Option<String>,
}

/// Run a command in `cwd`, with its output as text. Stops it after two minutes.
/// `previous` is where `cd -` goes.
pub async fn run_shell(command: &str, cwd: &str, previous: Option<&str>) -> ShellResult {
    let mut cmd = shell_command(command);
    cmd.current_dir(cwd)
        .env("PWD", cwd)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = previous {
        cmd.env("OLDPWD", dir);
    }
    let failed = |output: String| ShellResult {
        output,
        ok: false,
        cwd: None,
    };
    match tokio::time::timeout(Duration::from_secs(120), cmd.output()).await {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let (text, end) = stdout.rsplit_once(CWD_MARK).unwrap_or((&stdout, ""));
            let end = end.trim();
            let mut text = text.to_string();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            ShellResult {
                output: strip_ansi(text.trim_end()),
                ok: out.status.success(),
                cwd: std::path::Path::new(end).is_dir().then(|| end.to_string()),
            }
        }
        Ok(Err(e)) => failed(e.to_string()),
        Err(_) => failed("Stopped after 2 minutes".to_string()),
    }
}

/// Remove color codes and other control characters, which would break the screen.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => match chars.next() {
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => out.push_str("    "),
            '\n' => out.push('\n'),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_agy_usage_json_payload() {
        let sample = r#"{
            "status":"SUCCESS",
            "command":{
                "name":"usage",
                "data":{
                    "description":"Quota summary",
                    "groups":[
                        {
                            "name":"Gemini Models",
                            "description":"Gemini 4 Neon",
                            "buckets":[
                                {"id":"gemini-weekly","name":"Weekly Limit Remaining","description":"7d","window":"weekly","remaining_fraction":0.1515,"reset_time":"2026-12-08T06:51:30Z"},
                                {"id":"gemini-5h","name":"Five Hour Limit Remaining","description":"5h","window":"5h","remaining_fraction":0.118,"reset_time":"2026-12-03T07:05:37Z"}
                            ]
                        }
                    ]
                }
            }
        }"#;
        let parsed = parse_agy_usage_json(sample).unwrap();
        assert_eq!(parsed.description, "Quota summary");
        assert_eq!(parsed.groups.len(), 1);
        assert_eq!(parsed.groups[0].buckets.len(), 2);
        assert!((parsed.groups[0].buckets[0].remaining_fraction - 0.1515).abs() < 1e-4);
    }

    #[test]
    fn reads_the_size_and_refuses_odd_ids() {
        let line =
            "Matched 46 main conversation(s) and 24 subagent(s) to delete (377.2 MB on disk):";
        assert_eq!(parse_size(line).as_deref(), Some("377.2 MB"));
        assert_eq!(parse_size("Matched everything"), None);
        let check = |ids: &[&str]| {
            checked_ids(&ids.iter().map(|s| (*s).to_string()).collect::<Vec<_>>()).is_ok()
        };
        assert!(check(&["bacbf691-330c-4ef0-9f26-1a76bd8da16d", "demo_1"]));
        assert!(!check(&[]));
        assert!(!check(&["ok", ""]));
        assert!(!check(&["--older-than"]));
        assert!(!check(&["a b"]));
    }

    #[test]
    fn strips_control_codes() {
        assert_eq!(
            strip_ansi("\x1b[1;31mred\x1b[0m\tx\r\n\x1b]0;title\x07ok"),
            "red    x\nok"
        );
    }

    #[tokio::test]
    async fn runs_shell_commands() {
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let res = run_shell("echo hi", &dir, None).await;
        assert_eq!((res.output.as_str(), res.ok), ("hi", true));
        assert!(!run_shell("exit 3", &dir, None).await.ok);
        assert!(!run_shell("(", &dir, None).await.ok);
        let res = run_shell("cd .. && echo moved", &dir, None).await;
        assert_eq!(res.output, "moved");
        assert!(res.cwd.is_some_and(|c| c != dir));
    }

    #[test]
    fn keeps_unknown_programs_as_typed() {
        assert_eq!(
            resolve_command("no-such-agent"),
            PathBuf::from("no-such-agent")
        );
        assert!(find_on_path("no-such-agent").is_none());
    }

    #[test]
    fn formats_reset_countdown_and_short_bucket_names() {
        assert_eq!(short_bucket_name("Weekly Limit Remaining"), "Weekly Limit");
        assert_eq!(
            short_bucket_name("Five Hour Limit Remaining"),
            "5-Hour Limit"
        );

        assert_eq!(
            format_reset_countdown_from("1970-01-01T00:00:00Z", "", 1_796_284_463),
            ""
        );

        let now = parse_rfc3339_utc_secs("2026-12-03T07:00:00Z").unwrap();
        assert_eq!(
            format_reset_countdown_from("2026-12-08T06:00:00Z", "", now),
            "resets in 4d 23h"
        );
        assert_eq!(
            format_reset_countdown_from("2026-12-03T10:15:00Z", "", now),
            "resets in 3h 15m"
        );
        assert_eq!(
            format_reset_countdown_from("2026-12-03T07:12:00Z", "", now),
            "resets in 12m"
        );
    }
}
