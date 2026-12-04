use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::AppState;
use crate::ui::conversation::{pulse_level, pulse_style};

pub fn render_header(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let ctx_pct = if app.context_size > 0 {
        (app.context_used as f64 / app.context_size as f64 * 100.0).min(100.0)
    } else {
        0.0
    };

    let dot = if app.streaming { "◉" } else { "●" };
    let dot_style = if let Some(since) = app.working_since {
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
            toast.message.clone(),
            Style::default()
                .fg(p.accent_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let vel_part = if app.visualizer.tok_per_sec > 0.5 {
        format!(" · {:.1} t/s", app.visualizer.tok_per_sec)
    } else {
        String::new()
    };
    let right = format!(
        "{} · {} · {ctx_pct:.0}% ctx{vel_part}  ",
        app.current_model_label(),
        app.current_mode_label(),
    );

    let left_len: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let right_len = right.chars().count();
    let total_w = area.width as usize;
    if total_w > left_len + right_len + 2 {
        let pad = total_w - left_len - right_len;
        spans.push(Span::styled(" ".repeat(pad), Style::default().bg(bg)));
        spans.push(Span::styled(right, Style::default().fg(p.fg_muted).bg(bg)));
    } else if total_w > left_len + 10 {
        spans.push(Span::styled("  ", Style::default().bg(bg)));
        let avail = total_w - left_len - 2;
        let trimmed: String = right.chars().take(avail).collect();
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
