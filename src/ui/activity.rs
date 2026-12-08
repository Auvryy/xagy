//! The graph on the start screen: a square for each day, a column for each week.

use chrono::{Datelike, Days as Plus, NaiveDate};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::app::activity::Days;
use crate::theme::ThemePalette;
use crate::theme::contrast::{lerp_rgb, relative_luminance};
use crate::ui::modals::{put_str, text_width};

/// Months, seven days and the line below.
pub const HEIGHT: u16 = 9;
const LABEL_W: u16 = 4;
const MAX_WEEKS: u16 = 53;
const MIN_WEEKS: u16 = 12;
const SQUARE: &str = "■";

fn color(level: usize, p: &ThemePalette) -> Color {
    if p.is_ansi {
        return [
            Color::DarkGray,
            Color::Blue,
            Color::Cyan,
            Color::LightCyan,
            Color::LightGreen,
        ][level];
    }
    let share = [0.0, 0.35, 0.55, 0.78, 1.0][level];
    let empty_target = if relative_luminance(p.bg_base_rgb) >= 0.179 {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    };
    let (r, g, b) = match level {
        0 => lerp_rgb(p.bg_base_rgb, empty_target, 0.13),
        _ => lerp_rgb(p.bg_base_rgb, p.accent_primary_rgb, share),
    };
    Color::Rgb(r, g, b)
}

/// The messages a day needs for the levels 2, 3 and 4: a quarter of the active days each.
fn steps(days: &Days) -> [u32; 3] {
    let mut counts: Vec<u32> = days.values().copied().filter(|n| *n > 0).collect();
    counts.sort_unstable();
    [1, 2, 3].map(|q| {
        counts
            .get(counts.len() * q / 4)
            .copied()
            .unwrap_or(1)
            .max(1)
    })
}

fn level(count: u32, steps: [u32; 3]) -> usize {
    match count {
        0 => 0,
        n => 1 + steps.iter().filter(|s| n > **s).count(),
    }
}

fn number(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// `58 active days · 2,684 messages in the last year`
pub fn summary(days: &Days, today: NaiveDate) -> String {
    let from = today - Plus::new(364);
    let counts: Vec<u32> = days.range(from..=today).map(|(_, n)| *n).collect();
    let messages: u32 = counts.iter().sum();
    let s = |n: usize| if n == 1 { "" } else { "s" };
    format!(
        "{} active day{} · {} message{} in the last year",
        counts.len(),
        s(counts.len()),
        number(messages),
        s(messages as usize)
    )
}

/// Draw it in the middle of the area. Needs `HEIGHT` rows; false if it is too narrow.
pub fn render(
    area: Rect,
    buf: &mut Buffer,
    days: &Days,
    today: NaiveDate,
    p: &ThemePalette,
) -> bool {
    let weeks = (area.width.saturating_sub(LABEL_W + 4) / 2).min(MAX_WEEKS);
    if weeks < MIN_WEEKS || area.height < HEIGHT {
        return false;
    }
    let width = LABEL_W + weeks * 2 - 1;
    let x = area.x + (area.width - width) / 2;
    let left = x + LABEL_W;
    let text = Style::default().fg(p.fg_muted).bg(p.bg_base);

    // Weeks start on Sunday, and the last column is this week
    let this_week = today - Plus::new(u64::from(today.weekday().num_days_from_sunday()));
    let first = this_week - Plus::new(u64::from(weeks - 1) * 7);
    let steps = steps(days);
    let mut free = left;
    for week in 0..weeks {
        let sunday = first + Plus::new(u64::from(week) * 7);
        let col = left + week * 2;
        // The name stands over the first week that starts in the month
        if sunday.day() <= 7 && col >= free && col + 3 <= left + weeks * 2 {
            put_str(buf, col, area.y, &sunday.format("%b").to_string(), text, 3);
            free = col + 4;
        }
        for row in 0..7u16 {
            let day = sunday + Plus::new(u64::from(row));
            if day > today {
                break;
            }
            let count = days.get(&day).copied().unwrap_or(0);
            let style = Style::default().bg(p.bg_base);
            let style = style.fg(color(level(count, steps), p));
            put_str(buf, col, area.y + 1 + row, SQUARE, style, 1);
        }
    }
    for (row, name) in [(1, "Mon"), (3, "Wed"), (5, "Fri")] {
        put_str(buf, x, area.y + 1 + row, name, text, 3);
    }

    let line = summary(days, today);
    let y = area.y + HEIGHT - 1;
    let legend_w = 5 + 5 * 2 + 4;
    let line_w = text_width(&line);
    if line_w + 3 + legend_w <= width {
        put_str(buf, left, y, &line, text, line_w);
        let mut at = x + width - legend_w;
        put_str(buf, at, y, "Less", text, 4);
        at += 5;
        for n in 0..5 {
            let style = Style::default().fg(color(n, p)).bg(p.bg_base);
            put_str(buf, at, y, SQUARE, style, 1);
            at += 2;
        }
        put_str(buf, at, y, "More", text, 4);
    } else {
        let w = line_w.min(area.width);
        put_str(buf, area.x + (area.width - w) / 2, y, &line, text, w);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn today_is_the_last_square() {
        let today = day("2026-12-04"); // a Friday
        let days = Days::from([(today, 9), (day("2026-12-01"), 1), (day("2024-01-01"), 50)]);
        assert_eq!(
            summary(&days, today),
            "2 active days · 10 messages in the last year"
        );
        let p = ThemePalette::ansi();
        let area = Rect::new(0, 0, 120, HEIGHT);
        let mut buf = Buffer::empty(area);
        assert!(render(area, &mut buf, &days, today, &p));
        let last = (0..120).rev().find(|x| buf[(*x, 1)].symbol() == SQUARE);
        let last = last.unwrap();
        assert_eq!(buf[(last, 6)].symbol(), SQUARE);
        assert_eq!(buf[(last, 7)].symbol(), " "); // Saturday is tomorrow
        assert_ne!(buf[(last, 6)].fg, Color::DarkGray);
        assert_ne!(buf[(last, 3)].fg, Color::DarkGray);
        assert_eq!(buf[(last, 2)].fg, Color::DarkGray);
        assert!(!render(
            Rect::new(0, 0, 20, HEIGHT),
            &mut buf,
            &days,
            today,
            &p
        ));
    }

    #[test]
    fn busier_days_are_brighter() {
        let days: Days = (1..=8)
            .map(|n| (day(&format!("2026-11-0{n}")), n * 10))
            .collect();
        let steps = steps(&days);
        let levels: Vec<usize> = days.values().map(|n| level(*n, steps)).collect();
        assert!(levels.is_sorted() && levels[0] == 1 && levels[7] == 4);
        assert_eq!(level(0, steps), 0);
        assert_eq!(number(1_234_567), "1,234,567");
    }
}
