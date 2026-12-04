//! `/codesearch`: find text in the workspace.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ignore::WalkBuilder;
use regex::{Regex, RegexBuilder};

use crate::app::panel::{Panel, Row, ctrl, key};
use crate::app::state::{AppState, Job};
use crate::app::tools::Tool;

const MAX_HITS: usize = 500;
const MAX_FILE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct CodeSearch {
    /// Counts up with each search, so an older one stops.
    current: Arc<AtomicU64>,
    regex: bool,
    query: String,
}

fn alt(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
}

fn panel(app: &AppState) -> Panel {
    let mut panel = Panel::new(Tool::CodeSearch, "Search code")
        .button("Enter add to prompt", super::ENTER)
        .button("Ctrl+O open in editor", ctrl('o'))
        .button(
            if app.tools.code_search.regex {
                "Alt+R plain text"
            } else {
                "Alt+R regex"
            },
            alt('r'),
        )
        .button("Esc close", key(KeyCode::Esc));
    panel.live_filter = true;
    panel.empty = "Type what you are looking for".to_string();
    panel
}

pub fn open(app: &mut AppState, query: &str) {
    let mut panel = panel(app);
    let text = if query.is_empty() {
        app.tools.code_search.query.clone()
    } else {
        query.to_string()
    };
    panel.filter = Some(text);
    app.show_panel(panel);
    search(app);
}

/// Search in the background for what is typed now.
pub fn search(app: &mut AppState) {
    let Some(query) = app.panel.as_ref().and_then(|p| p.filter.clone()) else {
        return;
    };
    let state = &mut app.tools.code_search;
    state.query.clone_from(&query);
    let number = state.current.fetch_add(1, Ordering::SeqCst) + 1;
    if query.trim().is_empty() {
        let mut empty = panel(app);
        empty.filter = Some(query);
        app.show_panel(empty);
        return;
    }
    let pattern = if state.regex {
        query.clone()
    } else {
        regex::escape(&query)
    };
    let any_case = !query.chars().any(char::is_uppercase);
    let finder = match RegexBuilder::new(&pattern)
        .case_insensitive(any_case)
        .build()
    {
        Ok(finder) => finder,
        Err(_) => {
            if let Some(panel) = app.panel.as_mut() {
                panel.notes = vec!["This is not a complete regular expression yet".to_string()];
            }
            return;
        }
    };
    let current = Arc::clone(&state.current);
    let roots: Vec<PathBuf> = std::iter::once(&app.cwd)
        .chain(&app.extra_dirs)
        .map(PathBuf::from)
        .collect();
    app.spawn(async move {
        // Wait for the next letter first
        tokio::time::sleep(Duration::from_millis(120)).await;
        let newest = move || current.load(Ordering::SeqCst) == number;
        if !newest() {
            return None;
        }
        let hits = tokio::task::spawn_blocking(move || {
            let hits = find(&roots, &finder, &newest);
            newest().then_some(hits)
        });
        let hits = hits.await.ok().flatten()?;
        Some(move |app: &mut AppState| show(app, hits, number))
    });
}

#[derive(Debug, PartialEq, Eq)]
struct Hit {
    path: String,
    line: usize,
    text: String,
}

fn find(roots: &[PathBuf], finder: &Regex, go_on: &dyn Fn() -> bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (n, root) in roots.iter().enumerate() {
        // Hidden files can matter (`.github`), but not git's own data
        let walker = WalkBuilder::new(root)
            .hidden(false)
            .filter_entry(|e| e.file_name() != ".git")
            .sort_by_file_path(Path::cmp)
            .build();
        for entry in walker.flatten() {
            if !go_on() || hits.len() > MAX_HITS {
                return hits;
            }
            let is_file = entry.file_type().is_some_and(|t| t.is_file());
            if !is_file || entry.metadata().map_or(true, |m| m.len() > MAX_FILE) {
                continue;
            }
            let Ok(bytes) = std::fs::read(entry.path()) else {
                continue;
            };
            if bytes.iter().take(8000).any(|b| *b == 0) {
                continue; // not text
            }
            let text = String::from_utf8_lossy(&bytes);
            if !finder.is_match(&text) {
                continue;
            }
            // Other folders need the whole path
            let path = entry.path();
            let path = match path.strip_prefix(root) {
                Ok(relative) if n == 0 => relative,
                _ => path,
            };
            for (i, line) in text.lines().enumerate() {
                let Some(found) = finder.find(line) else {
                    continue;
                };
                hits.push(Hit {
                    path: path.to_string_lossy().into_owned(),
                    line: i + 1,
                    text: excerpt(line, found.start()),
                });
                if hits.len() > MAX_HITS {
                    return hits;
                }
            }
        }
    }
    hits
}

/// The part of a line around the hit, for lines that are very long.
fn excerpt(line: &str, at: usize) -> String {
    let before = line[..at].chars().count();
    let skip = if before > 100 { before - 60 } else { 0 };
    let text: String = line.chars().skip(skip).take(200).collect();
    let text = text.replace('\t', "  ");
    if skip > 0 {
        format!("…{}", text.trim())
    } else {
        text.trim().to_string()
    }
}

fn show(app: &mut AppState, hits: Vec<Hit>, number: u64) {
    if app.tools.code_search.current.load(Ordering::SeqCst) != number {
        return;
    }
    let mut new = panel(app);
    new.empty = "Nothing found".to_string();
    if hits.len() > MAX_HITS {
        new.notes = vec![format!(
            "The first {MAX_HITS} hits. Type more to narrow it down."
        )];
    }
    let mut file = "";
    for hit in hits.iter().take(MAX_HITS) {
        if hit.path != file {
            file = &hit.path;
            new.rows.push(Row::heading(file));
        }
        let row = Row::new(format!("{}:{}", hit.line, hit.path), hit.text.clone());
        new.rows.push(row.detail(hit.line.to_string()));
    }
    app.refresh_panel(new);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent, id: Option<&str>) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let hit = id.and_then(|id| id.split_once(':'));
    match (key.code, hit) {
        (KeyCode::Char('r'), _) if key.modifiers.contains(KeyModifiers::ALT) => {
            app.tools.code_search.regex = !app.tools.code_search.regex;
            let query = app.tools.code_search.query.clone();
            open(app, &query);
        }
        (KeyCode::Enter, Some((line, path))) => {
            let mention = if path.contains(' ') {
                format!("@\"{path}\" line {line} ")
            } else {
                format!("@{path} line {line} ")
            };
            app.close_panel();
            app.insert_in_prompt(&mention);
        }
        (KeyCode::Char('o'), Some((line, path))) if ctrl => {
            let file = Path::new(&app.cwd).join(path);
            app.job = Some(Job::Edit(file, line.parse().ok()));
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_text_but_not_in_ignored_or_binary_files() {
        let dir = std::env::temp_dir().join(format!("xagy-search-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("src/a.rs", "fn one() {}\n\tlet needle = 1;\n");
        write("b.bin", "needle\0");
        write(".gitignore", "skip.txt\n");
        write("skip.txt", "needle\n");
        write(".git/config", "needle\n");
        write(
            "long.txt",
            &format!("{}needle{}", "é".repeat(300), "x".repeat(900)),
        );
        let finder = Regex::new("(?i)NEEDLE").unwrap();
        let hits = find(std::slice::from_ref(&dir), &finder, &|| true);
        let found: Vec<String> = hits.iter().map(|h| h.path.replace('\\', "/")).collect();
        assert_eq!(found, ["long.txt", "src/a.rs"]);
        assert!(hits[0].text.starts_with('…') && hits[0].text.contains("needle"));
        assert_eq!(
            (hits[1].line, hits[1].text.as_str()),
            (2, "let needle = 1;")
        );
        assert!(find(std::slice::from_ref(&dir), &finder, &|| false).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
