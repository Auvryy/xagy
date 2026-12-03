use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{AppState, Focus, ToolStatus};
use crate::config::VisualizerMode;
use crate::ui::layout::{adjust_scroll, draw_hline, render_sleek_scrollbar};
use crate::visualizer::render_pulse_mini;

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render_sidebar(frame: &mut Frame, area: Rect, app: &mut AppState) {
    // Only show mini pulse ribbon in sidebar once a conversation is active
    // (avoids duplicating the welcome ribbon while the main pane already shows it)
    let show_mini =
        !app.turns.is_empty() && app.visualizer_mode == VisualizerMode::Mini && area.height >= 18;

    if show_mini {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(8),    // Tools & Changed Files
                Constraint::Length(1), // Hairline divider
                Constraint::Length(5), // Braille Harmonic Pulse Ribbon
                Constraint::Length(1), // Quiet velocity readout
            ])
            .split(area);
        render_tree_panel(frame, chunks[0], app);
        draw_hline(
            chunks[1],
            frame.buffer_mut(),
            app.palette.divider,
            app.palette.bg_base,
            None,
        );
        render_pulse_mini(chunks[2], frame.buffer_mut(), &app.visualizer, &app.palette);
        render_mini_telemetry(frame, chunks[3], app);
    } else {
        render_tree_panel(frame, area, app);
    }
}

fn render_tree_panel(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let is_focused = app.focus == Focus::Sidebar;

    let inner = Rect {
        x: area.x.saturating_add(1),
        y: area.y,
        width: area.width.saturating_sub(2).max(10),
        height: area.height,
    };
    let inner_w = inner.width as usize;

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut selected_line_idx: Option<usize> = None;
    let spin = SPINNER[app.spinner_tick % SPINNER.len()];

    lines.push(Line::from(vec![
        Span::styled(
            format!("Tools ({})", app.tool_calls.len()),
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  Tab", Style::default().fg(p.fg_dim).bg(bg)),
    ]));

    if app.tool_calls.is_empty() {
        lines.push(Line::from(Span::styled(
            "  None yet",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        for (idx, tc) in app.tool_calls.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == idx;
            if selected {
                selected_line_idx = Some(lines.len());
            }
            let (sym, col) = match tc.status {
                ToolStatus::Completed => ('✓', p.success),
                ToolStatus::Failed => ('✗', p.error),
                ToolStatus::InProgress | ToolStatus::Pending => (spin, p.warning),
            };
            let cursor = if selected { "▸" } else { " " };
            let label = short_label(
                &format!("{} {}", tc.name, tc.title),
                inner_w.saturating_sub(5),
            );
            lines.push(Line::from(vec![
                Span::styled(
                    cursor.to_string(),
                    Style::default().fg(p.accent_primary).bg(bg),
                ),
                Span::styled(format!("{sym} "), Style::default().fg(col).bg(bg)),
                Span::styled(
                    label,
                    Style::default()
                        .fg(if selected {
                            p.fg_primary
                        } else {
                            p.fg_secondary
                        })
                        .bg(bg),
                ),
            ]));
        }
    }

    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        format!("Files ({})", app.changed_files.len()),
        Style::default()
            .fg(p.accent_secondary)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    )));

    if app.changed_files.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No diffs yet",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        let base_idx = app.tool_calls.len();
        for (i, f) in app.changed_files.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == base_idx + i;
            if selected {
                selected_line_idx = Some(lines.len());
            }
            let cursor = if selected { "▸" } else { " " };
            let name = short_label(&f.path, inner_w.saturating_sub(13));
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{cursor}M "),
                    Style::default().fg(p.accent_primary).bg(bg),
                ),
                Span::styled(
                    name,
                    Style::default()
                        .fg(if selected {
                            p.fg_primary
                        } else {
                            p.fg_secondary
                        })
                        .bg(bg),
                ),
                Span::styled(
                    format!(" +{}", f.additions),
                    Style::default().fg(p.diff_add_fg).bg(bg),
                ),
                Span::styled(
                    format!(" -{}", f.deletions),
                    Style::default().fg(p.diff_del_fg).bg(bg),
                ),
            ]));
        }
        lines.push(Line::from(Span::styled(
            "  Enter / d  inspect diff",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    }

    let total_lines = lines.len();
    let view_h = inner.height as usize;
    if let Some(sel_y) = selected_line_idx {
        adjust_scroll(&mut app.sidebar_scroll, sel_y, view_h);
    }
    let max_scroll = total_lines.saturating_sub(view_h);
    app.sidebar_scroll = app.sidebar_scroll.min(max_scroll);

    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::default().bg(bg))
            .scroll((app.sidebar_scroll as u16, 0)),
        inner,
    );

    if total_lines > view_h {
        let sb_area = Rect {
            x: area.x + area.width.saturating_sub(1),
            y: area.y,
            width: 1,
            height: area.height,
        };
        render_sleek_scrollbar(frame, sb_area, total_lines, view_h, app.sidebar_scroll, p);
    }
}

fn render_mini_telemetry(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let inner = Rect {
        x: area.x.saturating_add(1),
        y: area.y,
        width: area.width.saturating_sub(2).max(10),
        height: area.height,
    };

    let line = Line::from(vec![
        Span::styled(
            format!("{:.1} t/s", app.visualizer.tok_per_sec),
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "  ·  peak {:.1}  ·  [v] pulse",
                app.visualizer.peak_tok_per_sec
            ),
            Style::default().fg(p.fg_dim).bg(bg),
        ),
    ]);

    frame.render_widget(Paragraph::new(line).style(Style::default().bg(bg)), inner);
}

fn short_label(s: &str, max_c: usize) -> String {
    if max_c <= 2 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_c {
        s.to_string()
    } else {
        let tail: String = s.chars().skip(count.saturating_sub(max_c - 1)).collect();
        format!("…{tail}")
    }
}
