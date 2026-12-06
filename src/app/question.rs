//! Questions and forms from agy, answered one field at a time.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Map, Value, json};

use crate::acp::protocol::{QuestionAnswer, QuestionField, QuestionRequest, plain};
use crate::app::editing::handle_filter_key;

#[derive(Debug, Clone)]
pub struct QuestionState {
    pub request: QuestionRequest,
    /// Field being answered.
    pub step: usize,
    /// Row under the cursor. The last one is "Other" if the field allows it.
    pub selected: usize,
    pub checked: Vec<bool>,
    pub text: String,
    pub problem: Option<String>,
    /// Lines above the usual view, to read a long question.
    pub scroll_up: usize,
    answers: Map<String, Value>,
    drafts: HashMap<usize, (usize, Vec<bool>, String)>,
}

impl QuestionState {
    pub fn new(request: QuestionRequest) -> Self {
        let mut s = Self {
            request,
            step: 0,
            selected: 0,
            checked: Vec::new(),
            text: String::new(),
            problem: None,
            scroll_up: 0,
            answers: Map::new(),
            drafts: HashMap::new(),
        };
        s.enter_field();
        s
    }

    pub fn field(&self) -> Option<&QuestionField> {
        self.request.fields.get(self.step)
    }

    pub fn rows(&self) -> usize {
        self.field()
            .map_or(0, |f| f.choices.len() + usize::from(f.other_key.is_some()))
    }

    pub fn on_other(&self) -> bool {
        self.field()
            .is_some_and(|f| f.other_key.is_some() && self.selected == f.choices.len())
    }

    /// The user is typing an answer instead of picking one.
    pub fn typing(&self) -> bool {
        self.on_other() || self.field().is_some_and(|f| f.choices.is_empty())
    }

    fn enter_field(&mut self) {
        self.selected = 0;
        self.text.clear();
        self.problem = None;
        self.checked.clear();
        let Some(field) = self.request.fields.get(self.step) else {
            return;
        };
        self.checked = vec![false; field.choices.len()];
        if let Some((selected, checked, text)) = self.drafts.remove(&self.step) {
            self.selected = selected.min(self.rows().saturating_sub(1));
            if checked.len() == field.choices.len() {
                self.checked = checked;
            }
            self.text = text;
            return;
        }
        let saved_val = self.answers.get(&field.key);
        let saved_other = field.other_key.as_ref().and_then(|k| self.answers.get(k));
        if saved_val.is_some() || saved_other.is_some() {
            if let Some(other) = saved_other {
                self.text = plain(other);
            }
            if field.choices.is_empty() {
                if let Some(v) = saved_val {
                    self.text = plain(v);
                }
            } else if field.multiple {
                if let Some(Value::Array(list)) = saved_val {
                    for (i, (value, _)) in field.choices.iter().enumerate() {
                        self.checked[i] = list.contains(value);
                    }
                }
                if saved_val.is_none() && saved_other.is_some() {
                    self.selected = field.choices.len();
                }
            } else if let Some(v) = saved_val {
                self.selected = field.choices.iter().position(|(c, _)| c == v).unwrap_or(0);
            } else if saved_other.is_some() {
                self.selected = field.choices.len();
            }
            return;
        }
        match &field.default {
            Some(Value::Array(list)) => {
                for (i, (value, _)) in field.choices.iter().enumerate() {
                    self.checked[i] = list.contains(value);
                }
            }
            Some(v) if field.choices.is_empty() => self.text = plain(v),
            Some(v) => {
                self.selected = field.choices.iter().position(|(c, _)| c == v).unwrap_or(0);
            }
            None => {}
        }
    }

    pub fn back(&mut self) {
        if self.step > 0 {
            self.drafts.insert(
                self.step,
                (self.selected, self.checked.clone(), self.text.clone()),
            );
            self.step -= 1;
            self.scroll_up = 0;
            self.enter_field();
        }
    }

    /// Store the answer to this field. Returns the full answer after the last one.
    fn confirm(&mut self) -> Option<QuestionAnswer> {
        let Some(field) = self.field().cloned() else {
            return Some(QuestionAnswer::Accept(self.answers.clone()));
        };
        let typed = self.text.trim().to_string();
        let clear_saved = |answers: &mut Map<String, Value>| {
            answers.remove(&field.key);
            if let Some(other) = &field.other_key {
                answers.remove(other);
            }
        };
        if field.choices.is_empty() {
            if typed.is_empty() {
                if field.required {
                    self.problem = Some("This one needs an answer".to_string());
                    return None;
                }
                clear_saved(&mut self.answers);
            } else if field.number {
                let number = typed
                    .parse::<i64>()
                    .map(Value::from)
                    .or_else(|_| typed.parse::<f64>().map(Value::from));
                let Ok(number) = number else {
                    self.problem = Some("Type a number".to_string());
                    return None;
                };
                clear_saved(&mut self.answers);
                self.answers.insert(field.key.clone(), number);
            } else {
                clear_saved(&mut self.answers);
                self.answers.insert(field.key.clone(), json!(typed));
            }
        } else if field.multiple {
            let picked: Vec<Value> = field
                .choices
                .iter()
                .zip(&self.checked)
                .filter(|(_, on)| **on)
                .map(|((value, _), _)| value.clone())
                .collect();
            let answered = !picked.is_empty() || !typed.is_empty();
            if !answered && (field.required || field.other_key.is_some()) {
                self.problem = Some("Select with Space or type in Other".to_string());
                return None;
            }
            clear_saved(&mut self.answers);
            if !picked.is_empty() {
                self.answers.insert(field.key.clone(), Value::Array(picked));
            }
            if let Some(other) = &field.other_key
                && !typed.is_empty()
            {
                self.answers.insert(other.clone(), json!(typed));
            }
        } else if !self.on_other() {
            let (value, _) = &field.choices[self.selected.min(field.choices.len() - 1)];
            clear_saved(&mut self.answers);
            self.answers.insert(field.key.clone(), value.clone());
        } else if typed.is_empty() {
            self.problem = Some("Type your answer, or pick one above".to_string());
            return None;
        } else {
            clear_saved(&mut self.answers);
            if let Some(other) = &field.other_key {
                self.answers.insert(other.clone(), json!(typed));
            }
        }
        self.drafts.remove(&self.step);
        self.step += 1;
        if self.step >= self.request.fields.len() {
            return Some(QuestionAnswer::Accept(std::mem::take(&mut self.answers)));
        }
        self.enter_field();
        None
    }

    pub fn paste(&mut self, text: &str) {
        if self.typing() {
            self.text
                .extend(text.chars().filter(|c| !c.is_control() || *c == '\n'));
        }
    }

    /// Returns the answer once there is one.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<QuestionAnswer> {
        self.problem = None;
        if !matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            self.scroll_up = 0;
        }
        let rows = self.rows();
        let multiple = self.field().is_some_and(|f| f.multiple);
        match key.code {
            KeyCode::Esc => return Some(QuestionAnswer::Cancel),
            KeyCode::Enter => return self.confirm(),
            KeyCode::BackTab => {
                self.back();
                return None;
            }
            KeyCode::PageUp => self.scroll_up += 5,
            KeyCode::PageDown => self.scroll_up = self.scroll_up.saturating_sub(5),
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(rows.saturating_sub(1)),
            _ if self.typing() => {
                if !handle_filter_key(&mut self.text, key)
                    && let KeyCode::Char(c) = key.code
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                {
                    self.text.push(c);
                }
            }
            KeyCode::Left => {
                self.back();
                return None;
            }
            KeyCode::Tab => self.selected = (self.selected + 1).min(rows.saturating_sub(1)),
            KeyCode::Char('o') if self.field().is_some_and(|f| f.other_key.is_some()) => {
                self.selected = self.field().unwrap().choices.len();
            }
            KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Char('j') => self.selected = (self.selected + 1).min(rows.saturating_sub(1)),
            KeyCode::Char(' ') if multiple => {
                if let Some(on) = self.checked.get_mut(self.selected) {
                    *on = !*on;
                }
            }
            KeyCode::Char(d @ '1'..='9') => {
                let row = d as usize - '1' as usize;
                if row < rows {
                    self.selected = row;
                    if multiple {
                        if let Some(on) = self.checked.get_mut(row) {
                            *on = !*on;
                        }
                    } else if !self.on_other() {
                        return self.confirm();
                    }
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(schema: Value) -> QuestionState {
        let params = json!({ "sessionId": "s", "message": "m", "requestedSchema": schema });
        QuestionState::new(QuestionRequest::parse(json!(1), &params).unwrap())
    }

    fn keys(s: &mut QuestionState, codes: &[KeyCode]) -> Option<QuestionAnswer> {
        let mut last = None;
        for c in codes {
            last = s.handle_key(KeyEvent::new(*c, KeyModifiers::NONE));
        }
        last
    }

    fn accept(v: Value) -> Option<QuestionAnswer> {
        Some(QuestionAnswer::Accept(v.as_object().unwrap().clone()))
    }

    #[test]
    fn answers_choices_other_text_and_numbers() {
        use KeyCode::{Char, Down, Enter, Esc};
        let tea = json!({ "properties": {
            "q1": { "type": "string", "oneOf": [
                { "const": "1", "title": "Tea" }, { "const": "2", "title": "Coffee" }] },
            "q1_other": { "type": "string" } } });
        assert_eq!(
            keys(&mut state(tea.clone()), &[Down, Enter]),
            accept(json!({ "q1": "2" }))
        );
        assert_eq!(
            keys(&mut state(tea.clone()), &[Char('2')]),
            accept(json!({ "q1": "2" }))
        );
        assert_eq!(
            keys(
                &mut state(tea.clone()),
                &[Down, Down, Char('j'), Char('1'), Enter]
            ),
            accept(json!({ "q1_other": "j1" }))
        );
        assert_eq!(keys(&mut state(tea), &[Esc]), Some(QuestionAnswer::Cancel));

        let mut s = state(json!({ "required": ["n"], "properties": {
            "many": { "type": "array", "items": { "enum": ["a", "b", "c"] } },
            "n": { "type": "integer" }, "sure": { "type": "boolean" } } }));
        assert_eq!(keys(&mut s, &[Char(' '), Char('3'), Enter]), None);
        assert_eq!(keys(&mut s, &[Enter]), None);
        assert!(s.problem.is_some());
        assert_eq!(keys(&mut s, &[Char('x'), Enter]), None);
        assert!(s.problem.is_some());
        assert_eq!(keys(&mut s, &[KeyCode::Backspace, Char('7'), Enter]), None);
        assert_eq!(
            keys(&mut s, &[Char('2')]),
            accept(json!({ "many": ["a", "c"], "n": 7, "sure": false }))
        );
    }

    #[test]
    fn step_back_restores_answers_and_multiselect_requires_pick_or_other() {
        use KeyCode::{BackTab, Char, Down, Enter, Left};
        let multi = json!({
            "properties": {
                "q1": { "type": "string", "title": "Style?", "oneOf": [
                    { "const": "a", "title": "Fast" },
                    { "const": "b", "title": "Safe" }
                ] },
                "q1_other": { "type": "string", "title": "Other" },
                "q2": { "type": "array", "title": "Checks?", "items": { "oneOf": [
                    { "const": "lint", "title": "Lint" },
                    { "const": "test", "title": "Test" }
                ] } },
                "q2_other": { "type": "string", "title": "Other" },
                "q3": { "type": "string", "title": "Notes?" }
            }
        });
        let mut s = state(multi);

        // Jump directly to Other with 'o', type text, move to step 2
        assert_eq!(
            keys(&mut s, &[Char('o'), Char('h'), Char('i'), Enter]),
            None
        );
        assert_eq!(s.step, 1);

        // Empty multi-select with Other option refuses empty submit
        assert_eq!(keys(&mut s, &[Enter]), None);
        assert!(s.problem.is_some());

        // Step back with BackTab, verify previous typed Other text was restored, then pick choice 1
        assert_eq!(keys(&mut s, &[BackTab]), None);
        assert_eq!(s.step, 0);
        assert!(s.on_other());
        assert_eq!(s.text, "hi");
        assert_eq!(keys(&mut s, &[KeyCode::Up, KeyCode::Up, Enter]), None);
        assert_eq!(s.step, 1);

        // Toggle option 2, also enter text in Other, move to step 3, step back with BackTab & Left, then finish
        assert_eq!(
            keys(
                &mut s,
                &[
                    Char('2'),
                    Down,
                    Down,
                    Char('e'),
                    Char('2'),
                    Char('e'),
                    Enter
                ]
            ),
            None
        );
        assert_eq!(s.step, 2);
        assert_eq!(keys(&mut s, &[BackTab]), None);
        assert_eq!(s.step, 1);
        assert_eq!(s.checked, vec![false, true]);
        assert_eq!(s.text, "e2e");
        assert_eq!(keys(&mut s, &[KeyCode::Up, Left]), None);
        assert_eq!(s.step, 0);
        assert_eq!(keys(&mut s, &[Enter, Enter]), None);
        assert_eq!(s.step, 2);
        assert_eq!(
            keys(&mut s, &[Char('o'), Char('k'), Enter]),
            accept(json!({ "q1": "a", "q2": ["test"], "q2_other": "e2e", "q3": "ok" }))
        );
    }
}
