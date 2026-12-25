use std::hash::{DefaultHasher, Hash, Hasher};

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::AppState;
use crate::app::state::{ChangedFileRecord, DiffMode, display_path, wrap_code};
use crate::config::DiffStyle;
use crate::diff::{DiffDocument, DiffLineKind, SplitDiffCell};
use crate::markdown::{Join, Row};
use crate::theme::ThemePalette;
use crate::ui::layout::{draw_hline, render_sleek_scrollbar};
use crate::ui::modals::{put_str, text_width};

/// Parsed `/diff` filter supporting `f:<pat>`, `-f:<pat>`, and content search terms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffFilter {
    pub include_paths: Vec<String>,
    pub exclude_paths: Vec<String>,
    pub content_terms: Vec<String>,
}

impl DiffFilter {
    pub fn is_empty(&self) -> bool {
        self.include_paths.is_empty()
            && self.exclude_paths.is_empty()
            && self.content_terms.is_empty()
    }
}

pub fn parse_diff_filter(raw: &str) -> DiffFilter {
    let mut filter = DiffFilter::default();
    for token in raw.split_whitespace() {
        let lower = token.to_lowercase();
        if let Some(pat) = lower.strip_prefix("-f:") {
            if !pat.is_empty() {
                filter.exclude_paths.push(pat.to_string());
            }
        } else if let Some(pat) = lower.strip_prefix("f:") {
            if !pat.is_empty() {
                filter.include_paths.push(pat.to_string());
            }
        } else {
            filter.content_terms.push(lower);
        }
    }
    filter
}

/// Case-insensitive glob match (`*` and `?`), or substring match when no wildcard is present.
pub fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    let p = pattern.replace('\\', "/").to_lowercase();
    let t = text.replace('\\', "/").to_lowercase();
    if !p.contains('*') && !p.contains('?') {
        return t.contains(&p);
    }
    let pb: Vec<char> = p.chars().collect();
    let tb: Vec<char> = t.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;
    while ti < tb.len() {
        if pi < pb.len() && (pb[pi] == '?' || pb[pi] == tb[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pb.len() && pb[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < pb.len() && pb[pi] == '*' {
        pi += 1;
    }
    pi == pb.len()
}

pub fn path_matches(path: &str, filter: &DiffFilter) -> bool {
    if !filter.include_paths.is_empty()
        && !filter
            .include_paths
            .iter()
            .any(|pat| wildcard_match_ci(pat, path))
    {
        return false;
    }
    if filter
        .exclude_paths
        .iter()
        .any(|pat| wildcard_match_ci(pat, path))
    {
        return false;
    }
    true
}

pub fn file_matches_filter(file: &ChangedFileRecord, filter: &DiffFilter) -> bool {
    if filter.is_empty() {
        return true;
    }
    if !path_matches(&file.path, filter) {
        return false;
    }
    filter.content_terms.iter().all(|term| {
        file.path.to_lowercase().contains(term)
            || file
                .latest_diff
                .unified
                .iter()
                .any(|l| l.kind != DiffLineKind::HunkHeader && l.text.to_lowercase().contains(term))
    })
}

/// The open diff as rows for the screen, until it or the look changes.
#[derive(Debug, Default)]
pub struct DiffRows {
    key: u64,
    rows: Vec<Row>,
}

/// Columns for the line number and sign in the split view.
const SPLIT_GUTTER: usize = 7;
const UNIFIED_GUTTER: usize = 12;

pub fn render_diff_inspector(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let active_files_len = app.active_diff_files().len();
    let matched = app.filtered_changed_file_indices();
    if !matched.is_empty() && !matched.contains(&app.diff_selected_file) {
        app.diff_selected_file = matched[0];
        app.diff_scroll = 0;
    }
    let parsed = parse_diff_filter(&app.diff_filter);
    let show_filter_bar = app.diff_filter_editing || !app.diff_filter.is_empty();
    let show_comment_bar = app.diff_comment_editing;
    let p = &app.palette;
    let bg = p.bg_base;

    let mut constraints = vec![Constraint::Length(1), Constraint::Length(1)];
    if show_filter_bar {
        constraints.push(Constraint::Length(1));
    }
    if show_comment_bar {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(1));
    constraints.push(Constraint::Min(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);
    let mut ci = 0usize;
    let header_area = chunks[ci];
    ci += 1;
    let mode_area = chunks[ci];
    ci += 1;
    let filter_area = if show_filter_bar {
        let a = chunks[ci];
        ci += 1;
        Some(a)
    } else {
        None
    };
    let comment_area = if show_comment_bar {
        let a = chunks[ci];
        ci += 1;
        Some(a)
    } else {
        None
    };
    let hline_area = chunks[ci];
    let body_area = chunks[ci + 1];

    let other = match app.diff_style {
        DiffStyle::Unified => "split",
        DiffStyle::Split => "unified",
    };
    let esc_hint = if !app.diff_filter.is_empty() {
        "[Esc] clear"
    } else {
        "[Esc] close"
    };
    let mut hints = vec![
        esc_hint.to_string(),
        "[c] comment".to_string(),
        "[/] filter".to_string(),
        format!("[s] {other}"),
    ];
    if !app.diff_comments.is_empty() {
        hints.insert(1, format!("[S] send {}", app.diff_comments.len()));
    }
    if matched.is_empty() {
        hints.insert(1, format!("[n/p] 0/{active_files_len}"));
    } else if matched.len() > 1 || !app.diff_filter.is_empty() {
        let pos = matched
            .iter()
            .position(|&i| i == app.diff_selected_file)
            .unwrap_or(0)
            + 1;
        hints.insert(1, format!("[n/p] file {pos}/{}", matched.len()));
    }

    let bold = Style::default().bg(bg).add_modifier(Modifier::BOLD);
    let active_file = (!matched.is_empty())
        .then(|| app.active_diff_files().get(app.diff_selected_file))
        .flatten()
        .cloned();
    let counts = active_file.as_ref().map(|f| {
        [
            (format!("  +{}", f.latest_diff.additions), p.diff_add_fg),
            (format!(" -{}", f.latest_diff.deletions), p.diff_del_fg),
        ]
    });
    let counts_w: u16 = counts
        .as_ref()
        .map_or(0, |cs| cs.iter().map(|c| text_width(&c.0)).sum());
    let title_w = text_width("  DIFF // ");
    let room = area.width.saturating_sub(title_w + counts_w + 4);
    while hints.len() > 1 && text_width(&hints.join("  ")) + 16 > room {
        hints.pop();
    }
    let hints = hints.join("  ");
    let display_name = active_file
        .as_ref()
        .map_or("(no changes)", |f| f.latest_diff.path.as_str());
    let path = display_path(
        display_name,
        room.saturating_sub(text_width(&hints)).max(8) as usize,
    );
    let mut spans = vec![
        Span::styled("  DIFF // ", bold.fg(p.accent_primary)),
        Span::styled(path, bold.fg(p.fg_primary)),
    ];
    if let Some(cs) = counts {
        for (text, color) in cs {
            spans.push(Span::styled(text, Style::default().fg(color).bg(bg)));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), header_area);
    let hints_w = text_width(&hints);
    put_str(
        frame.buffer_mut(),
        header_area.right().saturating_sub(hints_w + 2),
        header_area.y,
        &hints,
        Style::default().fg(p.fg_dim).bg(bg),
        hints_w,
    );

    // Mode bar: [1] All Changes · [2] Per Turn · [3] Commit Tree + active turn/commit info
    {
        let mut mode_spans = vec![Span::styled("  ", Style::default().bg(bg))];
        let all_count = if !app.changed_files.is_empty() {
            app.changed_files.len()
        } else {
            app.diff_git_files.len()
        };
        let modes = [
            (DiffMode::AllChanges, format!("[1] All ({all_count})")),
            (
                DiffMode::PerTurn,
                format!("[2] Per Turn ({})", app.turn_diffs.len()),
            ),
            (
                DiffMode::CommitTree,
                format!("[3] Commits ({})", app.diff_commits.len()),
            ),
        ];
        for (idx, (m, lbl)) in modes.into_iter().enumerate() {
            if idx > 0 {
                mode_spans.push(Span::styled(" · ", Style::default().fg(p.fg_dim).bg(bg)));
            }
            let st = if app.diff_mode == m {
                bold.fg(p.accent_primary)
            } else {
                Style::default().fg(p.fg_muted).bg(bg)
            };
            mode_spans.push(Span::styled(lbl, st));
        }
        match app.diff_mode {
            DiffMode::PerTurn => {
                if let Some(g) = app.turn_diffs.get(app.diff_selected_turn) {
                    let info = format!(
                        "   [ / ] Turn {}/{}: {}",
                        app.diff_selected_turn + 1,
                        app.turn_diffs.len(),
                        g.label
                    );
                    mode_spans.push(Span::styled(info, Style::default().fg(p.fg_dim).bg(bg)));
                }
            }
            DiffMode::CommitTree => {
                if app.diff_commits_loading {
                    mode_spans.push(Span::styled(
                        "   Loading git commits…",
                        Style::default().fg(p.fg_dim).bg(bg),
                    ));
                } else if let Some(c) = app.diff_commits.get(app.diff_selected_commit) {
                    let info = format!("   [ / ] {} ({}) {}", c.hash, c.date, c.subject);
                    mode_spans.push(Span::styled(info, Style::default().fg(p.fg_dim).bg(bg)));
                }
            }
            DiffMode::AllChanges => {}
        }
        frame.render_widget(Paragraph::new(Line::from(mode_spans)), mode_area);
    }

    if let Some(fa) = filter_area {
        let count_lbl = format!("{}/{} files", matched.len(), active_files_len);
        let count_w = text_width(&count_lbl);
        let label = "  Filter: ";
        let label_w = text_width(label);
        let label_style = if app.diff_filter_editing {
            bold.fg(p.accent_primary)
        } else {
            Style::default().fg(p.fg_muted).bg(bg)
        };
        let buf = frame.buffer_mut();
        put_str(buf, fa.x, fa.y, label, label_style, label_w);
        let query_room = fa.width.saturating_sub(label_w + count_w + 4);
        if app.diff_filter.is_empty() && app.diff_filter_editing {
            put_str(buf, fa.x + label_w, fa.y, "▏", bold.fg(p.accent_primary), 1);
            if query_room > 2 {
                put_str(
                    buf,
                    fa.x + label_w + 1,
                    fa.y,
                    "type text, f:*.rs, or -f:tests…",
                    Style::default().fg(p.fg_dim).bg(bg),
                    query_room - 1,
                );
            }
        } else {
            let mut shown = app.diff_filter.as_str();
            let max_text = query_room.saturating_sub(u16::from(app.diff_filter_editing));
            while text_width(shown) > max_text {
                let mut chars = shown.chars();
                chars.next();
                shown = chars.as_str();
            }
            let text = if app.diff_filter_editing {
                format!("{shown}▏")
            } else {
                shown.to_string()
            };
            put_str(
                buf,
                fa.x + label_w,
                fa.y,
                &text,
                Style::default().fg(p.fg_primary).bg(bg),
                query_room,
            );
        }
        put_str(
            buf,
            fa.right().saturating_sub(count_w + 2),
            fa.y,
            &count_lbl,
            Style::default().fg(p.fg_dim).bg(bg),
            count_w,
        );
    }

    if let Some(ca) = comment_area {
        let target_lbl = app
            .diff_comment_target
            .as_ref()
            .map_or("line", |(_, lr, _)| lr.as_str());
        let label = format!("  Comment ({target_lbl}): ");
        let label_w = text_width(&label);
        let hint = "Enter save · Esc cancel";
        let hint_w = text_width(hint);
        let buf = frame.buffer_mut();
        put_str(buf, ca.x, ca.y, &label, bold.fg(p.warning), label_w);
        let room_w = ca.width.saturating_sub(label_w + hint_w + 4);
        let mut shown = app.diff_comment_draft.as_str();
        while text_width(shown) > room_w.saturating_sub(1) {
            let mut chars = shown.chars();
            chars.next();
            shown = chars.as_str();
        }
        put_str(
            buf,
            ca.x + label_w,
            ca.y,
            &format!("{shown}▏"),
            Style::default().fg(p.fg_primary).bg(bg),
            room_w,
        );
        put_str(
            buf,
            ca.right().saturating_sub(hint_w + 2),
            ca.y,
            hint,
            Style::default().fg(p.fg_dim).bg(bg),
            hint_w,
        );
    }

    draw_hline(hline_area, frame.buffer_mut(), p.divider, bg, None);

    let inner = Rect {
        x: body_area.x.saturating_add(2),
        y: body_area.y,
        width: body_area.width.saturating_sub(4),
        height: body_area.height,
    };

    let Some(file) = active_file.as_ref() else {
        app.diff_max_scroll = 0;
        app.diff_scroll = 0;
        let msg = if !app.diff_filter.is_empty() {
            format!(
                "No changed files match \"{}\" (press / to edit or Esc to clear)",
                app.diff_filter
            )
        } else if app.diff_mode == DiffMode::CommitTree && app.diff_commits_loading {
            "Loading recent commits from git…".to_string()
        } else if app.diff_mode == DiffMode::CommitTree {
            "No git commits found in this folder (press 1 for All Changes)".to_string()
        } else if app.diff_mode == DiffMode::PerTurn {
            "No per-turn diffs yet (press 1 for All Changes or 3 for Commit Tree)".to_string()
        } else if app.diff_mode == DiffMode::AllChanges && app.diff_git_loading {
            "Loading uncommitted git changes…".to_string()
        } else {
            "No file diffs in this view (press 3 for Commit Tree)".to_string()
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                msg,
                Style::default().fg(p.fg_dim).bg(bg),
            ))),
            inner,
        );
        return;
    };
    let doc = &file.latest_diff;
    let file_comments: Vec<_> = app
        .diff_comments
        .iter()
        .filter(|c| c.path == doc.path)
        .collect();

    let key = {
        let mut hasher = DefaultHasher::new();
        (&doc.path, &app.diff_filter, app.diff_mode as u8).hash(&mut hasher);
        for line in &doc.unified {
            (&line.text, line.old_line, line.new_line).hash(&mut hasher);
        }
        for c in &file_comments {
            (&c.line_ref, &c.text).hash(&mut hasher);
        }
        let look = format!("{:?}{p:?}", app.diff_style);
        (inner.width, look).hash(&mut hasher);
        hasher.finish()
    };
    if app.diff_rows.key != key {
        let mut rows = Vec::new();
        for c in &file_comments {
            let note = Line::from(vec![
                Span::styled(format!("  » [{}] ", c.line_ref), bold.fg(p.warning)),
                Span::styled(c.text.clone(), Style::default().fg(p.warning).bg(bg)),
            ]);
            rows.push(Row::from(note));
        }
        let diff_body = match app.diff_style {
            DiffStyle::Unified => unified(doc, inner.width as usize, p, &parsed.content_terms),
            DiffStyle::Split => split(doc, inner.width as usize, p, &parsed.content_terms),
        };
        rows.extend(diff_body);
        app.diff_rows = DiffRows { key, rows };
    }

    let total = app.diff_rows.rows.len();
    let view_h = inner.height as usize;
    app.diff_max_scroll = total.saturating_sub(view_h);
    app.diff_scroll = app.diff_scroll.min(app.diff_max_scroll);

    let rows = app.diff_rows.rows.iter().skip(app.diff_scroll).take(view_h);
    let mut lines = Vec::with_capacity(view_h);
    for (y, row) in (inner.y..).zip(rows) {
        app.copy_rows.insert(y, (inner.x + row.gutter, row.join));
        lines.push(row.line.clone());
    }
    if app.diff_style == DiffStyle::Split {
        // The mouse selects text of one side
        let (gutter, half) = (SPLIT_GUTTER as u16, half_width(inner.width as usize) as u16);
        for x in [inner.x, inner.x + half + 3] {
            app.copy_panes.push(Rect {
                x: x + gutter,
                width: half.saturating_sub(gutter),
                ..inner
            });
        }
    }
    frame.render_widget(Paragraph::new(lines).style(Style::default().bg(bg)), inner);

    if total > view_h {
        let sb_area = Rect {
            x: body_area.x + body_area.width.saturating_sub(1),
            width: 1,
            ..body_area
        };
        render_sleek_scrollbar(frame, sb_area, total, view_h, app.diff_scroll, p);
    }
}

fn hunk(text: &str, p: &ThemePalette) -> Row {
    let style = Style::default()
        .fg(p.diff_hunk_fg)
        .bg(p.bg_base)
        .add_modifier(Modifier::BOLD);
    Line::from(Span::styled(text.to_string(), style)).into()
}

fn number(line: Option<usize>, width: usize) -> String {
    let text = line.map(|n| n.to_string()).unwrap_or_default();
    format!("{text:>width$}")
}

fn match_term_at(chars: &[(usize, char)], start: usize, term: &[char]) -> Option<usize> {
    if term.is_empty() {
        return None;
    }
    let mut ti = 0usize;
    let mut i = start;
    while ti < term.len() {
        let (_, ch) = *chars.get(i)?;
        for lc in ch.to_lowercase() {
            if term.get(ti) != Some(&lc) {
                return None;
            }
            ti += 1;
        }
        i += 1;
    }
    Some(i)
}

fn highlight_terms_spans(
    text: &str,
    terms: &[String],
    base: Style,
    hl: Style,
) -> Vec<Span<'static>> {
    if terms.is_empty() || text.is_empty() {
        return vec![Span::styled(text.to_string(), base)];
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let parsed_terms: Vec<Vec<char>> = terms
        .iter()
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().collect())
        .collect();
    let mut out = Vec::new();
    let mut run_start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let best_end = parsed_terms
            .iter()
            .filter_map(|t| match_term_at(&chars, i, t))
            .max();
        if let Some(end_idx) = best_end {
            let match_start = chars[i].0;
            let match_end = chars.get(end_idx).map_or(text.len(), |&(b, _)| b);
            if run_start < match_start {
                out.push(Span::styled(text[run_start..match_start].to_string(), base));
            }
            out.push(Span::styled(text[match_start..match_end].to_string(), hl));
            run_start = match_end;
            i = end_idx;
        } else {
            i += 1;
        }
    }
    if run_start < text.len() {
        out.push(Span::styled(text[run_start..].to_string(), base));
    }
    if out.is_empty() {
        out.push(Span::styled(String::new(), base));
    }
    out
}

fn unified(doc: &DiffDocument, width: usize, p: &ThemePalette, terms: &[String]) -> Vec<Row> {
    let mut out = Vec::new();
    for l in &doc.unified {
        let (sign, number_fg, fg, bg) = match l.kind {
            DiffLineKind::HunkHeader => {
                out.push(hunk(&l.text, p));
                continue;
            }
            DiffLineKind::Context => (' ', p.fg_dim, p.fg_secondary, p.bg_base),
            DiffLineKind::Add => ('+', p.diff_add_fg, p.diff_add_fg, p.diff_add_bg),
            DiffLineKind::Delete => ('-', p.diff_del_fg, p.diff_del_fg, p.diff_del_bg),
        };
        let (old, new) = (number(l.old_line, 4), number(l.new_line, 4));
        let mut gutter = format!("{old} {new} {sign} ");
        let gutter_w = gutter.len();
        let text_style = Style::default().fg(fg).bg(bg);
        let hl_style = Style::default()
            .fg(fg)
            .bg(bg)
            .add_modifier(Modifier::BOLD | Modifier::REVERSED);
        let mut join = Join::Newline;
        for part in wrap_code(&l.text, width.saturating_sub(gutter_w)) {
            let mut spans = vec![Span::styled(gutter, Style::default().fg(number_fg).bg(bg))];
            spans.extend(highlight_terms_spans(&part, terms, text_style, hl_style));
            out.push(Row {
                line: Line::from(spans),
                gutter: gutter_w as u16,
                join,
                links: Vec::new(),
            });
            gutter = " ".repeat(gutter_w.max(UNIFIED_GUTTER));
            join = Join::Nothing;
        }
    }
    out
}

fn half_width(width: usize) -> usize {
    width.saturating_sub(3) / 2
}

fn split(doc: &DiffDocument, width: usize, p: &ThemePalette, terms: &[String]) -> Vec<Row> {
    let half = half_width(width);
    let divider = || Span::styled(" │ ", Style::default().fg(p.divider).bg(p.bg_base));
    let mut out = Vec::new();
    for row in &doc.split {
        if row.is_hunk_header {
            out.push(hunk(&row.header_text, p));
            continue;
        }
        let parts = |cell: &Option<SplitDiffCell>| match cell {
            Some(c) => wrap_code(&c.text, half.saturating_sub(SPLIT_GUTTER)),
            None => Vec::new(),
        };
        let (left, right) = (parts(&row.left), parts(&row.right));
        for i in 0..left.len().max(right.len()).max(1) {
            let mut line = Line::default();
            for sp in split_cell(row.left.as_ref(), left.get(i), i == 0, half, p, terms) {
                line.push_span(sp);
            }
            line.push_span(divider());
            for sp in split_cell(row.right.as_ref(), right.get(i), i == 0, half, p, terms) {
                line.push_span(sp);
            }
            out.push(Row {
                line,
                gutter: 0,
                join: if i == 0 { Join::Newline } else { Join::Nothing },
                links: Vec::new(),
            });
        }
    }
    out
}

fn split_cell(
    cell: Option<&SplitDiffCell>,
    text: Option<&String>,
    first: bool,
    width: usize,
    p: &ThemePalette,
    terms: &[String],
) -> Vec<Span<'static>> {
    let (Some(cell), Some(text)) = (cell, text) else {
        return vec![Span::styled(
            " ".repeat(width),
            Style::default().bg(p.bg_base),
        )];
    };
    let (fg, bg, sign) = match cell.kind {
        DiffLineKind::Add => (p.diff_add_fg, p.diff_add_bg, '+'),
        DiffLineKind::Delete => (p.diff_del_fg, p.diff_del_bg, '-'),
        _ => (p.fg_secondary, p.bg_base, ' '),
    };
    let gutter = if first {
        format!("{} {sign} ", number(cell.line_no, 4))
    } else {
        " ".repeat(SPLIT_GUTTER)
    };
    let pad = width.saturating_sub(SPLIT_GUTTER + text_width(text) as usize);
    let base = Style::default().fg(fg).bg(bg);
    let hl = base.add_modifier(Modifier::BOLD | Modifier::REVERSED);
    let mut spans = vec![Span::styled(gutter, base)];
    spans.extend(highlight_terms_spans(text, terms, base, hl));
    if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), base));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_diff_filter_and_matches_paths_and_content() {
        let parsed = parse_diff_filter("f:src/*.rs -f:*test* PrintLn");
        assert_eq!(parsed.include_paths, vec!["src/*.rs"]);
        assert_eq!(parsed.exclude_paths, vec!["*test*"]);
        assert_eq!(parsed.content_terms, vec!["println"]);

        assert!(wildcard_match_ci("src/*.rs", "src/ui/diff.rs"));
        assert!(!wildcard_match_ci("src/*.rs", "docs/readme.md"));
        assert!(wildcard_match_ci("ui/", "src/ui/diff.rs"));
        assert!(wildcard_match_ci("src\\*.rs", "src/main.rs"));
        assert!(wildcard_match_ci("a?c.rs", "abc.rs"));
        assert!(!wildcard_match_ci("a?c.rs", "abbc.rs"));

        let f_main = ChangedFileRecord {
            path: "src/main.rs".to_string(),
            additions: 1,
            deletions: 0,
            latest_diff: DiffDocument::from_texts("src/main.rs", "", "println!(\"hi\");\n"),
            tool_call_id: "1".to_string(),
        };
        let f_test = ChangedFileRecord {
            path: "src/main_test.rs".to_string(),
            additions: 1,
            deletions: 0,
            latest_diff: DiffDocument::from_texts("src/main_test.rs", "", "println!(\"t\");\n"),
            tool_call_id: "2".to_string(),
        };
        let f_doc = ChangedFileRecord {
            path: "docs/note.md".to_string(),
            additions: 1,
            deletions: 0,
            latest_diff: DiffDocument::from_texts("docs/note.md", "", "println example\n"),
            tool_call_id: "3".to_string(),
        };

        assert!(file_matches_filter(&f_main, &parsed));
        assert!(!file_matches_filter(&f_test, &parsed));
        assert!(!file_matches_filter(&f_doc, &parsed));
        assert!(file_matches_filter(&f_doc, &DiffFilter::default()));
        assert!(!file_matches_filter(
            &f_main,
            &parse_diff_filter("nonexistent")
        ));
    }
}
