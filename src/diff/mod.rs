use similar::{ChangeTag, TextDiff};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Add,
    Delete,
    HunkHeader,
}

#[derive(Debug, Clone)]
pub struct UnifiedDiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct SplitDiffCell {
    pub line_no: Option<usize>,
    pub kind: DiffLineKind,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct SplitDiffRow {
    pub left: Option<SplitDiffCell>,
    pub right: Option<SplitDiffCell>,
    pub is_hunk_header: bool,
    pub header_text: String,
}

#[derive(Debug, Clone)]
pub struct DiffDocument {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    pub unified: Vec<UnifiedDiffLine>,
    pub split: Vec<SplitDiffRow>,
}

impl DiffDocument {
    pub fn from_texts(path: impl Into<String>, old_text: &str, new_text: &str) -> Self {
        let path = path.into();
        let diff = TextDiff::configure()
            // A rougher result is better than a frozen screen
            .timeout(std::time::Duration::from_millis(200))
            .diff_lines(old_text, new_text);

        let mut additions = 0usize;
        let mut deletions = 0usize;
        let mut unified = Vec::new();
        let mut split = Vec::new();

        for group in diff.grouped_ops(3) {
            if let (Some(first), Some(last)) = (group.first(), group.last()) {
                let old_start = first.old_range().start + 1;
                let old_len = last.old_range().end - first.old_range().start;
                let new_start = first.new_range().start + 1;
                let new_len = last.new_range().end - first.new_range().start;
                let hdr = format!("@@ -{old_start},{old_len} +{new_start},{new_len} @@");
                unified.push(UnifiedDiffLine {
                    kind: DiffLineKind::HunkHeader,
                    old_line: None,
                    new_line: None,
                    text: hdr.clone(),
                });
                split.push(SplitDiffRow {
                    left: None,
                    right: None,
                    is_hunk_header: true,
                    header_text: hdr,
                });
            }

            let mut pending_del: Vec<SplitDiffCell> = Vec::new();
            let mut pending_add: Vec<SplitDiffCell> = Vec::new();

            let flush_pending = |del: &mut Vec<SplitDiffCell>,
                                 add: &mut Vec<SplitDiffCell>,
                                 rows: &mut Vec<SplitDiffRow>| {
                let max_len = del.len().max(add.len());
                for i in 0..max_len {
                    rows.push(SplitDiffRow {
                        left: del.get(i).cloned(),
                        right: add.get(i).cloned(),
                        is_hunk_header: false,
                        header_text: String::new(),
                    });
                }
                del.clear();
                add.clear();
            };

            for op in group {
                for change in diff.iter_changes(&op) {
                    let clean = change.value().trim_end_matches(['\r', '\n']).to_string();
                    match change.tag() {
                        ChangeTag::Equal => {
                            flush_pending(&mut pending_del, &mut pending_add, &mut split);
                            let ol = change.old_index().map(|i| i + 1);
                            let nl = change.new_index().map(|i| i + 1);
                            unified.push(UnifiedDiffLine {
                                kind: DiffLineKind::Context,
                                old_line: ol,
                                new_line: nl,
                                text: clean.clone(),
                            });
                            split.push(SplitDiffRow {
                                left: Some(SplitDiffCell {
                                    line_no: ol,
                                    kind: DiffLineKind::Context,
                                    text: clean.clone(),
                                }),
                                right: Some(SplitDiffCell {
                                    line_no: nl,
                                    kind: DiffLineKind::Context,
                                    text: clean,
                                }),
                                is_hunk_header: false,
                                header_text: String::new(),
                            });
                        }
                        ChangeTag::Delete => {
                            deletions += 1;
                            let ol = change.old_index().map(|i| i + 1);
                            unified.push(UnifiedDiffLine {
                                kind: DiffLineKind::Delete,
                                old_line: ol,
                                new_line: None,
                                text: clean.clone(),
                            });
                            pending_del.push(SplitDiffCell {
                                line_no: ol,
                                kind: DiffLineKind::Delete,
                                text: clean,
                            });
                        }
                        ChangeTag::Insert => {
                            additions += 1;
                            let nl = change.new_index().map(|i| i + 1);
                            unified.push(UnifiedDiffLine {
                                kind: DiffLineKind::Add,
                                old_line: None,
                                new_line: nl,
                                text: clean.clone(),
                            });
                            pending_add.push(SplitDiffCell {
                                line_no: nl,
                                kind: DiffLineKind::Add,
                                text: clean,
                            });
                        }
                    }
                }
            }
            flush_pending(&mut pending_del, &mut pending_add, &mut split);
        }

        Self {
            path,
            additions,
            deletions,
            unified,
            split,
        }
    }

    /// Parse standard git unified diff output (`diff --git ...`) into `DiffDocument`s.
    pub fn parse_unified_patch(patch: &str) -> Vec<Self> {
        let mut docs = Vec::new();
        let mut current_path: Option<String> = None;
        let mut additions = 0usize;
        let mut deletions = 0usize;
        let mut unified: Vec<UnifiedDiffLine> = Vec::new();
        let mut split: Vec<SplitDiffRow> = Vec::new();
        let mut pending_del: Vec<SplitDiffCell> = Vec::new();
        let mut pending_add: Vec<SplitDiffCell> = Vec::new();
        let mut old_ln = 0usize;
        let mut new_ln = 0usize;
        let mut in_hunk = false;

        let flush_pending = |del: &mut Vec<SplitDiffCell>,
                             add: &mut Vec<SplitDiffCell>,
                             rows: &mut Vec<SplitDiffRow>| {
            let max_len = del.len().max(add.len());
            for i in 0..max_len {
                rows.push(SplitDiffRow {
                    left: del.get(i).cloned(),
                    right: add.get(i).cloned(),
                    is_hunk_header: false,
                    header_text: String::new(),
                });
            }
            del.clear();
            add.clear();
        };

        let finish_doc = |docs: &mut Vec<Self>,
                          current_path: &mut Option<String>,
                          additions: &mut usize,
                          deletions: &mut usize,
                          unified: &mut Vec<UnifiedDiffLine>,
                          split: &mut Vec<SplitDiffRow>,
                          pending_del: &mut Vec<SplitDiffCell>,
                          pending_add: &mut Vec<SplitDiffCell>| {
            flush_pending(pending_del, pending_add, split);
            if let Some(path) = current_path.take()
                && (!unified.is_empty() || *additions > 0 || *deletions > 0)
            {
                docs.push(Self {
                    path,
                    additions: *additions,
                    deletions: *deletions,
                    unified: std::mem::take(unified),
                    split: std::mem::take(split),
                });
            }
            *additions = 0;
            *deletions = 0;
            unified.clear();
            split.clear();
        };

        for raw in patch.lines() {
            let line = raw.trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("diff --git ") {
                finish_doc(
                    &mut docs,
                    &mut current_path,
                    &mut additions,
                    &mut deletions,
                    &mut unified,
                    &mut split,
                    &mut pending_del,
                    &mut pending_add,
                );
                in_hunk = false;
                let path = rest
                    .split_once(" b/")
                    .map(|(_, b)| b.trim_matches('"').to_string())
                    .unwrap_or_else(|| rest.to_string());
                current_path = Some(path);
                continue;
            }
            if let Some(p) = line.strip_prefix("+++ b/") {
                current_path = Some(p.trim_matches('"').to_string());
                continue;
            }
            if line.starts_with("+++ /dev/null") || line.starts_with("--- ") {
                continue;
            }
            if line.starts_with("@@ ") {
                flush_pending(&mut pending_del, &mut pending_add, &mut split);
                in_hunk = true;
                if let Some((o, n)) = parse_hunk_starts(line) {
                    old_ln = o;
                    new_ln = n;
                }
                unified.push(UnifiedDiffLine {
                    kind: DiffLineKind::HunkHeader,
                    old_line: None,
                    new_line: None,
                    text: line.to_string(),
                });
                split.push(SplitDiffRow {
                    left: None,
                    right: None,
                    is_hunk_header: true,
                    header_text: line.to_string(),
                });
                continue;
            }
            if !in_hunk || current_path.is_none() {
                continue;
            }
            if let Some(text) = line.strip_prefix('+') {
                additions += 1;
                let nl = new_ln;
                new_ln += 1;
                unified.push(UnifiedDiffLine {
                    kind: DiffLineKind::Add,
                    old_line: None,
                    new_line: Some(nl),
                    text: text.to_string(),
                });
                pending_add.push(SplitDiffCell {
                    line_no: Some(nl),
                    kind: DiffLineKind::Add,
                    text: text.to_string(),
                });
            } else if let Some(text) = line.strip_prefix('-') {
                deletions += 1;
                let ol = old_ln;
                old_ln += 1;
                unified.push(UnifiedDiffLine {
                    kind: DiffLineKind::Delete,
                    old_line: Some(ol),
                    new_line: None,
                    text: text.to_string(),
                });
                pending_del.push(SplitDiffCell {
                    line_no: Some(ol),
                    kind: DiffLineKind::Delete,
                    text: text.to_string(),
                });
            } else if let Some(text) = line.strip_prefix(' ') {
                flush_pending(&mut pending_del, &mut pending_add, &mut split);
                let (ol, nl) = (old_ln, new_ln);
                old_ln += 1;
                new_ln += 1;
                unified.push(UnifiedDiffLine {
                    kind: DiffLineKind::Context,
                    old_line: Some(ol),
                    new_line: Some(nl),
                    text: text.to_string(),
                });
                split.push(SplitDiffRow {
                    left: Some(SplitDiffCell {
                        line_no: Some(ol),
                        kind: DiffLineKind::Context,
                        text: text.to_string(),
                    }),
                    right: Some(SplitDiffCell {
                        line_no: Some(nl),
                        kind: DiffLineKind::Context,
                        text: text.to_string(),
                    }),
                    is_hunk_header: false,
                    header_text: String::new(),
                });
            }
        }

        finish_doc(
            &mut docs,
            &mut current_path,
            &mut additions,
            &mut deletions,
            &mut unified,
            &mut split,
            &mut pending_del,
            &mut pending_add,
        );
        docs
    }
}

fn parse_hunk_starts(header: &str) -> Option<(usize, usize)> {
    let rest = header.strip_prefix("@@ -")?;
    let (old_part, rest) = rest.split_once(" +")?;
    let old_start = old_part
        .split_once(',')
        .map_or(old_part, |(s, _)| s)
        .parse()
        .ok()?;
    let new_part = rest.split_once(" @@")?.0;
    let new_start = new_part
        .split_once(',')
        .map_or(new_part, |(s, _)| s)
        .parse()
        .ok()?;
    Some((old_start, new_start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_unified_and_split_diffs() {
        let doc = DiffDocument::from_texts(
            "src/lib.rs",
            "fn a() {\n    let x = 1;\n}\n",
            "fn a() {\n    let x = 2;\n    let y = 3;\n}\n",
        );
        assert_eq!(doc.additions, 2);
        assert_eq!(doc.deletions, 1);
        assert!(
            doc.unified
                .iter()
                .any(|l| l.kind == DiffLineKind::HunkHeader)
        );
        assert!(
            doc.split
                .iter()
                .any(|r| r.left.is_some() && r.right.is_some())
        );
    }

    #[test]
    fn parses_git_unified_patch_into_documents() {
        let patch = "\
diff --git a/src/a.rs b/src/a.rs
index 111..222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,4 @@
 fn main() {
-    old();
+    new();
+    extra();
 }
diff --git a/README.md b/README.md
--- a/README.md
+++ b/README.md
@@ -1,1 +1,1 @@
-hello
+world
";
        let docs = DiffDocument::parse_unified_patch(patch);
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].path, "src/a.rs");
        assert_eq!((docs[0].additions, docs[0].deletions), (2, 1));
        assert_eq!(docs[1].path, "README.md");
        assert_eq!((docs[1].additions, docs[1].deletions), (1, 1));
    }
}
