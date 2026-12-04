use std::hash::{DefaultHasher, Hash, Hasher};

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::AppState;
use crate::app::state::{display_path, wrap_code};
use crate::config::DiffStyle;
use crate::diff::{DiffDocument, DiffLineKind, SplitDiffCell};
use crate::markdown::{Join, Row};
use crate::theme::ThemePalette;
use crate::ui::layout::{draw_hline, render_sleek_scrollbar};
use crate::ui::modals::{put_str, text_width};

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
            Constraint::Min(1),
        ])
        .split(area);

    let other = match app.diff_style {
        DiffStyle::Unified => "split",
        DiffStyle::Split => "unified",
    };
    let mut hints = vec!["[Esc] close".to_string(), format!("[s] {other}")];
    if app.changed_files.len() > 1 {
        let (at, all) = (app.diff_selected_file + 1, app.changed_files.len());
        hints.insert(1, format!("[n/p] file {at}/{all}"));
    }
    let counts = [
        (format!("  +{}", doc.additions), p.diff_add_fg),
        (format!(" -{}", doc.deletions), p.diff_del_fg),
    ];
    let counts_w: u16 = counts.iter().map(|c| text_width(&c.0)).sum();
    let title_w = text_width("  DIFF // ");
    let room = area.width.saturating_sub(title_w + counts_w + 4);
    while hints.len() > 1 && text_width(&hints.join("  ")) + 16 > room {
        hints.pop();
    }
    let hints = hints.join("  ");
    let path = display_path(
        &doc.path,
        room.saturating_sub(text_width(&hints)).max(8) as usize,
    );
    let bold = Style::default().bg(bg).add_modifier(Modifier::BOLD);
    let mut spans = vec![
        Span::styled("  DIFF // ", bold.fg(p.accent_primary)),
        Span::styled(path, bold.fg(p.fg_primary)),
    ];
    for (text, color) in counts {
        spans.push(Span::styled(text, Style::default().fg(color).bg(bg)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), chunks[0]);
    let hints_w = text_width(&hints);
    put_str(
        frame.buffer_mut(),
        chunks[0].right().saturating_sub(hints_w + 2),
        chunks[0].y,
        &hints,
        Style::default().fg(p.fg_dim).bg(bg),
        hints_w,
    );
    draw_hline(chunks[1], frame.buffer_mut(), p.divider, bg, None);

    let inner = Rect {
        x: chunks[2].x.saturating_add(2),
        y: chunks[2].y,
        width: chunks[2].width.saturating_sub(4),
        height: chunks[2].height,
    };
    let key = {
        let mut hasher = DefaultHasher::new();
        for line in &doc.unified {
            (&line.text, line.old_line, line.new_line).hash(&mut hasher);
        }
        let look = format!("{:?}{p:?}", app.diff_style);
        (inner.width, look).hash(&mut hasher);
        hasher.finish()
    };
    if app.diff_rows.key != key {
        let rows = match app.diff_style {
            DiffStyle::Unified => unified(doc, inner.width as usize, p),
            DiffStyle::Split => split(doc, inner.width as usize, p),
        };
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
            x: chunks[2].x + chunks[2].width.saturating_sub(1),
            width: 1,
            ..chunks[2]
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

fn unified(doc: &DiffDocument, width: usize, p: &ThemePalette) -> Vec<Row> {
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
        let mut join = Join::Newline;
        for part in wrap_code(&l.text, width.saturating_sub(gutter_w)) {
            let spans = vec![
                Span::styled(gutter, Style::default().fg(number_fg).bg(bg)),
                Span::styled(part, Style::default().fg(fg).bg(bg)),
            ];
            out.push(Row {
                line: Line::from(spans),
                gutter: gutter_w as u16,
                join,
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

fn split(doc: &DiffDocument, width: usize, p: &ThemePalette) -> Vec<Row> {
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
            line.push_span(split_cell(row.left.as_ref(), left.get(i), i == 0, half, p));
            line.push_span(divider());
            line.push_span(split_cell(
                row.right.as_ref(),
                right.get(i),
                i == 0,
                half,
                p,
            ));
            out.push(Row {
                line,
                gutter: 0,
                join: if i == 0 { Join::Newline } else { Join::Nothing },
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
) -> Span<'static> {
    let (Some(cell), Some(text)) = (cell, text) else {
        return Span::styled(" ".repeat(width), Style::default().bg(p.bg_base));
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
    Span::styled(
        format!("{gutter}{text}{}", " ".repeat(pad)),
        Style::default().fg(fg).bg(bg),
    )
}
