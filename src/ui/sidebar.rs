use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use crate::app::{AppState, Focus, ToolStatus};
use crate::config::VisualizerMode;
use crate::visualizer::render_gargantua_mini;

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render_sidebar(frame: &mut Frame, area: Rect, app: &AppState) {
    let show_mini = app.visualizer_mode == VisualizerMode::Mini && area.height >= 16;

    let (tree_area, viz_area) = if show_mini {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(8)])
            .split(area);
        (chunks[0], Some(chunks[1]))
    } else {
        (area, None)
    };

    render_tree_panel(frame, tree_area, app);

    if let Some(va) = viz_area {
        let p = &app.palette;
        let viz_block = Block::default()
            .title(" Gargantua [v] ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(p.border))
            .style(Style::default().bg(p.bg_panel));
        let inner = viz_block.inner(va);
        frame.render_widget(viz_block, va);
        render_gargantua_mini(inner, frame.buffer_mut(), &app.visualizer, p);
    }
}

fn render_tree_panel(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let is_focused = app.focus == Focus::Sidebar;
    let border_col = if is_focused { p.border_focus } else { p.border };

    let block = Block::default()
        .title(" Tools & Files [Tab] ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(p.bg_panel));

    let inner_w = area.width.saturating_sub(3) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let spin = SPINNER[app.spinner_tick % SPINNER.len()];

    lines.push(Line::from(Span::styled(
        format!("▾ Tool Calls ({})", app.tool_calls.len()),
        Style::default()
            .fg(p.accent_primary)
            .add_modifier(Modifier::BOLD),
    )));

    if app.tool_calls.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (no tool calls yet)",
            Style::default().fg(p.fg_dim),
        )));
    } else {
        for (idx, tc) in app.tool_calls.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == idx;
            let (sym, col) = match tc.status {
                ToolStatus::Completed => ('✓', p.success),
                ToolStatus::Failed => ('✗', p.error),
                ToolStatus::InProgress | ToolStatus::Pending => (spin, p.warning),
            };
            let bg = if selected { p.bg_elevated } else { p.bg_panel };
            let label = short_label(
                &format!("{} {}", tc.name, tc.title),
                inner_w.saturating_sub(4),
            );
            lines.push(Line::from(vec![
                Span::styled(format!(" {sym} "), Style::default().fg(col).bg(bg)),
                Span::styled(label, Style::default().fg(p.fg_secondary).bg(bg)),
            ]));
        }
    }

    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        format!("▾ Changed Files ({})", app.changed_files.len()),
        Style::default()
            .fg(p.accent_secondary)
            .add_modifier(Modifier::BOLD),
    )));

    if app.changed_files.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (no diffs recorded)",
            Style::default().fg(p.fg_dim),
        )));
    } else {
        let base_idx = app.tool_calls.len();
        for (i, f) in app.changed_files.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == base_idx + i;
            let bg = if selected { p.bg_elevated } else { p.bg_panel };
            let name = short_label(&f.path, inner_w.saturating_sub(12));
            lines.push(Line::from(vec![
                Span::styled(" M ", Style::default().fg(p.accent_primary).bg(bg)),
                Span::styled(name, Style::default().fg(p.fg_primary).bg(bg)),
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
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "  [Enter/d] inspect diff",
            Style::default().fg(p.fg_dim),
        )));
    }

    frame.render_widget(Paragraph::new(lines).block(block), area);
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
