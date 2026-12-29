use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::acp::agy_api::AgyApi;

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
    if !s.is_ascii() || s.len() < 19 || s.starts_with("1970-01-01") {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: i64 = s[5..7].parse().ok()?;
    let d: i64 = s[8..10].parse().ok()?;
    let hh: i64 = s[11..13].parse().ok()?;
    let mm: i64 = s[14..16].parse().ok()?;
    let ss: i64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
        || !(0..=23).contains(&hh)
        || !(0..=59).contains(&mm)
        || !(0..=60).contains(&ss)
    {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(|c| c.is_ascii_digit()).count();
        rest = &frac[digits..];
    }
    let offset = if rest.is_empty() || rest.eq_ignore_ascii_case("z") {
        0
    } else {
        let sign = rest.chars().next().filter(|c| *c == '+' || *c == '-')?;
        let tz = &rest[1..];
        let (zh, zm) = if let Some((h, m)) = tz.split_once(':') {
            (h, m)
        } else if tz.len() == 4 {
            (&tz[..2], &tz[2..4])
        } else {
            return None;
        };
        let th: i64 = zh.parse().ok()?;
        let tm: i64 = zm.parse().ok()?;
        if !(0..=23).contains(&th) || !(0..=59).contains(&tm) {
            return None;
        }
        let secs = th * 3_600 + tm * 60;
        if sign == '-' { -secs } else { secs }
    };
    let days = days_from_civil(y, m, d);
    Some(days * 86_400 + hh * 3_600 + mm * 60 + ss - offset)
}

/// Positive seconds until `reset_time` relative to `now_secs`, if valid and in the future.
pub(crate) fn reset_in_seconds_from(reset_time: &str, now_secs: i64) -> Option<i64> {
    let target = parse_rfc3339_utc_secs(reset_time)?;
    let diff = target - now_secs;
    (diff > 0).then_some(diff)
}

pub fn format_reset_countdown(reset_time: &str, description: &str) -> String {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    format_reset_countdown_from(reset_time, description, now_secs)
}

pub fn format_refresh_countdown(reset_time: &str, description: &str) -> String {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    format_refresh_countdown_from(reset_time, description, now_secs)
}

fn format_duration_countdown_from(reset_time: &str, description: &str, now_secs: i64) -> String {
    if let Some(target_secs) = parse_rfc3339_utc_secs(reset_time) {
        let diff = target_secs - now_secs;
        if diff > 0 {
            let days = diff / 86_400;
            let hours = (diff % 86_400) / 3_600;
            let mins = (diff % 3_600) / 60;
            let mut parts = Vec::new();
            if days > 0 {
                parts.push(format!("{days}d"));
            }
            if hours > 0 {
                parts.push(format!("{hours}h"));
            }
            if (days == 0 && hours == 0) || mins > 0 {
                parts.push(format!(
                    "{}m",
                    if days == 0 && hours == 0 {
                        mins.max(1)
                    } else {
                        mins
                    }
                ));
            }
            return parts.join(" ");
        }
    }
    if let Some(pos) = description.find(" in ") {
        let tail = description[pos + 4..].trim_end_matches('.').trim();
        if !tail.is_empty() && tail.len() <= 24 {
            return tail.to_string();
        }
    }
    String::new()
}

pub fn format_reset_countdown_from(reset_time: &str, description: &str, now_secs: i64) -> String {
    let dur = format_duration_countdown_from(reset_time, description, now_secs);
    if dur.is_empty() {
        dur
    } else {
        format!("resets in {dur}")
    }
}

pub fn format_refresh_countdown_from(reset_time: &str, description: &str, now_secs: i64) -> String {
    let dur = format_duration_countdown_from(reset_time, description, now_secs);
    if dur.is_empty() {
        dur
    } else {
        format!("Refreshes in {dur}")
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuotaBucket {
    pub id: String,
    pub name: String,
    pub description: String,
    pub window: String,
    #[serde(default)]
    pub remaining_fraction: Option<f64>,
    #[serde(default)]
    pub remaining_amount: Option<i64>,
    pub reset_time: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuotaGroup {
    pub name: String,
    pub description: String,
    pub buckets: Vec<QuotaBucket>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageData {
    pub description: String,
    pub groups: Vec<QuotaGroup>,
}

pub fn usage_cache_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|c| c.join("xagy/usage.json"))
}

pub fn load_cached_usage(path: Option<&std::path::Path>) -> Option<UsageData> {
    let text = std::fs::read_to_string(path?).ok()?;
    let data: UsageData = serde_json::from_str(&text).ok()?;
    (!data.groups.is_empty()).then_some(data)
}

pub fn save_cached_usage(path: Option<&std::path::Path>, data: &UsageData) {
    let Some(path) = path else {
        return;
    };
    if data.groups.is_empty() {
        return;
    }
    let Ok(text) = serde_json::to_string(data) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn clear_cached_usage(path: Option<&std::path::Path>) {
    if let Some(path) = path {
        let _ = std::fs::remove_file(path);
    }
}

impl UsageData {
    /// What is left of the quota that runs out first, in percent (skipping disabled buckets).
    pub fn lowest_remaining(&self) -> Option<f64> {
        self.groups
            .iter()
            .flat_map(|g| &g.buckets)
            .filter(|b| !b.disabled)
            .filter_map(|b| b.remaining_fraction.map(|f| f * 100.0))
            .reduce(f64::min)
    }

    /// Find a group matching `label` by family or keyword, without falling back to `groups[0]`.
    fn find_matching_group(&self, label: &str) -> Option<&QuotaGroup> {
        let lower = label.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        let families: &[&str] = if lower.contains("claude") {
            &["claude"]
        } else if lower.contains("gpt") {
            &["gpt", "claude"]
        } else if lower.contains("gemini") || lower.contains("orchestrator") {
            &["gemini"]
        } else {
            &[]
        };
        for &fam in families {
            if let Some(found) = self.groups.iter().find(|g| {
                !g.buckets.is_empty()
                    && (g.name.to_ascii_lowercase().contains(fam)
                        || g.description.to_ascii_lowercase().contains(fam))
            }) {
                return Some(found);
            }
        }
        const GENERIC_WORDS: &[&str] = &[
            "model",
            "models",
            "custom",
            "local",
            "default",
            "high",
            "medium",
            "extra",
            "thinking",
            "chat",
            "plan",
            "flash",
            "turbo",
            "mini",
            "nano",
            "lite",
            "base",
            "auto",
            "agent",
            "reasoning",
            "preview",
            "latest",
            "fast",
            "code",
            "coder",
            "vision",
            "ultra",
            "plus",
            "alpha",
            "beta",
            "instruct",
        ];
        self.groups.iter().find(|g| {
            if g.buckets.is_empty() {
                return false;
            }
            let g_name = g.name.to_ascii_lowercase();
            let g_desc = g.description.to_ascii_lowercase();
            lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| w.len() >= 4 && !GENERIC_WORDS.contains(w))
                .any(|w| {
                    g_name
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|gw| gw == w)
                        || g_desc
                            .split(|c: char| !c.is_ascii_alphanumeric())
                            .any(|gw| gw == w)
                })
        })
    }

    /// Match the active model (resolving Orchestrator via its planner model when configured),
    /// without falling back to an unrelated group.
    pub fn matched_group_for(
        &self,
        model_label: Option<&str>,
        planner_label: Option<&str>,
    ) -> Option<&QuotaGroup> {
        let label = model_label.map(str::trim).filter(|s| !s.is_empty())?;
        if label.to_ascii_lowercase().contains("orchestrator")
            && let Some(planner) = planner_label.map(str::trim).filter(|s| !s.is_empty())
            && let Some(found) = self.find_matching_group(planner)
        {
            return Some(found);
        }
        self.find_matching_group(label)
    }

    /// Group matching the active model (and optional Orchestrator planner), or the first group
    /// with metered buckets.
    pub fn active_group_for(
        &self,
        model_label: Option<&str>,
        planner_label: Option<&str>,
    ) -> Option<&QuotaGroup> {
        self.matched_group_for(model_label, planner_label)
            .or_else(|| self.groups.iter().find(|g| !g.buckets.is_empty()))
    }

    /// Group matching the active model label, or the first group with metered buckets.
    pub fn active_group(&self, model_label: Option<&str>) -> Option<&QuotaGroup> {
        self.active_group_for(model_label, None)
    }

    /// Key in `quota` for the tightest enabled bucket governing the selected model (matches
    /// `model.quota_bucket` in `agy 1.6.5`). Ties break by soonest positive future reset time.
    /// Returns `None` when the model does not match any group or has no eligible buckets.
    pub fn tightest_bucket_id_from(
        &self,
        model_label: Option<&str>,
        planner_label: Option<&str>,
        now_secs: i64,
    ) -> Option<String> {
        let group = self.matched_group_for(model_label, planner_label)?;
        let mut best: Option<(&QuotaBucket, f64, Option<i64>)> = None;
        for b in &group.buckets {
            if b.disabled || b.id.is_empty() {
                continue;
            }
            let Some(frac) = b.remaining_fraction else {
                continue;
            };
            let reset_in = reset_in_seconds_from(&b.reset_time, now_secs);
            let replace = match best {
                None => true,
                Some((_, best_frac, best_reset)) => {
                    if frac < best_frac - 1e-9 {
                        true
                    } else if (frac - best_frac).abs() <= 1e-9 {
                        match (reset_in, best_reset) {
                            (Some(r), Some(br)) => r < br,
                            (Some(_), None) => true,
                            _ => false,
                        }
                    } else {
                        false
                    }
                }
            };
            if replace {
                best = Some((b, frac, reset_in));
            }
        }
        best.map(|(b, _, _)| b.id.clone())
    }

    pub fn tightest_bucket_id(
        &self,
        model_label: Option<&str>,
        planner_label: Option<&str>,
    ) -> Option<String> {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.tightest_bucket_id_from(model_label, planner_label, now_secs)
    }

    /// Lowest remaining percentage for the active model's quota group (skipping disabled buckets).
    /// When a group matches the active model but all its buckets are disabled, returns `None`
    /// instead of falling back to an unrelated model group.
    pub fn active_remaining_for(
        &self,
        model_label: Option<&str>,
        planner_label: Option<&str>,
    ) -> Option<f64> {
        if let Some(group) = self.matched_group_for(model_label, planner_label) {
            return group
                .buckets
                .iter()
                .filter(|b| !b.disabled)
                .filter_map(|b| b.remaining_fraction.map(|f| f * 100.0))
                .reduce(f64::min);
        }
        self.groups
            .iter()
            .find(|g| !g.buckets.is_empty())
            .and_then(|g| {
                g.buckets
                    .iter()
                    .filter(|b| !b.disabled)
                    .filter_map(|b| b.remaining_fraction.map(|f| f * 100.0))
                    .reduce(f64::min)
            })
            .or_else(|| self.lowest_remaining())
    }

    /// Lowest remaining percentage for the active model's quota group, falling back across all groups.
    pub fn active_remaining(&self, model_label: Option<&str>) -> Option<f64> {
        self.active_remaining_for(model_label, None)
    }

    /// Shortest non-empty reset duration countdown (e.g. `"3h 15m"`) for the active model's group.
    /// When a group matches the active model but all its buckets are disabled, returns `None`
    /// instead of showing an unrelated group's reset countdown.
    pub fn active_reset_countdown_for(
        &self,
        model_label: Option<&str>,
        planner_label: Option<&str>,
    ) -> Option<String> {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let from_group = |g: &QuotaGroup| -> Option<String> {
            let best_timed = g
                .buckets
                .iter()
                .filter(|b| !b.disabled)
                .filter_map(|b| {
                    let diff = reset_in_seconds_from(&b.reset_time, now_secs)?;
                    let dur =
                        format_duration_countdown_from(&b.reset_time, &b.description, now_secs);
                    (!dur.is_empty()).then_some((diff, dur))
                })
                .min_by_key(|(diff, _)| *diff)
                .map(|(_, dur)| dur);
            if best_timed.is_some() {
                return best_timed;
            }
            g.buckets.iter().filter(|b| !b.disabled).find_map(|b| {
                let dur = format_duration_countdown_from(&b.reset_time, &b.description, now_secs);
                (!dur.is_empty()).then_some(dur)
            })
        };
        if let Some(group) = self.matched_group_for(model_label, planner_label) {
            return from_group(group);
        }
        self.groups.iter().find_map(from_group)
    }

    pub fn active_reset_countdown(&self, model_label: Option<&str>) -> Option<String> {
        self.active_reset_countdown_for(model_label, None)
    }
}

pub fn parse_agy_usage_json(raw: &str) -> Option<UsageData> {
    let val: Value = serde_json::from_str(raw).ok()?;
    parse_usage(val.pointer("/command/data")?)
}

/// From `agy usage --json` or agy's local server, which use different names.
fn parse_usage(data: &Value) -> Option<UsageData> {
    let text = |v: &Value, names: &[&str]| {
        let found = names.iter().find_map(|n| v[*n].as_str());
        found.unwrap_or_default().to_string()
    };
    let or = |text: String, other: &str| {
        if text.is_empty() {
            other.to_string()
        } else {
            text
        }
    };
    let bucket = |b: &Value| QuotaBucket {
        id: text(b, &["id", "bucketId"]),
        name: or(text(b, &["name", "displayName"]), "Limit Remaining"),
        description: text(b, &["description"]),
        window: text(b, &["window"]),
        remaining_fraction: ["remaining_fraction", "remainingFraction"]
            .iter()
            .find_map(|n| b[*n].as_f64())
            .map(|f| f.clamp(0.0, 1.0)),
        remaining_amount: ["remaining_amount", "remainingAmount"]
            .iter()
            .find_map(|n| {
                b[*n]
                    .as_i64()
                    .or_else(|| b[*n].as_str().and_then(|s| s.parse::<i64>().ok()))
            }),
        reset_time: text(b, &["reset_time", "resetTime"]),
        disabled: b["disabled"].as_bool().unwrap_or(false),
    };
    let group = |g: &Value| QuotaGroup {
        name: or(text(g, &["name", "displayName"]), "Models"),
        description: text(g, &["description"]),
        buckets: g["buckets"]
            .as_array()
            .into_iter()
            .flatten()
            .map(bucket)
            .collect(),
    };
    Some(UsageData {
        description: text(data, &["description"]),
        groups: data["groups"].as_array()?.iter().map(group).collect(),
    })
}

pub fn mock_usage_data() -> UsageData {
    UsageData {
        description: "Made-up numbers for the demo.".to_string(),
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
                        remaining_fraction: Some(0.72),
                        remaining_amount: None,
                        reset_time: "2026-12-08T06:51:30Z".to_string(),
                        disabled: false,
                    },
                    QuotaBucket {
                        id: "gemini-5h".to_string(),
                        name: "Five Hour Limit Remaining".to_string(),
                        description: "Refreshes on a 5-hour rolling window.".to_string(),
                        window: "5h".to_string(),
                        remaining_fraction: Some(0.85),
                        remaining_amount: None,
                        reset_time: "2026-12-03T18:00:00Z".to_string(),
                        disabled: false,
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
                        remaining_fraction: Some(1.0),
                        remaining_amount: None,
                        reset_time: String::new(),
                        disabled: false,
                    },
                    QuotaBucket {
                        id: "3p-5h".to_string(),
                        name: "Five Hour Limit Remaining".to_string(),
                        description: "Full quota available.".to_string(),
                        window: "5h".to_string(),
                        remaining_fraction: Some(1.0),
                        remaining_amount: None,
                        reset_time: String::new(),
                        disabled: false,
                    },
                ],
            },
        ],
    }
}

/// Run `agy` for its output. It never waits forever, and never outlives xagy.
async fn agy_output<S: AsRef<std::ffi::OsStr>>(
    args: &[S],
    cwd: Option<&str>,
    seconds: u64,
) -> Result<std::process::Output, String> {
    let mut command = tokio::process::Command::new(agy_program());
    command.args(args).stdin(Stdio::null()).kill_on_drop(true);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    match tokio::time::timeout(Duration::from_secs(seconds), command.output()).await {
        Ok(out) => out.map_err(|e| format!("agy did not start: {e}")),
        Err(_) => Err(format!("agy gave no answer for {seconds} seconds")),
    }
}

/// What agy answers to one of its own commands, such as `/hooks`. This asks no model.
pub async fn agy_answer(command: &str, cwd: &str) -> Result<Value, String> {
    let args = ["-p", command, "--output-format", "json"];
    let out = agy_output(&args, Some(cwd), 30).await?;
    let text = String::from_utf8_lossy(&out.stdout);
    let answer: Value = serde_json::from_str(text.trim()).unwrap_or_default();
    if answer["command"]["data"].is_object() {
        return Ok(answer["command"]["data"].clone());
    }
    let stderr = strip_ansi(&String::from_utf8_lossy(&out.stderr));
    let reason = [answer["error"].as_str().unwrap_or(""), stderr.trim()]
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or("this agy does not support it. Update it with /update")
        .to_string();
    Err(reason)
}

/// `agy 1.5.23`
pub async fn agy_version() -> String {
    let out = agy_output(&["--version"], None, 10).await;
    let text = out.map_or_else(
        |_| String::new(),
        |o| String::from_utf8_lossy(&o.stdout).into_owned(),
    );
    match text.trim() {
        "" => "agy unknown version".to_string(),
        v if v.starts_with("agy") => v.to_string(),
        v => format!("agy {v}"),
    }
}

/// Ask the agy that is already running, which takes a fraction of a second. `agy usage` starts
/// another agy and takes seconds, so it is only for an agy without this call.
pub async fn fetch_agy_usage(
    server: Option<Arc<AgyApi>>,
    force: bool,
) -> Result<UsageData, String> {
    if let Some(server) = server {
        let request = serde_json::json!({ "forceRefresh": force });
        if let Ok(answer) = server.call("RetrieveUserQuotaSummary", &request).await
            && let Some(data) = parse_usage(&answer["response"])
            && !data.groups.is_empty()
        {
            return Ok(data);
        }
    }
    let out = agy_output(&["usage", "--json"], None, 30).await?;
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
    // Installing a plugin downloads it
    let out = agy_output(args, None, 120).await?;
    let stdout = strip_ansi(&String::from_utf8_lossy(&out.stdout));
    let stderr = strip_ansi(&String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        let msg = match (stderr.trim(), stdout.trim()) {
            ("", "") => format!("agy exited with {}", out.status),
            (e, "") => e.to_string(),
            ("", o) => o.to_string(),
            (e, o) => format!("{o}\n{e}"),
        };
        return Err(msg);
    }
    Ok(if stdout.trim().is_empty() {
        stderr
    } else {
        stdout
    })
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
    if checked_ids(ids).is_err() || OTHER_AGENT.load(Ordering::Relaxed) {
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
            let id = id.clone();
            std::thread::spawn(move || {
                if child.wait().is_ok_and(|status| status.success()) {
                    remove_rest(&[id]);
                }
            });
        }
    }
}

/// agy keeps the transcript and other files of a deleted conversation.
fn remove_rest(ids: &[String]) {
    if let Some(home) = dirs::home_dir() {
        remove_rest_in(&home.join(".gemini/antigravity-cli"), ids);
    }
    crate::app::image_store::delete_session_images(
        crate::app::image_store::session_images_root().as_deref(),
        ids,
    );
}

fn remove_rest_in(agy_dir: &Path, ids: &[String]) {
    let chats = agy_dir.join("conversations");
    if checked_ids(ids).is_err() || !chats.is_dir() {
        return;
    }
    for id in ids {
        let gone = !chats.join(format!("{id}.db")).exists();
        // Only the full IDs agy uses
        if gone && id.len() == 36 {
            let _ = std::fs::remove_dir_all(agy_dir.join("brain").join(id));
        }
    }
}

/// Delete conversations for good.
pub async fn delete_conversations(ids: &[String], is_demo: bool) -> Result<(), String> {
    if is_demo {
        return Ok(());
    }
    delete_chats(ids).await?;
    remove_rest(ids);
    Ok(())
}

async fn delete_chats(ids: &[String]) -> Result<(), String> {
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
/// The conversations belong to another program, so agy must not touch them.
static OTHER_AGENT: AtomicBool = AtomicBool::new(false);

/// Use the configured program for `agy usage` and the like too, if it is some path to agy.
pub fn remember_agy(command: &str) {
    if Path::new(command).file_stem().is_some_and(|s| s == "agy") {
        let _ = AGY.set(command.to_string());
    } else {
        OTHER_AGENT.store(true, Ordering::Relaxed);
    }
}

pub fn agy_program() -> PathBuf {
    resolve_command(AGY.get().map_or("agy", String::as_str))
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
    fn only_the_rest_of_deleted_chats_is_removed() {
        let dir = std::env::temp_dir().join(format!("xagy-rest-{}", std::process::id()));
        let (gone, kept) = ("a".repeat(36), "b".repeat(36));
        std::fs::create_dir_all(dir.join("conversations")).unwrap();
        std::fs::write(dir.join(format!("conversations/{kept}.db")), "").unwrap();
        for id in [&gone, &kept] {
            std::fs::create_dir_all(dir.join("brain").join(id).join("logs")).unwrap();
        }
        remove_rest_in(&dir, &["..".to_string()]);
        remove_rest_in(&dir, &[gone.clone(), kept.clone()]);
        assert!(!dir.join("brain").join(&gone).exists());
        assert!(dir.join("brain").join(&kept).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_the_quota_of_the_local_server() {
        let answer = serde_json::json!({ "description": "Quota", "groups": [{
            "displayName": "Gemini Models", "description": "Models", "buckets": [
                { "bucketId": "gemini-weekly", "displayName": "Weekly Limit Remaining",
                  "window": "weekly", "remainingFraction": 0.25, "resetTime": "2026-12-08T06:51:30Z" },
                { "bucketId": "gemini-5h", "window": "5h" },
            ]
        }]});
        let data = parse_usage(&answer).unwrap();
        assert_eq!(data.groups[0].name, "Gemini Models");
        let [week, hours] = &data.groups[0].buckets[..] else {
            panic!("two limits");
        };
        assert_eq!(
            (week.id.as_str(), week.remaining_fraction),
            ("gemini-weekly", Some(0.25))
        );
        assert_eq!(week.reset_time, "2026-12-08T06:51:30Z");
        assert_eq!(
            (
                hours.name.as_str(),
                hours.remaining_fraction,
                hours.remaining_amount
            ),
            ("Limit Remaining", None, None)
        );
        assert!(parse_usage(&serde_json::json!({})).is_none());
    }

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
        assert!((parsed.groups[0].buckets[0].remaining_fraction.unwrap() - 0.1515).abs() < 1e-4);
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
        assert_eq!(
            format_refresh_countdown_from("2026-12-10T06:06:00Z", "", now),
            "Refreshes in 6d 23h 6m"
        );
    }

    #[test]
    fn usage_cache_roundtrip_saves_loads_and_clears() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_usage_cache_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("usage.json");
        assert!(load_cached_usage(Some(&path)).is_none());

        let data = mock_usage_data();
        save_cached_usage(Some(&path), &data);
        assert_eq!(load_cached_usage(Some(&path)), Some(data));

        clear_cached_usage(Some(&path));
        assert!(load_cached_usage(Some(&path)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_rfc3339_handles_offsets_and_never_panics_on_non_ascii() {
        let z = parse_rfc3339_utc_secs("2026-12-03T07:00:00Z").unwrap();
        assert_eq!(
            parse_rfc3339_utc_secs("2026-12-03T15:00:00.123456+08:00"),
            Some(z)
        );
        assert_eq!(parse_rfc3339_utc_secs("2026-12-03T02:00:00-05:00"), Some(z));
        assert_eq!(parse_rfc3339_utc_secs("2026-12-03Tééééééééé"), None);
        assert_eq!(parse_rfc3339_utc_secs("abcd-ef-ghTij:kl:mnZ"), None);
        assert_eq!(parse_rfc3339_utc_secs("2026-99-03T07:00:00Z"), None);
    }

    #[test]
    fn parses_counted_missing_and_informational_quota_buckets() {
        let answer = serde_json::json!({
            "description": "Shared Workspace",
            "groups": [
                {
                    "name": "Workspace Pool",
                    "description": "Shared organizational pool without per-user buckets.",
                    "buckets": []
                },
                {
                    "name": "Counted",
                    "buckets": [
                        { "id": "credits", "name": "Requests", "remaining_amount": 42 },
                        { "id": "unknown", "name": "Unavailable" }
                    ]
                }
            ]
        });
        let data = parse_usage(&answer).unwrap();
        assert_eq!(data.groups.len(), 2);
        assert!(data.groups[0].buckets.is_empty());
        assert_eq!(data.groups[1].buckets[0].remaining_fraction, None);
        assert_eq!(data.groups[1].buckets[0].remaining_amount, Some(42));
        assert_eq!(data.groups[1].buckets[1].remaining_fraction, None);
        assert_eq!(data.groups[1].buckets[1].remaining_amount, None);
        assert_eq!(data.lowest_remaining(), None);
    }

    #[test]
    fn tightest_bucket_skips_disabled_resolves_planner_and_breaks_ties_by_reset() {
        let now = parse_rfc3339_utc_secs("2026-12-03T07:00:00Z").unwrap();
        let data = parse_usage(&serde_json::json!({
            "description": "Quota",
            "groups": [
                {
                    "name": "Gemini Models",
                    "description": "Gemini 4 Neon / Carbon / Hydrogen",
                    "buckets": [
                        {
                            "id": "gemini-disabled",
                            "remaining_fraction": 0.01,
                            "reset_time": "2026-12-03T08:00:00Z",
                            "disabled": true
                        },
                        {
                            "id": "gemini-weekly",
                            "remaining_fraction": 0.25,
                            "reset_time": "2026-12-08T07:00:00Z"
                        },
                        {
                            "id": "gemini-5h",
                            "remaining_fraction": 0.25,
                            "reset_time": "2026-12-03T10:00:00Z"
                        }
                    ]
                },
                {
                    "name": "Claude and GPT models",
                    "description": "Claude Opus 5.5, Claude Sonnet 5.5",
                    "buckets": [
                        {
                            "id": "3p-weekly",
                            "remaining_fraction": 0.40,
                            "reset_time": "2026-12-09T00:00:00Z"
                        }
                    ]
                }
            ]
        }))
        .unwrap();

        // Tie at 0.25 breaks by soonest future reset (gemini-5h); disabled 0.01 is skipped.
        assert_eq!(
            data.tightest_bucket_id_from(Some("Gemini 4 Neon (High)"), None, now)
                .as_deref(),
            Some("gemini-5h")
        );
        // Orchestrator resolves its planner model when configured.
        assert_eq!(
            data.tightest_bucket_id_from(Some("Orchestrator (Neon)"), Some("Claude Opus 5.5"), now)
                .as_deref(),
            Some("3p-weekly")
        );
        // Without a planner override, Orchestrator resolves to Gemini.
        assert_eq!(
            data.tightest_bucket_id_from(Some("Orchestrator (Neon)"), None, now)
                .as_deref(),
            Some("gemini-5h")
        );
        // Custom/unmatched model omits model.quota_bucket (including generic tokens like "Reasoning Agent").
        assert_eq!(
            data.tightest_bucket_id_from(Some("My Local Custom Model"), None, now),
            None
        );
        assert_eq!(
            data.tightest_bucket_id_from(Some("Local Reasoning Agent Flash"), None, now),
            None
        );
        assert_eq!(data.tightest_bucket_id_from(None, None, now), None);
        // lowest_remaining should also ignore disabled buckets.
        assert!((data.lowest_remaining().unwrap() - 25.0).abs() < 1e-6);

        // When a matched group has ALL buckets disabled, active_remaining_for & reset return None
        // rather than leaking another model family's quota.
        let all_disabled = parse_usage(&serde_json::json!({
            "description": "Quota",
            "groups": [
                {
                    "name": "Gemini Models",
                    "buckets": [
                        { "id": "g1", "remaining_fraction": 0.5, "reset_time": "2099-01-01T00:00:00Z", "disabled": true }
                    ]
                },
                {
                    "name": "Claude and GPT models",
                    "buckets": [
                        { "id": "c1", "remaining_fraction": 0.12, "reset_time": "2099-01-02T00:00:00Z", "disabled": false }
                    ]
                }
            ]
        }))
        .unwrap();
        assert_eq!(
            all_disabled.active_remaining_for(Some("Gemini 4 Neon"), None),
            None
        );
        assert_eq!(
            all_disabled.active_reset_countdown_for(Some("Gemini 4 Neon"), None),
            None
        );
        assert_eq!(
            all_disabled
                .tightest_bucket_id_from(Some("GPT-5"), None, now)
                .as_deref(),
            Some("c1")
        );
    }
}
