//! Text-editing keys people know from shells, editors and browsers.
//!
//! Shared by the normal prompt, vim INSERT mode, vim's `.` repeat and the filter boxes.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::state::ComposerState;
use crate::app::vim;

/// Apply a cursor or deletion key to the prompt. Returns false if the key is something else.
pub fn handle_key(c: &mut ComposerState, key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let word = ctrl || alt;
    let line_len = c.lines[c.row].chars().count();

    match key.code {
        // Delete
        KeyCode::Backspace if word => vim::delete_word_back(c),
        // Terminals without the Kitty protocol send Ctrl+Backspace as Ctrl+H
        KeyCode::Char('h') if ctrl => vim::delete_word_back(c),
        KeyCode::Char('w') if ctrl => c.delete_word_before_cursor(),
        KeyCode::Delete if word => vim::delete_word_forward(c),
        KeyCode::Char('d') if alt => vim::delete_word_forward(c),
        KeyCode::Char('u') if ctrl && c.col > 0 => {
            c.lines[c.row] = c.lines[c.row].chars().skip(c.col).collect();
            c.col = 0;
        }
        KeyCode::Char('k') if ctrl && c.col < line_len => {
            c.lines[c.row] = c.lines[c.row].chars().take(c.col).collect();
        }
        // At the edge of a line these join it with its neighbour
        KeyCode::Char('u') if ctrl => c.backspace(),
        KeyCode::Char('k' | 'd') if ctrl => c.delete(),
        KeyCode::Backspace => c.backspace(),
        KeyCode::Delete => c.delete(),

        // Move
        KeyCode::Left if word => vim::move_word(c, false),
        KeyCode::Right if word => vim::move_word(c, true),
        KeyCode::Char('b') if alt => vim::move_word(c, false),
        KeyCode::Char('f') if alt => vim::move_word(c, true),
        KeyCode::Home if ctrl => (c.row, c.col) = (0, 0),
        KeyCode::End if ctrl => move_to_end(c),
        KeyCode::Char('a') if ctrl => c.col = 0,
        KeyCode::Char('e') if ctrl => c.col = line_len,
        KeyCode::Char('b') if ctrl => c.move_left(),
        KeyCode::Char('f') if ctrl => c.move_right(),
        KeyCode::Left => c.move_left(),
        KeyCode::Right => c.move_right(),
        KeyCode::Home => c.col = 0,
        KeyCode::End => c.col = line_len,
        _ => return false,
    }
    true
}

pub fn move_to_end(c: &mut ComposerState) {
    c.row = c.lines.len() - 1;
    c.col = c.lines[c.row].chars().count();
}

/// Deletion keys for the one-line filter boxes in the pickers.
pub fn handle_filter_key(query: &mut String, key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let word = ctrl || key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('u') if ctrl => query.clear(),
        KeyCode::Backspace if !word => {
            query.pop();
        }
        KeyCode::Backspace => delete_last_word(query),
        KeyCode::Char('w' | 'h') if ctrl => delete_last_word(query),
        _ => return false,
    }
    true
}

fn delete_last_word(query: &mut String) {
    let trimmed = query.trim_end();
    let keep = trimmed
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(i, ch)| i + ch.len_utf8());
    query.truncate(keep);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;
    const CTRL: KeyModifiers = KeyModifiers::CONTROL;
    const ALT: KeyModifiers = KeyModifiers::ALT;

    /// `|` marks the cursor.
    fn run(text: &str, code: KeyCode, mods: KeyModifiers) -> String {
        let before = &text[..text.find('|').unwrap()];
        let mut c = ComposerState {
            lines: text
                .replace('|', "")
                .split('\n')
                .map(str::to_string)
                .collect(),
            row: before.matches('\n').count(),
            col: before.rsplit('\n').next().unwrap().chars().count(),
            ..Default::default()
        };
        assert!(handle_key(&mut c, KeyEvent::new(code, mods)));
        let (row, col) = (c.row, c.col);
        let at = c.lines[row]
            .char_indices()
            .nth(col)
            .map_or(c.lines[row].len(), |(i, _)| i);
        c.lines[row].insert(at, '|');
        c.text()
    }

    #[test]
    fn deletes_words_and_lines() {
        use KeyCode::{Backspace, Char, Delete};
        for mods in [CTRL, ALT] {
            assert_eq!(run("fix the bug|", Backspace, mods), "fix the |");
            assert_eq!(run("fix the  |", Backspace, mods), "fix |");
            assert_eq!(run("src/app.rs|", Backspace, mods), "src/app.|");
            assert_eq!(run("a ñandú| b", Backspace, mods), "a | b");
            assert_eq!(run("a\n|b", Backspace, mods), "a|b");
            assert_eq!(run("a\n  |b", Backspace, mods), "a\n|b");
            assert_eq!(run("|", Backspace, mods), "|");
            assert_eq!(run("fix| the bug", Delete, mods), "fix| bug");
            assert_eq!(run("a|\nb", Delete, mods), "a|b");
            assert_eq!(run("a|", Delete, mods), "a|");
        }
        assert_eq!(run("one two|", Char('h'), CTRL), "one |");
        assert_eq!(run("see src/app.rs|", Char('w'), CTRL), "see |");
        assert_eq!(run("|one two", Char('d'), ALT), "| two");
        assert_eq!(run("|one", Char('d'), CTRL), "|ne");
        assert_eq!(run("x\none |two", Char('u'), CTRL), "x\n|two");
        assert_eq!(run("x\n|two", Char('u'), CTRL), "x|two");
        assert_eq!(run("one |two\nx", Char('k'), CTRL), "one |\nx");
        assert_eq!(run("one|\nx", Char('k'), CTRL), "one|x");
    }

    #[test]
    fn moves_by_word_line_and_prompt() {
        use KeyCode::{Char, End, Home, Left, Right};
        assert_eq!(run("one two|", Left, CTRL), "one |two");
        assert_eq!(run("one |two", Char('b'), ALT), "|one two");
        assert_eq!(run("|one two", Right, CTRL), "one |two");
        assert_eq!(run("one |two", Char('f'), ALT), "one two|");
        assert_eq!(run("a\nb c|", Char('a'), CTRL), "a\n|b c");
        assert_eq!(run("a\n|b c", Char('e'), CTRL), "a\nb c|");
        assert_eq!(run("a\nb|", Home, CTRL), "|a\nb");
        assert_eq!(run("|a\nb", End, CTRL), "a\nb|");
        assert_eq!(run("ab|", Left, NONE), "a|b");
    }

    #[test]
    fn edits_filters() {
        let mut q = "fix the bug".to_string();
        assert!(handle_filter_key(
            &mut q,
            KeyEvent::new(KeyCode::Backspace, CTRL)
        ));
        assert_eq!(q, "fix the ");
        assert!(handle_filter_key(
            &mut q,
            KeyEvent::new(KeyCode::Char('w'), CTRL)
        ));
        assert_eq!(q, "fix ");
        assert!(handle_filter_key(
            &mut q,
            KeyEvent::new(KeyCode::Backspace, NONE)
        ));
        assert_eq!(q, "fix");
        assert!(handle_filter_key(
            &mut q,
            KeyEvent::new(KeyCode::Char('u'), CTRL)
        ));
        assert_eq!(q, "");
    }
}
