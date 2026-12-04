use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::state::{ToolCallRecord, Turn};
use crate::app::{AppState, Focus, SidebarTab, ToolStatus};
use crate::ui::layout::{adjust_scroll, draw_hline, render_sleek_scrollbar};

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render_sidebar(frame: &mut Frame, area: Rect, app: &mut AppState) {
    app.sidebar_tab_rects.clear();

    if !app.show_inspector {
        render_activity_panel(frame, area, app);
    } else if app.show_activity && area.height >= 14 {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage(56), // Tabbed Inspector: Thinking | Tools | Files
                Constraint::Length(1),      // Hairline divider
                Constraint::Percentage(44), // Running Shell Commands & Live Activity
            ])
            .split(area);

        render_inspector_panel(frame, chunks[0], app);
        draw_hline(
            chunks[1],
            frame.buffer_mut(),
            app.palette.divider,
            app.palette.bg_base,
            None,
        );
        render_activity_panel(frame, chunks[2], app);
    } else {
        render_inspector_panel(frame, area, app);
    }
}

fn render_inspector_panel(frame: &mut Frame, area: Rect, app: &mut AppState) {
    if area.height < 2 || area.width < 10 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);

    render_tab_bar(frame, chunks[0], app);

    match app.sidebar_tab {
        SidebarTab::Thinking => render_thinking_tab(frame, chunks[1], app),
        SidebarTab::Tools => render_tools_tab(frame, chunks[1], app),
        SidebarTab::Files => render_files_tab(frame, chunks[1], app),
    }
}

/// Right-aligned shortcut on a panel's title row, if the title leaves room for it.
fn render_panel_key(frame: &mut Frame, area: Rect, title_w: usize, key: &str, app: &AppState) {
    let w = key.len() as u16;
    if area.height == 0 || (area.width as usize) < title_w + key.len() + 3 {
        return;
    }
    let rect = Rect {
        x: area.x + area.width - w - 1,
        y: area.y,
        width: w,
        height: 1,
    };
    let style = Style::default()
        .fg(app.palette.fg_dim)
        .bg(app.palette.bg_base);
    frame.render_widget(Paragraph::new(Span::styled(key.to_string(), style)), rect);
}

fn render_tab_bar(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let tabs = [
        (SidebarTab::Thinking, "Thinking".to_string()),
        (
            SidebarTab::Tools,
            format!("Tools({})", app.tool_calls.len()),
        ),
        (
            SidebarTab::Files,
            format!("Files({})", app.changed_files.len()),
        ),
    ];

    let mut spans = vec![Span::styled(" ", Style::default().bg(bg))];
    let mut cur_x = area.x.saturating_add(1);
    for (i, (tab, label)) in tabs.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(p.fg_dim).bg(bg)));
            cur_x = cur_x.saturating_add(3);
        }
        let active = app.sidebar_tab == tab;
        let w = label.chars().count() as u16;
        if cur_x < area.x + area.width {
            app.sidebar_tab_rects.push((
                tab,
                Rect {
                    x: cur_x,
                    y: area.y,
                    width: w.min((area.x + area.width).saturating_sub(cur_x)),
                    height: 1,
                },
            ));
        }
        cur_x = cur_x.saturating_add(w);
        let st = if active {
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(p.fg_muted).bg(bg)
        };
        spans.push(Span::styled(label, st));
    }

    let line = Line::from(spans);
    let title_w = line.width();
    frame.render_widget(Paragraph::new(line).style(Style::default().bg(bg)), area);
    render_panel_key(frame, area, title_w, "Alt+1", app);
}

fn render_thinking_tab(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let inner = Rect {
        x: area.x.saturating_add(1),
        y: area.y,
        width: area.width.saturating_sub(2).max(10),
        height: area.height,
    };
    let inner_w = inner.width as usize;

    let mut lines: Vec<Line<'static>> = Vec::new();
    let spin = SPINNER[app.spinner_tick % SPINNER.len()];

    let thought_turns: Vec<(usize, &str, u64, bool)> = app
        .turns
        .iter()
        .enumerate()
        .filter_map(|(idx, t)| match t {
            Turn::Assistant {
                thinking,
                thinking_duration_ms,
                streaming,
                ..
            } if !thinking.trim().is_empty() => Some((
                idx + 1,
                thinking.as_str(),
                *thinking_duration_ms,
                *streaming,
            )),
            _ => None,
        })
        .collect();

    if thought_turns.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "No reasoning stream yet.",
            Style::default().fg(p.fg_muted).bg(bg),
        )));
        lines.push(Line::from(Span::styled(
            "Model thoughts appear live here (0 extra tokens).",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        for (i, (turn_no, thinking, dur_ms, streaming)) in thought_turns.iter().enumerate() {
            let secs = *dur_ms as f32 / 1000.0;
            let hdr = if *streaming {
                format!("{spin} Thinking · turn #{turn_no} ({secs:.1}s)")
            } else {
                format!("◈ Thought · turn #{turn_no} ({secs:.1}s)")
            };
            lines.push(Line::from(Span::styled(
                hdr,
                Style::default()
                    .fg(if *streaming {
                        p.accent_primary
                    } else {
                        p.accent_secondary
                    })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )));
            for raw in thinking.lines() {
                for chunk in wrap_sidebar_text(raw, inner_w.saturating_sub(2)) {
                    lines.push(Line::from(vec![
                        Span::styled(
                            "┊ ".to_string(),
                            Style::default().fg(p.thinking_border).bg(bg),
                        ),
                        Span::styled(chunk, Style::default().fg(p.thinking_fg).bg(bg)),
                    ]));
                }
            }
            if i + 1 < thought_turns.len() {
                lines.push(Line::default());
            }
        }
    }

    let total = lines.len();
    let view_h = inner.height as usize;
    let max_scroll = total.saturating_sub(view_h);
    if app.thinking_follow_tail {
        app.thinking_scroll = max_scroll;
    } else {
        app.thinking_scroll = app.thinking_scroll.min(max_scroll);
    }

    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::default().bg(bg))
            .scroll((app.thinking_scroll as u16, 0)),
        inner,
    );

    if total > view_h {
        let sb_area = Rect {
            x: area.x + area.width.saturating_sub(1),
            y: area.y,
            width: 1,
            height: area.height,
        };
        render_sleek_scrollbar(frame, sb_area, total, view_h, app.thinking_scroll, p);
    }
}

fn render_tools_tab(frame: &mut Frame, area: Rect, app: &mut AppState) {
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

    if app.tool_calls.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "No tool calls recorded yet.",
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
            let detail = tc.command_line.as_deref().unwrap_or(&tc.title);
            let label = short_label(
                &format!("{} {}", tc.name, detail),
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

fn render_files_tab(frame: &mut Frame, area: Rect, app: &mut AppState) {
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

    if app.changed_files.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "No file diffs recorded yet.",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        let base_idx = app.tool_calls.len();
        for (i, f) in app.changed_files.iter().enumerate() {
            let selected =
                is_focused && (app.sidebar_selected == i || app.sidebar_selected == base_idx + i);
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
        lines.push(Line::default());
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

fn render_activity_panel(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let inner = Rect {
        x: area.x.saturating_add(1),
        y: area.y,
        width: area.width.saturating_sub(2).max(10),
        height: area.height,
    };
    let inner_w = inner.width as usize;
    let spin = SPINNER[app.spinner_tick % SPINNER.len()];

    let active: Vec<&ToolCallRecord> = app
        .tool_calls
        .iter()
        .filter(|t| matches!(t.status, ToolStatus::Pending | ToolStatus::InProgress))
        .collect();

    let mut lines: Vec<Line<'static>> = Vec::new();
    if !active.is_empty() {
        lines.push(Line::from(Span::styled(
            format!("{spin} Running ({})", active.len()),
            Style::default()
                .fg(p.warning)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        )));
        for tc in active.iter().rev().take(3) {
            push_tool_activity_lines(&mut lines, tc, inner_w, spin, p, bg);
        }
    } else if let Some(tc) = app
        .tool_calls
        .get(app.sidebar_selected)
        .filter(|_| app.sidebar_tab == SidebarTab::Tools)
        .or_else(|| app.tool_calls.last())
    {
        let hdr_right = if app.streaming && app.visualizer.tok_per_sec > 0.5 {
            format!(" · {:.1} t/s", app.visualizer.tok_per_sec)
        } else {
            String::new()
        };
        lines.push(Line::from(Span::styled(
            format!("▸ Live Activity{hdr_right}"),
            Style::default()
                .fg(p.accent_secondary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        )));
        push_tool_activity_lines(&mut lines, tc, inner_w, spin, p, bg);
    } else {
        lines.push(Line::from(Span::styled(
            "▸ Live Activity",
            Style::default()
                .fg(p.accent_secondary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            "Idle — running shell commands & tools appear here",
            Style::default().fg(p.fg_muted).bg(bg),
        )));
    }

    let title_w = lines.first().map_or(0, Line::width) + 1;
    frame.render_widget(Paragraph::new(lines).style(Style::default().bg(bg)), inner);
    render_panel_key(frame, area, title_w, "Alt+2", app);
}

fn push_tool_activity_lines(
    out: &mut Vec<Line<'static>>,
    tc: &ToolCallRecord,
    inner_w: usize,
    spin: char,
    p: &crate::theme::ThemePalette,
    bg: ratatui::style::Color,
) {
    let (sym, col) = match tc.status {
        ToolStatus::Completed => ('✓', p.success),
        ToolStatus::Failed => ('✗', p.error),
        ToolStatus::InProgress | ToolStatus::Pending => (spin, p.warning),
    };
    let elapsed_ms = tc
        .duration_ms
        .unwrap_or_else(|| tc.started_at.elapsed().as_millis() as u64);
    let secs = elapsed_ms as f32 / 1000.0;

    out.push(Line::from(vec![
        Span::styled(format!("{sym} "), Style::default().fg(col).bg(bg)),
        Span::styled(
            tc.name.clone(),
            Style::default()
                .fg(p.fg_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  ({secs:.1}s)"),
            Style::default().fg(p.fg_dim).bg(bg),
        ),
    ]));

    let cmd_str = tc.command_line.as_deref().unwrap_or(&tc.title);
    for (idx, chunk) in wrap_sidebar_text(cmd_str, inner_w.saturating_sub(2))
        .into_iter()
        .take(3)
        .enumerate()
    {
        let pfx = if idx == 0 { "$ " } else { "  " };
        out.push(Line::from(vec![
            Span::styled(
                pfx.to_string(),
                Style::default().fg(p.accent_primary).bg(bg),
            ),
            Span::styled(chunk, Style::default().fg(p.fg_secondary).bg(bg)),
        ]));
    }

    if !tc.output_preview.trim().is_empty() {
        let mut wrapped_out = Vec::new();
        for raw in tc.output_preview.lines() {
            for c in wrap_sidebar_text(raw, inner_w.saturating_sub(2)) {
                wrapped_out.push(c);
            }
        }
        let skip = wrapped_out.len().saturating_sub(4);
        for line in wrapped_out.into_iter().skip(skip) {
            out.push(Line::from(Span::styled(
                format!("  {line}"),
                Style::default().fg(p.fg_muted).bg(bg),
            )));
        }
    }
}

fn wrap_sidebar_text(s: &str, max_w: usize) -> Vec<String> {
    let w = max_w.max(10);
    if s.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0usize;

    for token in s.split_inclusive(char::is_whitespace) {
        let trimmed_tok = token.trim_end_matches('\n');
        let tw = trimmed_tok.width();
        if cur_w > 0 && cur_w + tw > w {
            out.push(cur.trim_end().to_string());
            cur.clear();
            cur_w = 0;
        }
        if tw > w {
            for ch in trimmed_tok.chars() {
                let cw = ch.to_string().width();
                if cur_w + cw > w && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    cur_w = 0;
                }
                cur.push(ch);
                cur_w += cw;
            }
        } else {
            let add = if cur.is_empty() {
                trimmed_tok.trim_start()
            } else {
                trimmed_tok
            };
            cur.push_str(add);
            cur_w += add.width();
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim_end().to_string());
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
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
