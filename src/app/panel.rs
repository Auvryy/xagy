//! A list with a few actions. Every tool in `tools/` is shown in it, so they all have the same
//! keys, work with the mouse and look alike.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;

use crate::acp::AcpBackend;
use crate::app::editing;
use crate::app::state::{ActiveModal, AppState};
use crate::app::tools::{self, Tool};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Normal,
    Dim,
    Accent,
    Good,
    Warning,
    Bad,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    /// What an action on this row works with.
    pub id: String,
    /// One character in front, such as `✓`.
    pub mark: String,
    pub text: String,
    /// Shown on the right.
    pub detail: String,
    pub tone: Tone,
    /// Shown below the list while the row is selected.
    pub help: String,
    /// Headings and notes cannot be selected.
    pub fixed: bool,
}

impl Row {
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            ..Self::default()
        }
    }

    pub fn heading(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone: Tone::Accent,
            fixed: true,
            ..Self::default()
        }
    }

    pub fn note(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone: Tone::Dim,
            fixed: true,
            ..Self::default()
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = help.into();
        self
    }

    pub fn mark(mut self, mark: &str) -> Self {
        self.mark = mark.to_string();
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

/// A line of text the user types. `purpose` tells the tool what it is for.
#[derive(Debug, Clone)]
pub struct Input {
    pub purpose: String,
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Panel {
    pub tool: Tool,
    pub title: String,
    /// Shown above the list.
    pub notes: Vec<String>,
    pub rows: Vec<Row>,
    /// Shown if there are no rows.
    pub empty: String,
    /// Index in `rows`.
    pub selected: usize,
    /// First line on screen. Long rows use several lines.
    pub scroll: usize,
    /// Letters go here and narrow the list. None: letters are keys of the tool.
    pub filter: Option<String>,
    /// The tool searches by itself when the filter changes.
    pub live_filter: bool,
    pub input: Option<Input>,
    /// Hint at the bottom and the key it stands for. They can be clicked.
    pub buttons: Vec<(String, KeyEvent)>,
    /// Filled while drawing: the row of each line on screen, and where it is.
    pub line_rows: Vec<Option<usize>>,
    pub list_rect: Rect,
    pub rect: Rect,
}

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

pub fn letter(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

pub fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

impl Panel {
    pub fn new(tool: Tool, title: impl Into<String>) -> Self {
        Self {
            tool,
            title: title.into(),
            notes: Vec::new(),
            rows: Vec::new(),
            empty: String::new(),
            selected: 0,
            scroll: 0,
            filter: None,
            live_filter: false,
            input: None,
            buttons: Vec::new(),
            line_rows: Vec::new(),
            list_rect: Rect::default(),
            rect: Rect::default(),
        }
    }

    pub fn button(mut self, label: &str, key: KeyEvent) -> Self {
        self.buttons.push((label.to_string(), key));
        self
    }

    /// Indexes of the rows that match the filter.
    pub fn visible(&self) -> Vec<usize> {
        let query = match &self.filter {
            Some(q) if !self.live_filter && !q.trim().is_empty() => q.to_lowercase(),
            _ => return (0..self.rows.len()).collect(),
        };
        let words: Vec<&str> = query.split_whitespace().collect();
        let matches = |row: &Row| {
            let text = format!("{} {}", row.text, row.detail).to_lowercase();
            words.iter().all(|w| text.contains(w))
        };
        (0..self.rows.len())
            .filter(|&i| !self.rows[i].fixed && matches(&self.rows[i]))
            .collect()
    }

    fn selectable(&self) -> Vec<usize> {
        let mut rows = self.visible();
        rows.retain(|&i| !self.rows[i].fixed);
        rows
    }

    /// Keep the selection on a row that can be selected.
    pub fn settle(&mut self) {
        let rows = self.selectable();
        if !rows.contains(&self.selected) {
            self.selected = rows
                .iter()
                .copied()
                .find(|&i| i >= self.selected)
                .or(rows.last().copied())
                .unwrap_or(0);
        }
    }

    pub fn step(&mut self, by: isize) {
        self.settle();
        let rows = self.selectable();
        if let Some(at) = rows.iter().position(|&i| i == self.selected) {
            let to = at.saturating_add_signed(by).min(rows.len() - 1);
            self.selected = rows[to];
            if to == 0 {
                self.scroll = 0; // also show the heading above
            }
        }
    }

    pub fn current(&self) -> Option<&Row> {
        self.rows
            .get(self.selected)
            .filter(|r| !r.fixed && self.visible().contains(&self.selected))
    }

    /// Select the row with this ID, if it is there.
    pub fn select_id(&mut self, id: &str) {
        if let Some(i) = self.rows.iter().position(|r| !r.fixed && r.id == id) {
            self.selected = i;
        }
        self.settle();
    }

    pub fn ask(&mut self, purpose: &str, label: &str, text: &str) {
        self.input = Some(Input {
            purpose: purpose.to_string(),
            label: label.to_string(),
            text: text.to_string(),
        });
    }
}

impl AppState {
    /// Show a tool. Opening the same one again, such as after a change, keeps the position.
    pub fn show_panel(&mut self, mut panel: Panel) {
        if let Some(old) = self.panel.as_ref().filter(|old| old.tool == panel.tool) {
            let id = old.current().map(|r| r.id.clone());
            panel.selected = old.selected.min(panel.rows.len().saturating_sub(1));
            panel.scroll = old.scroll;
            if panel.filter.is_none() {
                panel.filter.clone_from(&old.filter);
            }
            if let Some(id) = id.filter(|id| panel.rows.iter().any(|r| r.id == *id)) {
                panel.select_id(&id);
            }
        }
        panel.settle();
        self.panel = Some(panel);
        self.show_modal(ActiveModal::Panel);
    }

    /// Replace the open tool's content, but only if it is still open.
    pub fn refresh_panel(&mut self, panel: Panel) {
        let open = self.panel.as_ref().filter(|p| p.tool == panel.tool);
        if [self.modal, self.modal_behind].contains(&ActiveModal::Panel)
            && let Some(old) = open
        {
            let input = old.input.clone();
            self.show_panel(panel);
            if let Some(p) = self.panel.as_mut() {
                p.input = input;
            }
        }
    }

    /// Close this tool if it is open, also behind a request.
    pub fn close_tool(&mut self, tool: Tool) {
        if self.panel.as_ref().is_some_and(|p| p.tool == tool) {
            self.close_panel();
        }
    }

    pub fn close_panel(&mut self) {
        self.panel = None;
        self.show_modal(ActiveModal::None);
    }
}

pub async fn handle_key(app: &mut AppState, backend: &Arc<dyn AcpBackend>, key: KeyEvent) {
    let Some(panel) = app.panel.as_mut() else {
        app.modal = ActiveModal::None;
        return;
    };
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);

    if let Some(input) = panel.input.as_mut() {
        match key.code {
            KeyCode::Esc => {
                panel.input = None;
                tools::input_cancelled(app);
            }
            KeyCode::Enter => {
                if let Some(input) = panel.input.take() {
                    tools::submitted(app, backend, input).await;
                }
            }
            KeyCode::Char(c) if plain => input.text.push(c),
            _ => {
                editing::handle_filter_key(&mut input.text, key);
            }
        }
        return;
    }

    let page = panel.list_rect.height.max(2) as isize - 1;
    let typing = panel.filter.is_some();
    let step = match key.code {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        KeyCode::PageUp => Some(-page),
        KeyCode::PageDown => Some(page),
        KeyCode::Home => Some(isize::MIN),
        KeyCode::End => Some(isize::MAX),
        KeyCode::Char('k') if !typing && plain => Some(-1),
        KeyCode::Char('j') if !typing && plain => Some(1),
        KeyCode::Char('g') if !typing && plain => Some(isize::MIN),
        KeyCode::Char('G') if !typing && plain => Some(isize::MAX),
        KeyCode::Char('u') if !typing && !plain => Some(-page / 2),
        KeyCode::Char('d') if !typing && !plain => Some(page / 2),
        _ => None,
    };
    if let Some(by) = step {
        panel.step(by);
        return;
    }
    if let Some(filter) = panel.filter.as_mut() {
        let changed = match key.code {
            KeyCode::Char(c) if plain => {
                filter.push(c);
                true
            }
            _ => editing::handle_filter_key(filter, key),
        };
        if changed {
            panel.selected = 0;
            panel.scroll = 0;
            panel.settle();
            if panel.live_filter {
                tools::filter_changed(app);
            }
            return;
        }
        if key.code == KeyCode::Esc && !panel.live_filter {
            panel.filter = None;
            panel.settle();
            return;
        }
    } else if key.code == KeyCode::Char('/') && plain {
        panel.filter = Some(String::new());
        return;
    }
    if tools::handle_key(app, backend, key).await {
        return;
    }
    if key.code == KeyCode::Esc || (!typing && key.code == KeyCode::Char('q')) {
        app.close_panel();
    }
}

/// Pasted text goes where the user types.
pub fn paste(app: &mut AppState, text: &str) {
    let Some(panel) = app.panel.as_mut() else {
        return;
    };
    let text = text.trim().replace(['\r', '\n'], "");
    if let Some(input) = panel.input.as_mut() {
        input.text.push_str(&text);
    } else if let Some(filter) = panel.filter.as_mut() {
        filter.push_str(&text);
        panel.selected = 0;
        panel.scroll = 0;
        panel.settle();
        if panel.live_filter {
            tools::filter_changed(app);
        }
    }
}

/// A click at this position. Returns the key it stands for.
pub fn click(app: &mut AppState, x: u16, y: u16) -> Option<KeyEvent> {
    let panel = app.panel.as_mut()?;
    let hit = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
    if hit(panel.list_rect) {
        let line = (y - panel.list_rect.y) as usize;
        let row = panel.line_rows.get(line).copied().flatten()?;
        if panel.rows[row].fixed || panel.input.is_some() {
            return None;
        }
        // The first click selects, the second one opens
        let again = panel.selected == row;
        panel.selected = row;
        return again.then(|| key(KeyCode::Enter));
    }
    if !hit(panel.rect) {
        return Some(key(KeyCode::Esc));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_strips_line_breaks_without_inserting_spaces() {
        let mut app = AppState::new(crate::config::Config::default(), "/tmp".to_string());
        let mut p = Panel::new(Tool::Remote, "Remote");
        p.ask("remote:name", "Name", "");
        app.panel = Some(p);
        paste(&mut app, "ABCD-\r\n1234\n56");
        assert_eq!(
            app.panel
                .as_ref()
                .and_then(|p| p.input.as_ref())
                .map(|i| i.text.as_str()),
            Some("ABCD-123456")
        );
    }
}
