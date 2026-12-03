use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::AppState;

pub fn render_header(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let bg = p.bg_base;
    let ctx_pct = if app.context_size > 0 {
        (app.context_used as f64 / app.context_size as f64 * 100.0).min(100.0)
    } else {
        0.0
    };

    let dot = if app.streaming { "◉" } else { "●" };
    let dot_col = if app.streaming {
        p.accent_primary
    } else if app.agent_name.contains("Demo") {
        p.accent_secondary
    } else {
        p.success
    };

    let mut spans = vec![
        Span::styled(format!("  {dot} "), Style::default().fg(dot_col).bg(bg)),
        Span::styled(
            "xagy",
            Style::default()
                .fg(p.fg_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::default().fg(p.fg_dim).bg(bg)),
        Span::styled(
            truncate_str(&app.session_title, 30),
            Style::default().fg(p.fg_secondary).bg(bg),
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

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}
