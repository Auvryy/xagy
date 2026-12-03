use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use crate::app::AppState;
use crate::config::DiffStyle;
use crate::diff::{DiffLineKind, SplitDiffCell};

pub fn render_diff_inspector(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let Some(file) = app.changed_files.get(app.diff_selected_file) else {
        return;
    };
    let doc = &file.latest_diff;
    let title = format!(
        " Diff: {} (+{} -{}) · [{}] [s] toggle · [n/p] file · [Esc] close ",
        doc.path,
        doc.additions,
        doc.deletions,
        app.diff_style.label()
    );

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(p.border_focus))
        .style(Style::default().bg(p.bg_base));

    let inner_w = area.width.saturating_sub(3) as usize;
    let lines: Vec<Line<'static>> = match app.diff_style {
        DiffStyle::Unified => doc
            .unified
            .iter()
            .map(|l| match l.kind {
                DiffLineKind::HunkHeader => Line::from(Span::styled(
                    l.text.clone(),
                    Style::default()
                        .fg(p.diff_hunk_fg)
                        .add_modifier(Modifier::BOLD),
                )),
                DiffLineKind::Context => {
                    let old_s = l
                        .old_line
                        .map_or_else(|| "    ".to_string(), |n| format!("{n:>4}"));
                    let new_s = l
                        .new_line
                        .map_or_else(|| "    ".to_string(), |n| format!("{n:>4}"));
                    Line::from(vec![
                        Span::styled(format!("{old_s} {new_s}   "), Style::default().fg(p.fg_dim)),
                        Span::styled(l.text.clone(), Style::default().fg(p.fg_secondary)),
                    ])
                }
                DiffLineKind::Add => {
                    let new_s = l
                        .new_line
                        .map_or_else(|| "    ".to_string(), |n| format!("{n:>4}"));
                    Line::from(vec![
                        Span::styled(
                            format!("     {new_s} + "),
                            Style::default().fg(p.diff_add_fg).bg(p.diff_add_bg),
                        ),
                        Span::styled(
                            l.text.clone(),
                            Style::default().fg(p.diff_add_fg).bg(p.diff_add_bg),
                        ),
                    ])
                }
                DiffLineKind::Delete => {
                    let old_s = l
                        .old_line
                        .map_or_else(|| "    ".to_string(), |n| format!("{n:>4}"));
                    Line::from(vec![
                        Span::styled(
                            format!("{old_s}      - "),
                            Style::default().fg(p.diff_del_fg).bg(p.diff_del_bg),
                        ),
                        Span::styled(
                            l.text.clone(),
                            Style::default().fg(p.diff_del_fg).bg(p.diff_del_bg),
                        ),
                    ])
                }
            })
            .collect(),
        DiffStyle::Split => {
            let half_w = inner_w.saturating_sub(3) / 2;
            doc.split
                .iter()
                .map(|row| {
                    if row.is_hunk_header {
                        return Line::from(Span::styled(
                            row.header_text.clone(),
                            Style::default()
                                .fg(p.diff_hunk_fg)
                                .add_modifier(Modifier::BOLD),
                        ));
                    }
                    let mut spans = Vec::new();
                    push_split_cell(&mut spans, row.left.as_ref(), half_w, p);
                    spans.push(Span::styled(" │ ", Style::default().fg(p.border)));
                    push_split_cell(&mut spans, row.right.as_ref(), half_w, p);
                    Line::from(spans)
                })
                .collect()
        }
    };

    let para = Paragraph::new(lines)
        .block(block)
        .scroll((app.diff_scroll as u16, 0));
    frame.render_widget(para, area);
}

fn push_split_cell(
    out: &mut Vec<Span<'static>>,
    cell: Option<&SplitDiffCell>,
    col_w: usize,
    p: &crate::theme::ThemePalette,
) {
    let Some(c) = cell else {
        out.push(Span::styled(" ".repeat(col_w), Style::default()));
        return;
    };
    let (fg, bg, prefix) = match c.kind {
        DiffLineKind::Add => (p.diff_add_fg, p.diff_add_bg, "+"),
        DiffLineKind::Delete => (p.diff_del_fg, p.diff_del_bg, "-"),
        _ => (p.fg_secondary, p.bg_base, " "),
    };
    let num = c
        .line_no
        .map_or_else(|| "   ".to_string(), |n| format!("{n:>3}"));
    let body_w = col_w.saturating_sub(6);
    let body: String = c.text.chars().take(body_w).collect();
    let pad = body_w.saturating_sub(body.chars().count());
    out.push(Span::styled(
        format!("{num} {prefix} {body}{}", " ".repeat(pad)),
        Style::default().fg(fg).bg(bg),
    ));
}
