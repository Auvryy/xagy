use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::AppState;
use crate::config::DiffStyle;
use crate::diff::{DiffLineKind, SplitDiffCell};
use crate::ui::layout::{draw_hline, render_sleek_scrollbar};

pub fn render_diff_inspector(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let Some(file) = app.changed_files.get(app.diff_selected_file) else {
        return;
    };
    let doc = &file.latest_diff;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(3),
        ])
        .split(area);

    let hdr = Line::from(vec![
        Span::styled(
            "  DIFF // ",
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            doc.path.clone(),
            Style::default()
                .fg(p.fg_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  +{}", doc.additions),
            Style::default().fg(p.diff_add_fg).bg(bg),
        ),
        Span::styled(
            format!(" -{}", doc.deletions),
            Style::default().fg(p.diff_del_fg).bg(bg),
        ),
        Span::styled(
            format!(
                "   [{}]  [s] split  [n/p] file  [Esc] close",
                app.diff_style.label().to_uppercase()
            ),
            Style::default().fg(p.fg_dim).bg(bg),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(hdr).style(Style::default().bg(bg)),
        chunks[0],
    );
    draw_hline(chunks[1], frame.buffer_mut(), p.divider, bg, None);

    let inner = Rect {
        x: chunks[2].x.saturating_add(2),
        y: chunks[2].y,
        width: chunks[2].width.saturating_sub(4).max(16),
        height: chunks[2].height,
    };

    let inner_w = inner.width as usize;
    let lines: Vec<Line<'static>> = match app.diff_style {
        DiffStyle::Unified => doc
            .unified
            .iter()
            .map(|l| match l.kind {
                DiffLineKind::HunkHeader => Line::from(Span::styled(
                    l.text.clone(),
                    Style::default()
                        .fg(p.diff_hunk_fg)
                        .bg(bg)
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
                        Span::styled(
                            format!("{old_s} {new_s}   "),
                            Style::default().fg(p.fg_dim).bg(bg),
                        ),
                        Span::styled(l.text.clone(), Style::default().fg(p.fg_secondary).bg(bg)),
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
                                .bg(bg)
                                .add_modifier(Modifier::BOLD),
                        ));
                    }
                    let mut spans = Vec::new();
                    push_split_cell(&mut spans, row.left.as_ref(), half_w, p);
                    spans.push(Span::styled(" │ ", Style::default().fg(p.divider).bg(bg)));
                    push_split_cell(&mut spans, row.right.as_ref(), half_w, p);
                    Line::from(spans)
                })
                .collect()
        }
    };

    let total_lines = lines.len();
    let view_h = inner.height as usize;
    let max_scroll = total_lines.saturating_sub(view_h);
    app.diff_max_scroll = max_scroll;
    app.diff_scroll = app.diff_scroll.min(max_scroll);

    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::default().bg(bg))
            .scroll((app.diff_scroll as u16, 0)),
        inner,
    );

    if total_lines > view_h {
        let sb_area = Rect {
            x: chunks[2].x + chunks[2].width.saturating_sub(1),
            y: chunks[2].y,
            width: 1,
            height: chunks[2].height,
        };
        render_sleek_scrollbar(frame, sb_area, total_lines, view_h, app.diff_scroll, p);
    }
}

fn push_split_cell(
    out: &mut Vec<Span<'static>>,
    cell: Option<&SplitDiffCell>,
    col_w: usize,
    p: &crate::theme::ThemePalette,
) {
    let Some(c) = cell else {
        out.push(Span::styled(
            " ".repeat(col_w),
            Style::default().bg(p.bg_base),
        ));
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
