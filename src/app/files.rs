use std::io;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

/// The full path, as other programs expect it. Windows adds a `\\\\?\\` prefix to it.
pub fn full_path(path: &Path) -> io::Result<PathBuf> {
    let full = path.canonicalize()?;
    let text = full.to_string_lossy();
    Ok(if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        full
    })
}

/// Walk workspace respecting `.gitignore` and return relative file paths (capped for responsiveness).
pub fn index_workspace_files(root: &Path, max_files: usize) -> Vec<String> {
    let mut files = Vec::new();
    let walker = WalkBuilder::new(root)
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .max_depth(Some(8))
        .build();

    for entry in walker.flatten() {
        if entry.file_type().is_some_and(|ft| ft.is_file())
            && let Ok(rel) = entry.path().strip_prefix(root)
        {
            files.push(rel.to_string_lossy().to_string());
            if files.len() >= max_files {
                break;
            }
        }
    }
    files.sort();
    files
}

/// Fast case-insensitive subsequence fuzzy scorer (higher = better match).
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let q_lower: Vec<char> = query.to_lowercase().chars().collect();
    let c_lower: Vec<char> = candidate.to_lowercase().chars().collect();

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut consecutive = 0i32;

    for (ci, &ch) in c_lower.iter().enumerate() {
        if qi < q_lower.len() && ch == q_lower[qi] {
            score += 10 + consecutive * 6;
            if ci == 0
                || matches!(
                    c_lower.get(ci.saturating_sub(1)),
                    Some('/' | '_' | '-' | '.')
                )
            {
                score += 12;
            }
            consecutive += 1;
            qi += 1;
        } else {
            consecutive = 0;
        }
    }

    if qi == q_lower.len() {
        Some(score - (c_lower.len() as i32 / 4))
    } else {
        None
    }
}

pub fn fuzzy_filter<'a>(query: &str, items: &'a [String], limit: usize) -> Vec<&'a str> {
    let mut scored: Vec<(i32, &str)> = items
        .iter()
        .filter_map(|item| fuzzy_score(query, item).map(|sc| (sc, item.as_str())))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored.into_iter().take(limit).map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_filter_ranks_filename_match_higher() {
        let items = vec![
            "docs/architecture.md".to_string(),
            "src/acp/stdio.rs".to_string(),
            "src/ui/sidebar.rs".to_string(),
        ];
        let hits = fuzzy_filter("stdio", &items, 5);
        assert_eq!(hits.first().copied(), Some("src/acp/stdio.rs"));
    }
}
