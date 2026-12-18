use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Clear;

use crate::app::AppState;
use crate::app::panel::letter;
use crate::app::requests::{choices, describe};
use crate::app::state::wrap_line;
use crate::ui::layout::render_sleek_scrollbar;
use crate::ui::modals::{dialog_rect, draw_cinema_modal_box, put_str};
use crate::ui::panel::color;

pub fn render_permission(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = app.palette.clone();
    let Some(request) = &app.pending_permission else {
        return;
    };
    let width = (area.width * 4 / 5).clamp(60, 100);
    let inner = width.min(area.width.saturating_sub(2)).saturating_sub(4) as usize;
    let base = Style::default().bg(p.bg_elevated);
    let (title, text) = describe(request);
    let mut lines = Vec::new();
    if app.session_id.as_ref() != Some(&request.session_id) {
        if app
            .btw
            .as_ref()
            .is_some_and(|b| b.session_id == request.session_id)
        {
            lines.push(("For your side question".to_string(), base.fg(p.warning)));
        } else if let Some(agent) = app
            .tracked_agents
            .iter()
            .find(|a| a.conversation_id.as_deref() == Some(request.session_id.as_str()))
        {
            lines.push((
                format!("For {} ({})", agent.name, agent.kind.tag()),
                base.fg(p.warning),
            ));
        }
    }
    for (line, tone) in text {
        let style = base.fg(color(tone, &p));
        lines.extend(wrap_line(&line, inner).into_iter().map(|l| (l, style)));
    }

    let rows = choices(request);
    let popup = dialog_rect(area, width, lines.len() + rows.len() + 1);
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, &format!(" {title} "), &p);
    let inner = popup.width.saturating_sub(4);

    // From the bottom: border, hint, choices, gap. The text gets the rest.
    let bottom = popup.bottom().saturating_sub(1);
    let hint_y = bottom.saturating_sub(1);
    let room = hint_y.saturating_sub(popup.y + 1);
    let shown = (rows.len() as u16).min(room);
    let first = hint_y - shown;
    let view = room.saturating_sub(shown + 1) as usize;
    let max_scroll = lines.len().saturating_sub(view);
    app.request_page = view;
    app.request_scroll = app.request_scroll.min(max_scroll);
    for (i, (line, style)) in lines.iter().skip(app.request_scroll).take(view).enumerate() {
        let y = popup.y + 1 + i as u16;
        put_str(buf, popup.x + 2, y, line, *style, inner);
    }
    let skip = (app.picker_selected + 1).saturating_sub(shown as usize);
    for (i, (label, _)) in rows.iter().enumerate().skip(skip).take(shown as usize) {
        let here = i == app.picker_selected;
        let style = if here {
            base.fg(p.accent_primary).add_modifier(Modifier::BOLD)
        } else {
            base.fg(p.fg_primary)
        };
        let text = format!("{} {}. {label}", if here { "▸" } else { " " }, i + 1);
        let y = first + (i - skip) as u16;
        put_str(buf, popup.x + 2, y, &text, style, inner);
        let row = Rect::new(popup.x + 1, y, popup.width.saturating_sub(2), 1);
        if let Some(digit) = char::from_digit(i as u32 + 1, 10) {
            app.key_buttons.push((row, letter(digit)));
        }
    }
    if shown > 0 {
        let hint = if max_scroll > 0 {
            "PgDn read more · Enter answer · y allow · n deny"
        } else {
            "↑↓ choose · Enter answer · y allow · n deny"
        };
        put_str(buf, popup.x + 2, hint_y, hint, base.fg(p.fg_muted), inner);
    }
    let bar = Rect {
        x: popup.right().saturating_sub(2),
        y: popup.y + 1,
        width: 1,
        height: view as u16,
    };
    if max_scroll > 0 {
        render_sleek_scrollbar(frame, bar, lines.len(), view, app.request_scroll, &p);
    }
}
