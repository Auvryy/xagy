use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Clear;

use crate::app::AppState;
use crate::app::keymap::with_current_keys;
use crate::app::panel::Tone;
use crate::app::state::{fit, wrap_line};
use crate::theme::ThemePalette;
use crate::ui::layout::render_sleek_scrollbar;
use crate::ui::modals::{draw_cinema_modal_box, draw_key_buttons, put_str, text_width};

pub fn color(tone: Tone, p: &ThemePalette) -> Color {
    match tone {
        Tone::Normal => p.fg_primary,
        Tone::Dim => p.fg_muted,
        Tone::Accent => p.accent_primary,
        Tone::Good => p.success,
        Tone::Warning => p.warning,
        Tone::Bad => p.error,
    }
}

pub fn render_panel(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let p = app.palette.clone();
    let Some(panel) = app.panel.as_mut() else {
        return;
    };
    let w = (area.width * 4 / 5).clamp(60, 110).min(area.width);
    let h = (area.height * 4 / 5).clamp(14, 40).min(area.height);
    let popup = Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    };
    panel.rect = popup;
    panel.list_rect = Rect::default();
    panel.line_rows.clear();
    frame.render_widget(Clear, popup);
    let buf = frame.buffer_mut();
    draw_cinema_modal_box(popup, buf, &format!(" {} ", panel.title), &p);
    let base = Style::default().bg(p.bg_elevated);
    let x = popup.x + 2;
    let inner = popup.width.saturating_sub(4);
    let bottom = popup.bottom().saturating_sub(2); // row of the buttons
    let mut y = popup.y + 1;

    for note in panel
        .notes
        .iter()
        .flat_map(|n| wrap_line(n, inner as usize))
    {
        if y + 3 >= bottom {
            break; // the list matters more
        }
        put_str(buf, x, y, &note, base.fg(p.fg_muted), inner);
        y += 1;
    }
    let field = match (&panel.input, &panel.filter) {
        (Some(input), _) => Some((format!("{}: ", input.label), input.text.clone())),
        (None, Some(filter)) => Some(("Search: ".to_string(), filter.clone())),
        _ => None,
    };
    if let Some((label, text)) = field {
        let label_w = text_width(&label).min(inner);
        put_str(buf, x, y, &label, base.fg(p.fg_muted), inner);
        // Keep the end in view, where the cursor is
        let room = inner.saturating_sub(label_w + 1) as usize;
        let mut shown = text.as_str();
        while text_width(shown) as usize > room {
            let mut chars = shown.chars();
            chars.next();
            shown = chars.as_str();
        }
        let shown = format!("{shown}▏");
        let style = base.fg(p.accent_primary);
        put_str(buf, x + label_w, y, &shown, style, inner - label_w);
        y += 1;
    }
    if y > popup.y + 1 && y < bottom {
        put_str(
            buf,
            x,
            y,
            &"─".repeat(inner as usize),
            base.fg(p.divider),
            inner,
        );
        y += 1;
    }

    let buttons = if panel.input.is_some() {
        vec![
            (
                "Enter save".to_string(),
                crate::app::panel::key(crossterm::event::KeyCode::Enter),
            ),
            (
                "Esc cancel".to_string(),
                crate::app::panel::key(crossterm::event::KeyCode::Esc),
            ),
        ]
    } else if panel.filter.is_some() {
        // Letters are typed into the filter
        let is_letter = |key: &KeyEvent| {
            matches!(key.code, KeyCode::Char(_))
                && !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        };
        let buttons = panel.buttons.iter();
        buttons.filter(|(_, k)| !is_letter(k)).cloned().collect()
    } else {
        panel.buttons.clone()
    };
    let row = Rect {
        x,
        y: bottom,
        width: inner,
        height: 1,
    };
    draw_key_buttons(buf, row, buttons, &p, &mut app.key_buttons);

    panel.settle();
    let mut list = Rect {
        x: popup.x + 1,
        y,
        width: popup.width.saturating_sub(3),
        height: bottom.saturating_sub(y),
    };
    if panel.rows.iter().any(|r| !r.help.is_empty()) && list.height > 4 {
        list.height -= 2;
        if let Some(row) = panel.current() {
            let help = with_current_keys(&app.config.keys, &row.help);
            let help = fit(&help, inner as usize);
            put_str(buf, x, bottom - 1, &help, base.fg(p.fg_muted), inner);
        }
    }
    let view = list.height as usize;
    if view == 0 {
        return;
    }
    let visible = panel.visible();
    if visible.is_empty() {
        let text = if panel.rows.is_empty() || panel.live_filter {
            panel.empty.as_str()
        } else {
            "Nothing matches"
        };
        for (i, line) in wrap_line(text, inner as usize)
            .iter()
            .take(view)
            .enumerate()
        {
            put_str(buf, x, y + i as u16, line, base.fg(p.fg_muted), inner);
        }
        return;
    }

    // Lay out: long texts use several lines
    let mark_w = if panel.rows.iter().any(|r| !r.mark.is_empty()) {
        2
    } else {
        0
    };
    let text_w = list.width.saturating_sub(2 + mark_w);
    let mut lines: Vec<(usize, String, bool)> = Vec::new();
    for &i in &visible {
        let row = &panel.rows[i];
        let detail_w = match text_width(&row.detail) {
            0 => 0,
            w => w + 2,
        };
        // A long detail must not squeeze the text
        let room = text_w.saturating_sub(detail_w.min(text_w / 2)).max(8);
        for (n, part) in wrap_line(&row.text, room as usize).into_iter().enumerate() {
            lines.push((i, part, n == 0));
        }
    }
    let first = lines.iter().position(|l| l.0 == panel.selected);
    let last = lines.iter().rposition(|l| l.0 == panel.selected);
    if let (Some(first), Some(last)) = (first, last) {
        if last >= panel.scroll + view {
            panel.scroll = last + 1 - view;
        }
        if first < panel.scroll {
            panel.scroll = first;
        }
    }
    panel.scroll = panel.scroll.min(lines.len().saturating_sub(view));
    panel.list_rect = list;
    let inv_fg = if p.is_ansi {
        Color::Black
    } else {
        Color::Rgb(p.bg_base_rgb.0, p.bg_base_rgb.1, p.bg_base_rgb.2)
    };
    for (n, (i, text, starts)) in lines.iter().skip(panel.scroll).take(view).enumerate() {
        let y = list.y + n as u16;
        let row = &panel.rows[*i];
        panel.line_rows.push(Some(*i));
        let selected = !row.fixed && *i == panel.selected;
        let style = |fg: Color| {
            if selected {
                let style = Style::default().fg(inv_fg).bg(p.accent_primary);
                style.add_modifier(Modifier::BOLD)
            } else {
                base.fg(fg)
            }
        };
        let fg = color(row.tone, &p);
        if selected {
            let blank = " ".repeat(list.width as usize);
            put_str(buf, list.x, y, &blank, style(fg), list.width);
        }
        let mut text_style = style(fg);
        if row.fixed && row.tone == Tone::Accent {
            text_style = text_style.add_modifier(Modifier::BOLD);
        }
        if *starts {
            put_str(buf, list.x + 1, y, &row.mark, style(fg), mark_w);
            let w = text_width(&row.detail).min(text_w / 2);
            let at = list.x + 1 + mark_w + text_w.saturating_sub(w);
            put_str(buf, at, y, &row.detail, style(p.fg_dim), w);
        }
        put_str(buf, list.x + 1 + mark_w, y, text, text_style, text_w);
    }
    if lines.len() > view {
        let bar = Rect {
            x: popup.right().saturating_sub(2),
            width: 1,
            ..list
        };
        render_sleek_scrollbar(frame, bar, lines.len(), view, panel.scroll, &p);
    }
}
