use std::ffi::OsStr;
use std::fs;
use std::path::Path;

const PROHIBITED_TERMS: &[&str] = &[
    "inspired by",
    "adapted from",
    "modeled after",
    "copied from",
    "styled after",
    "figma",
    "material design",
    "material 3",
    "stripe",
    "vercel",
    "awwwards",
    "mobbin",
    "godly",
    "tweakcn",
    "iphone",
    "ipad",
    "macbook",
    "samsung",
];

fn find_violations(text: &str) -> Vec<&'static str> {
    let lower = text.to_ascii_lowercase();
    PROHIBITED_TERMS
        .iter()
        .copied()
        .filter(|term| lower.contains(term))
        .collect()
}

fn collect_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("entry in {}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

#[test]
fn originality_lint_catches_camelcase_and_allows_prose() {
    assert!(find_violations("FigmaCanvas").contains(&"figma"));
    assert!(find_violations("data-stripe-id").contains(&"stripe"));
    assert!(find_violations("VercelClient").contains(&"vercel"));
    assert!(find_violations("iPhonePhoto").contains(&"iphone"));
    assert!(find_violations("inspired by Foo").contains(&"inspired by"));
    assert!(find_violations("Adapted from a helper").contains(&"adapted from"));

    assert!(find_violations("render halfblock pixels").is_empty());
    assert!(find_violations("srgb_to_linear").is_empty());
    assert!(find_violations("based on KITTY_WINDOW_ID").is_empty());
    assert!(find_violations("Antigravity Mobile").is_empty());
}

#[test]
fn repo_has_no_prohibited_attributions_or_third_party_brands() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "tests", "docs", "packaging"] {
        collect_files(&root.join(dir), &mut files);
    }
    files.push(root.join("README.md"));
    files.push(root.join(".github").join("release-notes.md"));

    let mut violations = Vec::new();
    for path in files {
        if path.file_name() == Some(OsStr::new("originality_lint.rs")) {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let hits = find_violations(&content);
        if !hits.is_empty() {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            violations.push(format!("{}: {}", rel.display(), hits.join(", ")));
        }
    }

    assert!(
        violations.is_empty(),
        "Found prohibited attribution phrases or third-party brand names:\n{}",
        violations.join("\n")
    );
}
