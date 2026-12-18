use std::hash::{DefaultHasher, Hash, Hasher};

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::keymap::with_current_keys;
use crate::app::state::{
    AgentStatus, OrchestratorPhase, ToolCallRecord, Turn, display_path, fit, wrap_line,
};
use crate::app::{ActivityTab, AppState, Focus, SidebarTab, ToolStatus};
use crate::ui::layout::{adjust_scroll, draw_hline, draw_lines, render_sleek_scrollbar};

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub fn render_sidebar(frame: &mut Frame, area: Rect, app: &mut AppState) {
    app.sidebar_tab_rects.clear();
    app.sidebar_file_rects.clear();
    app.sidebar_diff_hint_rect = None;
    app.sidebar_tool_rects.clear();
    app.activity_tab_rects.clear();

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
    let key = with_current_keys(&app.config.keys, key);
    let w = key.width() as u16;
    if area.height == 0 || (area.width as usize) < title_w + key.width() + 3 {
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
    frame.render_widget(Paragraph::new(Span::styled(key, style)), rect);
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
    struct ThinkingBlock {
        turn_idx: usize,
        prompt: usize,
        ms: u64,
        streaming: bool,
        has_spacer: bool,
        row_len: usize,
    }

    let inner = Rect {
        x: area.x.saturating_add(1),
        y: area.y,
        width: area.width.saturating_sub(2).max(10),
        height: area.height,
    };
    let width = (inner.width as usize).saturating_sub(2);
    let view_h = inner.height as usize;

    let mut blocks = Vec::new();
    let mut total = 0usize;
    let mut prompt = 0;
    for (i, turn) in app.turns.iter().enumerate() {
        let (thinking, ms, streaming) = match turn {
            Turn::User { prompt_index, .. } => {
                prompt = *prompt_index;
                continue;
            }
            Turn::Assistant {
                thinking,
                thinking_duration_ms,
                streaming,
                ..
            } if !thinking.trim().is_empty() => (thinking, *thinking_duration_ms, *streaming),
            _ => continue,
        };
        let has_spacer = !blocks.is_empty();
        // Wrap it again only when it changed
        let mut hasher = DefaultHasher::new();
        (thinking, width).hash(&mut hasher);
        let key = hasher.finish();
        let rows = app.thinking_rows.entry(i).or_default();
        if rows.0 != key {
            let wrapped = thinking.lines().flat_map(|l| wrap_line(l, width));
            *rows = (key, wrapped.collect());
        }
        let row_len = rows.1.len();
        total += usize::from(has_spacer) + 1 + row_len;
        blocks.push(ThinkingBlock {
            turn_idx: i,
            prompt,
            ms,
            streaming,
            has_spacer,
            row_len,
        });
    }

    let p = &app.palette;
    let bg = p.bg_base;
    if blocks.is_empty() {
        total = 2;
    }
    let max_scroll = total.saturating_sub(view_h);
    app.thinking_max_scroll = max_scroll;
    if app.thinking_follow_tail {
        app.thinking_scroll = max_scroll;
    } else {
        app.thinking_scroll = app.thinking_scroll.min(max_scroll);
    }

    let scroll = app.thinking_scroll;
    let end = scroll.saturating_add(view_h);
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(view_h.min(total));
    if blocks.is_empty() {
        for (idx, line) in [
            Line::default(),
            Line::from(Span::styled(
                "No thoughts yet",
                Style::default().fg(p.fg_muted).bg(bg),
            )),
        ]
        .into_iter()
        .enumerate()
        {
            if idx >= scroll && idx < end {
                lines.push(line);
            }
        }
    } else {
        let spin = SPINNER[app.spinner_tick % SPINNER.len()];
        let mut cursor = 0usize;
        for b in &blocks {
            let block_len = usize::from(b.has_spacer) + 1 + b.row_len;
            let block_end = cursor + block_len;
            if block_end <= scroll || cursor >= end {
                cursor = block_end;
                continue;
            }
            if b.has_spacer {
                if cursor >= scroll && cursor < end {
                    lines.push(Line::default());
                }
                cursor += 1;
            }
            if cursor >= scroll && cursor < end {
                let secs = b.ms as f32 / 1000.0;
                let (mark, word, color) = if b.streaming {
                    (spin, "Thinking", p.accent_primary)
                } else {
                    ('◈', "Thought", p.accent_secondary)
                };
                let title = format!("{mark} {word} · prompt #{} ({secs:.1}s)", b.prompt);
                let style = Style::default().fg(color).bg(bg);
                lines.push(Line::from(Span::styled(
                    title,
                    style.add_modifier(Modifier::BOLD),
                )));
            }
            cursor += 1;

            let row_start = scroll.saturating_sub(cursor).min(b.row_len);
            let row_end = end.saturating_sub(cursor).min(b.row_len);
            if row_start < row_end
                && let Some((_, rows)) = app.thinking_rows.get(&b.turn_idx)
            {
                let border_st = Style::default().fg(p.thinking_border).bg(bg);
                let fg_st = Style::default().fg(p.thinking_fg).bg(bg);
                for row in &rows[row_start..row_end] {
                    lines.push(Line::from(vec![
                        Span::styled("┊ ", border_st),
                        Span::styled(row.clone(), fg_st),
                    ]));
                }
            }
            cursor += b.row_len;
        }
    }

    draw_lines(frame, inner, lines, 0, bg);

    if total > view_h {
        let sb_area = Rect {
            x: area.x + area.width.saturating_sub(1),
            y: area.y,
            width: 1,
            height: area.height,
        };
        render_sleek_scrollbar(frame, sb_area, total, view_h, scroll, p);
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
    let mut tool_line_indices: Vec<(usize, usize)> = Vec::new();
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
            tool_line_indices.push((idx, lines.len()));
            let (sym, col) = match tc.status {
                ToolStatus::Completed => ('✓', p.success),
                ToolStatus::Failed => ('✗', p.error),
                ToolStatus::InProgress | ToolStatus::Pending => (spin, p.warning),
            };
            let cursor = if selected { "▸" } else { " " };
            let detail = tc.command_line.as_deref().unwrap_or(&tc.title);
            let ar_tag = match &tc.auto_review {
                Some(ar) if ar.escalated => " [escalated]",
                Some(_) => " [auto]",
                None => "",
            };
            let label = fit(
                &format!("{} {detail}{ar_tag}", tc.name),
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

    draw_lines(frame, inner, lines, app.sidebar_scroll, bg);

    for (idx, line_idx) in tool_line_indices {
        if line_idx >= app.sidebar_scroll && line_idx - app.sidebar_scroll < view_h {
            app.sidebar_tool_rects.push((
                idx,
                Rect {
                    x: inner.x,
                    y: inner.y + (line_idx - app.sidebar_scroll) as u16,
                    width: inner.width,
                    height: 1,
                },
            ));
        }
    }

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
    let mut file_line_indices: Vec<(usize, usize)> = Vec::new();
    let mut hint_line_idx: Option<usize> = None;

    if app.changed_files.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "No file diffs recorded yet.",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    } else {
        for (i, f) in app.changed_files.iter().enumerate() {
            let selected = is_focused && app.sidebar_selected == i;
            if selected {
                selected_line_idx = Some(lines.len());
            }
            file_line_indices.push((i, lines.len()));
            let cursor = if selected {
                "▸"
            } else if app.sidebar_selected == i {
                "›"
            } else {
                " "
            };
            let cursor_col = if selected {
                p.accent_primary
            } else {
                p.accent_secondary
            };
            let name = display_path(&f.path, inner_w.saturating_sub(13));
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{cursor}M "),
                    Style::default().fg(cursor_col).bg(bg),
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
        hint_line_idx = Some(lines.len());
        lines.push(Line::from(Span::styled(
            "  Enter / d  inspect diff · click file",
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

    draw_lines(frame, inner, lines, app.sidebar_scroll, bg);

    for (idx, line_idx) in file_line_indices {
        if line_idx >= app.sidebar_scroll && line_idx - app.sidebar_scroll < view_h {
            app.sidebar_file_rects.push((
                idx,
                Rect {
                    x: inner.x,
                    y: inner.y + (line_idx - app.sidebar_scroll) as u16,
                    width: inner.width,
                    height: 1,
                },
            ));
        }
    }
    if let Some(line_idx) = hint_line_idx
        && line_idx >= app.sidebar_scroll
        && line_idx - app.sidebar_scroll < view_h
    {
        app.sidebar_diff_hint_rect = Some(Rect {
            x: inner.x,
            y: inner.y + (line_idx - app.sidebar_scroll) as u16,
            width: inner.width,
            height: 1,
        });
    }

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

fn render_activity_panel(frame: &mut Frame, area: Rect, app: &mut AppState) {
    if area.height < 2 || area.width < 10 {
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);

    render_activity_tab_bar(frame, chunks[0], app);

    match app.activity_tab {
        ActivityTab::Activity => render_activity_feed(frame, chunks[1], app),
        ActivityTab::Agents => render_agents_tab(frame, chunks[1], app),
    }
}

fn render_activity_tab_bar(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let running_tools = app
        .tool_calls
        .iter()
        .filter(|t| matches!(t.status, ToolStatus::Pending | ToolStatus::InProgress))
        .count();
    let act_label = if running_tools > 0 {
        format!("Activity({running_tools})")
    } else {
        "Activity".to_string()
    };
    let agents_label = format!("Agents({})", app.active_agent_count());
    let tabs = [
        (ActivityTab::Activity, act_label),
        (ActivityTab::Agents, agents_label),
    ];

    let mut spans = vec![Span::styled(" ", Style::default().bg(bg))];
    let mut cur_x = area.x.saturating_add(1);
    for (i, (tab, label)) in tabs.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(p.fg_dim).bg(bg)));
            cur_x = cur_x.saturating_add(3);
        }
        let active = app.activity_tab == tab;
        let w = label.chars().count() as u16;
        if cur_x < area.x + area.width {
            app.activity_tab_rects.push((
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
    render_panel_key(frame, area, title_w, "Alt+2", app);
}

fn render_activity_feed(frame: &mut Frame, area: Rect, app: &AppState) {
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
        .filter(|_| app.focus == Focus::Sidebar && app.sidebar_tab == SidebarTab::Tools)
        .or_else(|| app.tool_calls.last())
    {
        let hdr_right = match app.speed.per_second() {
            Some(speed) if app.streaming => format!(" · ~{speed:.0} t/s"),
            _ => String::new(),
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
            "No commands or tools yet",
            Style::default().fg(p.fg_muted).bg(bg),
        )));
    }

    frame.render_widget(Paragraph::new(lines).style(Style::default().bg(bg)), inner);
}

fn render_agents_tab(frame: &mut Frame, area: Rect, app: &AppState) {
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

    let mut lines: Vec<Line<'static>> = Vec::new();
    let (main_sym, main_col, main_state) = if app.agent_lost.is_some() {
        ('✗', p.error, "disconnected".to_string())
    } else if app.connecting {
        (spin, p.warning, "connecting".to_string())
    } else if app.streaming {
        let speed = app
            .speed
            .per_second()
            .map(|s| format!(" · ~{s:.0} t/s"))
            .unwrap_or_default();
        (spin, p.warning, format!("{}{speed}", app.activity_label()))
    } else {
        ('●', p.success, "Idle".to_string())
    };
    let model_name = fit(&app.current_model_label(), inner_w.saturating_sub(11));
    lines.push(Line::from(vec![
        Span::styled(format!("{main_sym} "), Style::default().fg(main_col).bg(bg)),
        Span::styled(
            "Main",
            Style::default()
                .fg(p.fg_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" · ", Style::default().fg(p.fg_dim).bg(bg)),
        Span::styled(model_name, Style::default().fg(p.accent_primary).bg(bg)),
    ]));
    let sub = fit(
        &format!("{main_state} · {}", app.current_mode_label()),
        inner_w.saturating_sub(2),
    );
    lines.push(Line::from(Span::styled(
        format!("  {sub}"),
        Style::default().fg(p.fg_muted).bg(bg),
    )));

    let is_orch = app.is_orchestrator_active();
    if is_orch {
        let planner_lbl = app
            .orch_config
            .planner
            .display_label()
            .unwrap_or_else(|| "auto".to_string());
        let executor_lbl = app
            .orch_config
            .executor
            .display_label()
            .unwrap_or_else(|| "auto".to_string());
        for (role, label, active_phase) in [
            ("Planner", planner_lbl, OrchestratorPhase::Planning),
            ("Executor", executor_lbl, OrchestratorPhase::Executing),
        ] {
            let active = app.streaming && app.orchestrator_phase == active_phase;
            let (sym, col) = if active {
                (spin, p.accent_primary)
            } else {
                ('·', p.fg_muted)
            };
            let text = fit(&format!("{role}: {label}"), inner_w.saturating_sub(4));
            let st = if active {
                Style::default().fg(col).bg(bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(col).bg(bg)
            };
            lines.push(Line::from(Span::styled(format!("  {sym} {text}"), st)));
        }
    }

    if let Some(btw) = &app.btw {
        let (sym, col) = if btw.done {
            ('✓', p.success)
        } else {
            (spin, p.warning)
        };
        let btw_model = fit(&btw.model, inner_w.saturating_sub(11));
        lines.push(Line::from(vec![
            Span::styled(format!("{sym} "), Style::default().fg(col).bg(bg)),
            Span::styled(
                "/btw",
                Style::default()
                    .fg(p.fg_primary)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", Style::default().fg(p.fg_dim).bg(bg)),
            Span::styled(btw_model, Style::default().fg(p.accent_secondary).bg(bg)),
        ]));
        if !btw.question.is_empty() {
            lines.push(Line::from(Span::styled(
                format!("  {}", fit(&btw.question, inner_w.saturating_sub(2))),
                Style::default().fg(p.fg_muted).bg(bg),
            )));
        }
    }

    let mut ordered: Vec<&crate::app::state::TrackedAgent> = app
        .tracked_agents
        .iter()
        .filter(|a| matches!(a.status, AgentStatus::Running | AgentStatus::Waiting))
        .collect();
    ordered.extend(
        app.tracked_agents
            .iter()
            .rev()
            .filter(|a| !matches!(a.status, AgentStatus::Running | AgentStatus::Waiting)),
    );
    for agent in ordered {
        if lines.len() >= inner.height as usize {
            break;
        }
        let (sym, col) = match agent.status {
            AgentStatus::Running => (spin, p.warning),
            AgentStatus::Waiting => ('?', p.warning),
            AgentStatus::Done => ('✓', p.success),
            AgentStatus::Failed => ('✗', p.error),
        };
        let hdr = fit(
            &format!("{} · {} ({})", agent.name, agent.model, agent.kind.tag()),
            inner_w.saturating_sub(2),
        );
        lines.push(Line::from(vec![
            Span::styled(format!("{sym} "), Style::default().fg(col).bg(bg)),
            Span::styled(hdr, Style::default().fg(p.fg_primary).bg(bg)),
        ]));
        if agent.status == AgentStatus::Waiting && lines.len() < inner.height as usize {
            lines.push(Line::from(Span::styled(
                "  waiting for approval",
                Style::default().fg(p.warning).bg(bg),
            )));
        }
        if !agent.task.is_empty() && lines.len() < inner.height as usize {
            lines.push(Line::from(Span::styled(
                format!("  {}", fit(&agent.task, inner_w.saturating_sub(2))),
                Style::default().fg(p.fg_muted).bg(bg),
            )));
        }
    }

    if app.tracked_agents.is_empty() && app.btw.is_none() && !is_orch {
        lines.push(Line::from(Span::styled(
            "  No subagents running",
            Style::default().fg(p.fg_dim).bg(bg),
        )));
    }

    frame.render_widget(Paragraph::new(lines).style(Style::default().bg(bg)), inner);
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
    for (idx, chunk) in cmd_str
        .lines()
        .flat_map(|l| wrap_line(l, inner_w.saturating_sub(2)))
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

    if let Some(ar) = &tc.auto_review {
        let txt = match &ar.reason {
            Some(reason) => format!("  auto-review: {} — {reason}", ar.decision),
            None => format!("  auto-review: {}", ar.decision),
        };
        let col = if ar.escalated { p.warning } else { p.fg_dim };
        out.push(Line::from(Span::styled(
            fit(&txt, inner_w),
            Style::default().fg(col).bg(bg),
        )));
    }
    if !tc.output_preview.trim().is_empty() {
        let mut wrapped_out = Vec::new();
        for raw in tc.output_preview.lines() {
            for c in wrap_line(raw, inner_w.saturating_sub(2)) {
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
