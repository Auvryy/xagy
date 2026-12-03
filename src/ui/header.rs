use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::AppState;

pub fn render_header(frame: &mut Frame, area: Rect, app: &AppState) {
    let p = &app.palette;
    let ctx_pct = if app.context_size > 0 {
        (app.context_used as f64 / app.context_size as f64 * 100.0).min(100.0)
    } else {
        0.0
    };

    let mut spans = vec![
        Span::styled(
            " xagy ",
            Style::default()
                .fg(p.bg_base)
                .bg(p.accent_primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ", Style::default().bg(p.bg_panel)),
        Span::styled(
            truncate_str(&app.session_title, 32),
            Style::default()
                .fg(p.fg_primary)
                .bg(p.bg_panel)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ", Style::default().bg(p.bg_panel)),
        Span::styled(
            format!("[{}]", app.current_model_label()),
            Style::default().fg(p.accent_secondary).bg(p.bg_panel),
        ),
        Span::styled(" ", Style::default().bg(p.bg_panel)),
        Span::styled(
            format!("[{}]", app.current_mode_label()),
            Style::default().fg(p.fg_muted).bg(p.bg_panel),
        ),
    ];

    if let Some(toast) = &app.toast
        && toast.expires_at > std::time::Instant::now()
    {
        spans.push(Span::styled(
            "  · ",
            Style::default().fg(p.fg_dim).bg(p.bg_panel),
        ));
        spans.push(Span::styled(
            toast.message.clone(),
            Style::default()
                .fg(p.success)
                .bg(p.bg_panel)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let right = format!(
        "ctx {}/{} ({ctx_pct:.0}%) · {:.1} t/s · {} ",
        compact_num(app.context_used),
        compact_num(app.context_size),
        app.visualizer.tok_per_sec,
        app.config.theme.mode.label()
    );

    let left_len: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let pad = (area.width as usize).saturating_sub(left_len + right.chars().count());
    if pad > 0 {
        spans.push(Span::styled(
            " ".repeat(pad),
            Style::default().bg(p.bg_panel),
        ));
    }
    if area.width as usize > left_len + 4 {
        spans.push(Span::styled(
            right,
            Style::default().fg(p.fg_muted).bg(p.bg_panel),
        ));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(p.bg_panel)),
        area,
    );
}

fn compact_num(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}
