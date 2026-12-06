use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::state::fit;
use crate::app::{AppState, status};
use crate::ui::conversation::{pulse_level, pulse_style};

pub fn render_header(frame: &mut Frame, area: Rect, app: &AppState) {
    const SPIN: [char; 8] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧'];
    let p = &app.palette;
    let bg = p.bg_base;
    let dot = if app.connecting {
        SPIN[app.spinner_tick % SPIN.len()]
    } else if app.streaming {
        '◉'
    } else {
        '●'
    };
    let dot_style = if app.connecting {
        Style::default().fg(p.warning).bg(bg)
    } else if let Some(since) = app.working_since {
        pulse_style(p, pulse_level(since.elapsed().as_secs_f32()))
    } else if app.agent_lost.is_some() {
        Style::default().fg(p.error).bg(bg)
    } else if app.agent_name.contains("Demo") {
        Style::default().fg(p.accent_secondary).bg(bg)
    } else {
        Style::default().fg(p.success).bg(bg)
    };

    let mut spans = vec![
        Span::styled(format!("  {dot} "), dot_style),
        Span::styled(
            "x",
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "agy",
            Style::default()
                .fg(p.fg_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
    ];

    if let Some(toast) = &app.toast
        && toast.expires_at > std::time::Instant::now()
    {
        spans.push(Span::styled("  ·  ", Style::default().fg(p.fg_dim).bg(bg)));
        spans.push(Span::styled(
            fit(&toast.message, (area.width as usize).saturating_sub(15)),
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ));
    } else if app.connecting {
        spans.push(Span::styled(
            "  ·  Connecting…",
            Style::default().fg(p.fg_muted).bg(bg),
        ));
    }

    let right =
        status::parts(app, &app.config.ui.status_line, &app.status_script).join(" · ") + "  ";

    let left_len: usize = spans.iter().map(Span::width).sum();
    let right_len = right.width();
    let total_w = area.width as usize;
    if total_w > left_len + right_len + 2 {
        let pad = total_w - left_len - right_len;
        spans.push(Span::styled(" ".repeat(pad), Style::default().bg(bg)));
        spans.push(Span::styled(right, Style::default().fg(p.fg_muted).bg(bg)));
    } else if total_w > left_len + 10 {
        spans.push(Span::styled("  ", Style::default().bg(bg)));
        let avail = total_w - left_len - 2;
        let trimmed = fit(&right, avail);
        spans.push(Span::styled(
            trimmed,
            Style::default().fg(p.fg_muted).bg(bg),
        ));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(bg)),
        area,
    );
}
