//! Questions and forms from agy, answered one field at a time.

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

    /// Store the answer to this field. Returns the full answer after the last one.
    fn confirm(&mut self) -> Option<QuestionAnswer> {
        let Some(field) = self.field().cloned() else {
            return Some(QuestionAnswer::Accept(self.answers.clone()));
        };
        let typed = self.text.trim().to_string();
        let mut answered = true;
        if field.choices.is_empty() {
            if typed.is_empty() {
                answered = false;
            } else if field.number {
                let number = typed
                    .parse::<i64>()
                    .map(Value::from)
                    .or_else(|_| typed.parse::<f64>().map(Value::from));
                let Ok(number) = number else {
                    self.problem = Some("Type a number".to_string());
                    return None;
                };
                self.answers.insert(field.key.clone(), number);
            } else {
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
            answered = !picked.is_empty() || !typed.is_empty();
            if !picked.is_empty() {
                self.answers.insert(field.key.clone(), Value::Array(picked));
            }
        } else if !self.on_other() {
            let (value, _) = &field.choices[self.selected.min(field.choices.len() - 1)];
            self.answers.insert(field.key.clone(), value.clone());
        } else if typed.is_empty() {
            self.problem = Some("Type your answer, or pick one above".to_string());
            return None;
        }
        if let Some(other) = &field.other_key
            && !typed.is_empty()
            && (field.multiple || self.on_other())
        {
            self.answers.insert(other.clone(), json!(typed));
        }
        if field.required && !answered {
            self.problem = Some("This one needs an answer".to_string());
            return None;
        }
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
}
