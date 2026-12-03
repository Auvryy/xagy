use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{AppState, Focus, ToolStatus};
use crate::config::VisualizerMode;
use crate::ui::layout::draw_hline;
use crate::visualizer::render_gargantua_mini;

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render_sidebar(frame: &mut Frame, area: Rect, app: &AppState) {
    let show_mini = app.visualizer_mode == VisualizerMode::Mini && area.height >= 20;

    if show_mini {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(8),     // Tools & Changed Files
                Constraint::Length(1),  // Hairline divider
                Constraint::Length(12), // Gargantua mini canvas
                Constraint::Length(2),  // VEL + spectral bars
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
        render_gargantua_mini(chunks[2], frame.buffer_mut(), &app.visualizer, &app.palette);
        render_mini_telemetry(frame, chunks[3], app);
    } else {
        render_tree_panel(frame, area, app);
    }
}

fn render_tree_panel(frame: &mut Frame, area: Rect, app: &AppState) {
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
    let spin = SPINNER[app.spinner_tick % SPINNER.len()];

    lines.push(Line::from(vec![
        Span::styled(
            format!("OPS // TOOLS ({})", app.tool_calls.len()),
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  [Tab]", Style::default().fg(p.fg_dim).bg(bg)),
    ]));

    if app.tool_calls.is_empty() {
        lines.push(Line::from(Span::styled(
            "  standby — no tool calls",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        for (idx, tc) in app.tool_calls.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == idx;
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
        format!("DIFFS // FILES ({})", app.changed_files.len()),
        Style::default()
            .fg(p.accent_secondary)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    )));

    if app.changed_files.is_empty() {
        lines.push(Line::from(Span::styled(
            "  no file diffs yet",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        let base_idx = app.tool_calls.len();
        for (i, f) in app.changed_files.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == base_idx + i;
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
            "  [Enter/d] inspect diff",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    }

    frame.render_widget(Paragraph::new(lines).style(Style::default().bg(bg)), inner);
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

    let vel_line = Line::from(vec![
        Span::styled("VEL ", Style::default().fg(p.fg_dim).bg(bg)),
        Span::styled(
            format!("{:>5.1} t/s", app.visualizer.tok_per_sec),
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" · PEAK {:>4.1} · [v]", app.visualizer.peak_tok_per_sec),
            Style::default().fg(p.fg_dim).bg(bg),
        ),
    ]);

    const SPEC: [&str; 4] = ["THK", "COD", "TOL", "PRO"];
    const FRAC: [char; 8] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];
    let shares = app.visualizer.spectral_shares();
    let mut spec_spans = Vec::new();
    for (i, lbl) in SPEC.iter().enumerate() {
        let sub = ((shares[i] * 3.0).clamp(0.12, 1.0) * 8.0).round() as usize;
        let ch = FRAC[sub.clamp(1, 8) - 1];
        spec_spans.push(Span::styled(
            format!("{lbl} "),
            Style::default().fg(p.fg_dim).bg(bg),
        ));
        spec_spans.push(Span::styled(
            format!("{ch}  "),
            Style::default()
                .fg(if i == 2 {
                    p.accent_primary
                } else {
                    p.accent_secondary
                })
                .bg(bg),
        ));
    }

    frame.render_widget(
        Paragraph::new(vec![vel_line, Line::from(spec_spans)]).style(Style::default().bg(bg)),
        inner,
    );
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
