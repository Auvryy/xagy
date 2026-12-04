//! How much was done on each day, for the graph on the start screen. It is counted from the
//! conversations agy has saved. Only the times of the user's messages are kept.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::{Duration, Instant, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::app::agy_settings::write_file;
use crate::app::session_list::unix_seconds;
use crate::app::state::AppState;

/// Messages on each day, in the user's time zone.
pub type Days = BTreeMap<NaiveDate, u32>;

#[derive(Default)]
pub struct Activity {
    pub days: Days,
    read_at: Option<Instant>,
}

/// What was found in a file, so it is only read again after it has changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Seen {
    size: u64,
    changed: u64,
    /// When the user wrote, in seconds since 1970.
    times: Vec<i64>,
}

#[derive(Deserialize)]
struct Step {
    #[serde(rename = "type")]
    kind: String,
    created_at: String,
}

impl AppState {
    /// Count again in the background, if that was some time ago.
    pub fn refresh_activity(&mut self) {
        let recent = |t: Instant| t.elapsed() < Duration::from_secs(60);
        if self.is_demo || self.ui_tx.is_none() || self.activity.read_at.is_some_and(recent) {
            return;
        }
        let agy = self.orch_settings_path.as_ref().and_then(|p| p.parent());
        let Some(brain) = agy.map(|a| a.join("brain")) else {
            return;
        };
        self.activity.read_at = Some(Instant::now());
        let cache = dirs::cache_dir().map(|c| c.join("xagy/activity.json"));
        self.spawn(async move {
            let work = move || count(&message_times(&brain, cache.as_deref()));
            let days = tokio::task::spawn_blocking(work).await.ok()?;
            Some(move |app: &mut AppState| {
                app.activity.days = days;
                app.render_dirty = true;
            })
        });
    }
}

fn count(times: &[i64]) -> Days {
    let mut days = Days::new();
    for time in times {
        if let Some(utc) = DateTime::from_timestamp(*time, 0) {
            let day = utc.with_timezone(&Local).date_naive();
            *days.entry(day).or_default() += 1;
        }
    }
    days
}

/// When the user wrote something, in all conversations in this folder.
fn message_times(brain: &Path, cache: Option<&Path>) -> Vec<i64> {
    let old: HashMap<String, Seen> = cache
        .and_then(|c| std::fs::read_to_string(c).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let mut now = HashMap::new();
    for entry in std::fs::read_dir(brain).into_iter().flatten().flatten() {
        let file = entry.path().join(".system_generated/logs/transcript.jsonl");
        let Ok(meta) = file.metadata() else { continue };
        let id = entry.file_name().to_string_lossy().into_owned();
        let changed = meta.modified().ok();
        let changed = changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        let changed = changed.map_or(0, |d| d.as_secs());
        let known = old.get(&id);
        let seen = match known.filter(|s| s.size == meta.len() && s.changed == changed) {
            Some(seen) => seen.clone(),
            None => Seen {
                size: meta.len(),
                changed,
                times: times_in(&file),
            },
        };
        now.insert(id, seen);
    }
    if now != old
        && let Some(cache) = cache
        && let Ok(text) = serde_json::to_string(&now)
    {
        // Without it the next start only takes longer
        let _ = write_file(cache, &text);
    }
    now.into_values().flat_map(|s| s.times).collect()
}

fn times_in(file: &Path) -> Vec<i64> {
    const USER: &str = "USER_INPUT";
    let Ok(file) = std::fs::File::open(file) else {
        return Vec::new();
    };
    let mut file = BufReader::with_capacity(1 << 16, file);
    let mut times = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if !matches!(file.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            return times;
        }
        // Most lines are something else. The type stands before the text.
        let start = &line[..line.len().min(300)];
        if start.windows(USER.len()).any(|w| w == USER.as_bytes())
            && let Ok(step) = serde_json::from_slice::<Step>(&line)
            && step.kind == USER
        {
            times.extend(unix_seconds(&step.created_at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_messages_of_the_user() {
        let dir = std::env::temp_dir().join(format!("xagy-activity-{}", std::process::id()));
        let logs = dir.join("brain/one/.system_generated/logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(dir.join("brain/empty")).unwrap();
        let step = |kind: &str, time: &str, text: &str| {
            format!(
                r#"{{"step_index":0,"source":"X","type":"{kind}","status":"DONE","created_at":"{time}","content":"{text}"}}"#
            ) + "\n"
        };
        let file = logs.join("transcript.jsonl");
        let first = step("USER_INPUT", "2026-12-01T12:00:00Z", "hi")
            + &step("PLANNER_RESPONSE", "2026-12-01T12:00:05Z", "USER_INPUT")
            + "broken USER_INPUT\n"
            + &step("USER_INPUT", "2026-12-01T12:10:00Z", "more");
        std::fs::write(&file, &first).unwrap();
        let cache = dir.join("cache/activity.json");
        let read = || message_times(&dir.join("brain"), Some(&cache));
        assert_eq!(read().len(), 2);
        let days = count(&read());
        assert_eq!(days.values().sum::<u32>(), 2);

        // The cache holds no text, and a longer file is read again
        assert!(!std::fs::read_to_string(&cache).unwrap().contains("more"));
        let second = first + &step("USER_INPUT", "2026-12-03T12:00:00Z", "again");
        std::fs::write(&file, second).unwrap();
        assert_eq!(count(&read()).len(), 2);

        // A deleted conversation does not count anymore
        std::fs::remove_dir_all(dir.join("brain/one")).unwrap();
        assert!(read().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
