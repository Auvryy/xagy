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
}
