//! Favorites and times in the list of past conversations.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn favorites_path() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("xagy/favorites.json"))
}

/// Session IDs of the favorites. An error if the file exists but cannot be read.
pub fn load_favorites(path: &Path) -> io::Result<Vec<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Add or remove one favorite. Reads the file again first, because another xagy may have changed it.
pub fn toggle_favorite(path: &Path, id: &str) -> io::Result<Vec<String>> {
    let mut list = load_favorites(path)?;
    let before = list.len();
    list.retain(|f| f != id);
    if list.len() == before {
        list.push(id.to_string());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&list).map_err(io::Error::other)?;
    let tmp = path.with_extension(format!("json.{}", std::process::id()));
    std::fs::write(&tmp, text + "\n")?;
    std::fs::rename(&tmp, path)?;
    Ok(list)
}

/// Seconds since 1970 of a time such as `2026-12-03T05:13:35.123Z` or with `+02:00` at the end.
pub fn unix_seconds(iso: &str) -> Option<i64> {
    let num = |from: usize, to: usize| iso.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let time = num(11, 13)? * 3600 + num(14, 16)? * 60 + num(17, 19).unwrap_or(0);
    // Days from the civil calendar, with the year starting in March
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;

    let zone = iso.get(19..).unwrap_or("");
    let offset = zone.rfind(['+', '-']).map_or(Some(0), |i| {
        let (hours, minutes) = zone[i + 1..].split_once(':')?;
        let secs = hours.parse::<i64>().ok()? * 3600 + minutes.parse::<i64>().ok()? * 60;
        Some(if zone[i..].starts_with('-') {
            -secs
        } else {
            secs
        })
    })?;
    Some(days * 86_400 + time - offset)
}

fn ago(secs: i64) -> String {
    let (n, unit) = match secs {
        ..60 => return "just now".to_string(),
        60..3600 => (secs / 60, "minute"),
        3600..86_400 => (secs / 3600, "hour"),
        86_400..1_209_600 => (secs / 86_400, "day"),
        1_209_600..5_184_000 => (secs / 604_800, "week"),
        5_184_000..31_536_000 => (secs / 2_592_000, "month"),
        _ => (secs / 31_536_000, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// `5 minutes ago`, `2 days ago`. Empty if the time cannot be read.
pub fn time_ago(iso: &str) -> String {
    unix_seconds(iso).map_or_else(String::new, |t| ago(unix_now() - t))
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_times() {
        assert_eq!(unix_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_seconds("2000-02-29T12:30:05Z"), Some(951_827_405));
        assert_eq!(unix_seconds("2026-12-04T02:35:44.5Z"), Some(1_796_351_744));
        assert_eq!(unix_seconds("2000-02-29T14:30:05+02:00"), Some(951_827_405));
        assert_eq!(unix_seconds("yesterday"), None);
        assert_eq!(unix_seconds(""), None);
    }

    #[test]
    fn says_how_long_ago() {
        let day = 86_400;
        for (secs, want) in [
            (-5, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (3599, "59 minutes ago"),
            (7200, "2 hours ago"),
            (day, "1 day ago"),
            (13 * day, "13 days ago"),
            (21 * day, "3 weeks ago"),
            (90 * day, "3 months ago"),
            (800 * day, "2 years ago"),
        ] {
            assert_eq!(ago(secs), want);
        }
    }

    #[test]
    fn favorites_are_kept_and_a_broken_file_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("xagy-favorites-{}", std::process::id()));
        let path = dir.join("favorites.json");
        assert_eq!(toggle_favorite(&path, "a").unwrap(), ["a"]);
        assert_eq!(toggle_favorite(&path, "b").unwrap(), ["a", "b"]);
        assert_eq!(toggle_favorite(&path, "a").unwrap(), ["b"]);
        assert_eq!(load_favorites(&path).unwrap(), ["b"]);
        std::fs::write(&path, "oops").unwrap();
        assert!(toggle_favorite(&path, "c").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "oops");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
