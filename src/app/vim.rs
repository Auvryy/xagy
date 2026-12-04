//! Optional vim editing for the composer (`ui.vim_mode`, off by default).
//!
//! Commands run on a flat `Vec<char>` copy of the prompt, then the result is written back.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::editing;
use crate::app::state::ComposerState;

const MAX_COUNT: usize = 999;
const MAX_UNDO: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VimMode {
    #[default]
    Insert,
    Normal,
    Visual,
    VisualLine,
}

impl VimMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Insert => "INSERT",
            Self::Normal => "NORMAL",
            Self::Visual => "VISUAL",
            Self::VisualLine => "V-LINE",
        }
    }

    pub fn is_visual(self) -> bool {
        matches!(self, Self::Visual | Self::VisualLine)
    }
}

/// What the app should do after a key the composer itself cannot finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VimAction {
    None,
    Submit,
    LeaveComposer,
    HistoryPrev,
    HistoryNext,
    ScrollHalfPage {
        down: bool,
    },
    OpenCommandMenu,
    Help,
    /// Not a vim key: use the regular composer binding.
    Unhandled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    lines: Vec<String>,
    row: usize,
    col: usize,
}

impl Snapshot {
    pub fn of(c: &ComposerState) -> Self {
        Self {
            lines: c.lines.clone(),
            row: c.row,
            col: c.col,
        }
    }

    fn restore(self, c: &mut ComposerState) {
        c.lines = self.lines;
        c.row = self.row;
        c.col = self.col;
    }
}

#[derive(Debug, Clone, Default)]
pub struct VimState {
    pub mode: VimMode,
    /// First `g` of `gg` while the conversation, sidebar or diff has focus.
    pub view_g: bool,
    count: Option<usize>,
    op: Option<char>,
    op_count: Option<usize>,
    /// Prefix waiting for one more key: `g f F t T r i a`.
    prefix: Option<char>,
    anchor: (usize, usize),
    register: String,
    register_linewise: bool,
    last_find: Option<(char, char)>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    insert_start: Option<Snapshot>,
    /// `3i`: type the text this many times more on Esc, and the keys of that text.
    insert_again: usize,
    inserted: Vec<KeyEvent>,
    /// Where the cursor stood after the last typed letter (groups typing into one undo step).
    typed_at: Option<(usize, usize)>,
    recording: Vec<KeyEvent>,
    recording_ok: bool,
    last_change: Vec<KeyEvent>,
    replaying: bool,
}

impl VimState {
    fn reset_pending(&mut self) {
        self.count = None;
        self.op = None;
        self.op_count = None;
        self.prefix = None;
    }

    /// The prompt was sent or wiped, so a half-finished command no longer applies.
    pub fn on_clear(&mut self) {
        self.reset_pending();
        self.insert_start = None;
        self.insert_again = 0;
        self.inserted.clear();
        self.undo.clear();
        self.redo.clear();
        self.typed_at = None;
        self.drop_recording();
        if self.mode.is_visual() {
            self.mode = VimMode::Normal;
        }
    }

    /// Forget the keys being recorded for `.` (they can no longer be replayed faithfully).
    pub fn drop_recording(&mut self) {
        self.recording.clear();
        self.recording_ok = false;
    }

    /// Pending keys such as `2d`, shown next to the mode label.
    pub fn pending_label(&self) -> String {
        let mut s = String::new();
        if let Some(n) = self.op_count {
            s.push_str(&n.to_string());
        }
        s.extend(self.op);
        if let Some(n) = self.count {
            s.push_str(&n.to_string());
        }
        s.extend(self.prefix);
        s
    }

    fn push_undo(&mut self, snap: Snapshot) {
        self.undo.push(snap);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

/// Remember the prompt before an edit made outside vim mode. Letters typed in a row count as
/// one step, so undo removes a word at a time.
pub fn checkpoint(c: &mut ComposerState, typed: Option<char>) {
    let in_word = typed.is_some_and(|ch| !ch.is_whitespace());
    if !(in_word && c.vim.typed_at == Some((c.row, c.col))) {
        let snap = Snapshot::of(c);
        if c.vim
            .undo
            .last()
            .is_none_or(|last| last.lines != snap.lines)
        {
            c.vim.push_undo(snap);
        }
    }
    c.vim.redo.clear();
    c.vim.typed_at = typed.map(|_| (c.row, c.col + 1));
}

/// The same after an edit, with the prompt as it was before. Nothing if the text is the same.
pub fn checkpoint_before(c: &mut ComposerState, before: Snapshot) {
    if before.lines == c.lines {
        return;
    }
    let now = Snapshot {
        lines: std::mem::take(&mut c.lines),
        row: c.row,
        col: c.col,
    };
    before.restore(c);
    checkpoint(c, None);
    now.restore(c);
}

pub fn undo(c: &mut ComposerState) -> bool {
    c.vim.typed_at = None;
    while let Some(snap) = c.vim.undo.pop() {
        if snap.lines != c.lines {
            let now = Snapshot::of(c);
            c.vim.redo.push(now);
            snap.restore(c);
            return true;
        }
    }
    false
}

pub fn redo(c: &mut ComposerState) -> bool {
    c.vim.typed_at = None;
    let Some(snap) = c.vim.redo.pop() else {
        return false;
    };
    let now = Snapshot::of(c);
    c.vim.undo.push(now);
    snap.restore(c);
    true
}

pub fn move_word(c: &mut ComposerState, forward: bool) {
    let mut buf = Buf::load(c);
    buf.cur = if forward {
        buf.next_word(buf.cur, false)
    } else {
        buf.prev_word(buf.cur, false)
    };
    buf.store(c);
}

/// Ctrl+Backspace: the word before the cursor, or the line break at the start of a line.
pub fn delete_word_back(c: &mut ComposerState) {
    if c.col == 0 {
        c.backspace();
        return;
    }
    let mut buf = Buf::load(c);
    let start = buf.prev_word(buf.cur, false).max(buf.ls(buf.cur));
    buf.t.drain(start..buf.cur);
    buf.cur = start;
    buf.store(c);
}

/// Ctrl+Delete: up to the end of the next word, or the line break at the end of a line.
pub fn delete_word_forward(c: &mut ComposerState) {
    let mut buf = Buf::load(c);
    let le = buf.le(buf.cur);
    if buf.cur == le {
        c.delete();
        return;
    }
    let word = (buf.cur..le)
        .find(|&i| !buf.t[i].is_whitespace())
        .unwrap_or(le);
    let end = buf.run_end(word, false);
    buf.t.drain(buf.cur..end);
    buf.store(c);
}

/// Call before an insert-mode key edits the prompt, so `u` and `.` know about it.
pub fn before_insert_key(c: &mut ComposerState, key: KeyEvent) {
    if c.vim.insert_start.is_none() {
        c.vim.insert_start = Some(Snapshot::of(c));
    }
    if c.vim.recording_ok {
        c.vim.recording.push(key);
    }
    if c.vim.insert_again > 0 {
        c.vim.inserted.push(key);
    }
}

/// Esc in insert mode.
pub fn leave_insert(c: &mut ComposerState) {
    let again = std::mem::take(&mut c.vim.insert_again);
    let keys = std::mem::take(&mut c.vim.inserted);
    for _ in 0..again {
        for &key in &keys {
            replay_insert_key(c, key);
        }
    }
    if let Some(start) = c.vim.insert_start.take()
        && start.lines != c.lines
    {
        c.vim.push_undo(start);
    }
    if c.vim.recording_ok && !c.vim.replaying {
        let mut keys = std::mem::take(&mut c.vim.recording);
        keys.push(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        c.vim.last_change = keys;
    }
    c.vim.drop_recording();
    c.vim.reset_pending();
    c.vim.mode = VimMode::Normal;
    c.col = c.col.saturating_sub(1);
}

/// Switch to insert mode with the cursor where pasted text belongs.
pub fn prepare_paste(c: &mut ComposerState) {
    if c.vim.mode != VimMode::Insert {
        c.vim.insert_start = Some(Snapshot::of(c));
        if !c.lines[c.row].is_empty() {
            c.col += 1;
        }
        c.vim.mode = VimMode::Insert;
        c.vim.reset_pending();
    } else if c.vim.insert_start.is_none() {
        c.vim.insert_start = Some(Snapshot::of(c));
    }
    c.vim.drop_recording();
    c.vim.insert_again = 0;
    c.vim.inserted.clear();
}

/// Replace the whole prompt (history recall) as one undoable step.
pub fn replace_all(c: &mut ComposerState, text: &str) {
    let snap = Snapshot::of(c);
    c.vim.push_undo(snap);
    c.lines = text.split('\n').map(str::to_string).collect();
    c.row = 0;
    c.col = 0;
}

/// Selected characters of `row` as `[start, end)`, if visual mode covers it.
pub fn selected_cols(c: &ComposerState, row: usize) -> Option<(usize, usize)> {
    if !c.vim.mode.is_visual() {
        return None;
    }
    let (a, b) = ordered(c.vim.anchor, (c.row, c.col));
    if row < a.0 || row > b.0 {
        return None;
    }
    if c.vim.mode == VimMode::VisualLine {
        return Some((0, usize::MAX));
    }
    let start = if row == a.0 { a.1 } else { 0 };
    let end = if row == b.0 { b.1 + 1 } else { usize::MAX };
    Some((start, end))
}

fn ordered<T: PartialOrd>(a: T, b: T) -> (T, T) {
    if a <= b { (a, b) } else { (b, a) }
}

// ---------------------------------------------------------------------------
// Flat buffer
// ---------------------------------------------------------------------------

struct Buf {
    t: Vec<char>,
    cur: usize,
}

impl Buf {
    fn load(c: &ComposerState) -> Self {
        let t: Vec<char> = c.text().chars().collect();
        let cur = offset_of(c, (c.row, c.col));
        Self { t, cur }
    }

    fn store(self, c: &mut ComposerState) {
        let text: String = self.t.iter().collect();
        c.lines = text.split('\n').map(str::to_string).collect();
        let before = &self.t[..self.cur.min(self.t.len())];
        c.row = before.iter().filter(|&&ch| ch == '\n').count();
        c.col = before.iter().rev().take_while(|&&ch| ch != '\n').count();
    }

    /// Start of the line containing `i`.
    fn ls(&self, i: usize) -> usize {
        self.t[..i]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |p| p + 1)
    }

    /// End of the line containing `i` (its newline, or the end of the text).
    fn le(&self, i: usize) -> usize {
        self.t[i..]
            .iter()
            .position(|&c| c == '\n')
            .map_or(self.t.len(), |p| i + p)
    }

    fn first_nonblank(&self, i: usize) -> usize {
        let (s, e) = (self.ls(i), self.le(i));
        (s..e).find(|&k| !self.t[k].is_whitespace()).unwrap_or(s)
    }

    /// Normal-mode cursors sit on a character, never past the end of a line.
    fn clamp(&self, i: usize) -> usize {
        let i = i.min(self.t.len());
        let (s, e) = (self.ls(i), self.le(i));
        i.min(e.saturating_sub(1).max(s))
    }

    fn class(&self, i: usize, big: bool) -> u8 {
        let c = self.t[i];
        if c.is_whitespace() {
            0
        } else if big || c.is_alphanumeric() || c == '_' {
            1
        } else {
            2
        }
    }

    fn is_empty_line(&self, i: usize) -> bool {
        self.t[i] == '\n' && (i == 0 || self.t[i - 1] == '\n')
    }

    fn run_end(&self, i: usize, big: bool) -> usize {
        let end = self.le(i);
        if i >= end {
            return i;
        }
        let k = self.class(i, big);
        (i..end).find(|&j| self.class(j, big) != k).unwrap_or(end)
    }

    fn next_word(&self, i: usize, big: bool) -> usize {
        let n = self.t.len();
        if i >= n {
            return n;
        }
        let mut j = if self.class(i, big) == 0 {
            i + 1
        } else {
            self.run_end(i, big)
        };
        while j < n && self.t[j].is_whitespace() && !self.is_empty_line(j) {
            j += 1;
        }
        j
    }

    fn word_end(&self, i: usize, big: bool) -> usize {
        let n = self.t.len();
        let mut j = i + 1;
        while j < n && self.t[j].is_whitespace() {
            j += 1;
        }
        if j >= n {
            return n.saturating_sub(1);
        }
        self.run_end(j, big) - 1
    }

    fn prev_word(&self, i: usize, big: bool) -> usize {
        if i == 0 {
            return 0;
        }
        let mut j = i - 1;
        while j > 0 && self.t[j].is_whitespace() {
            if self.is_empty_line(j) {
                return j;
            }
            j -= 1;
        }
        let k = self.class(j, big);
        while j > 0 && k != 0 && self.class(j - 1, big) == k {
            j -= 1;
        }
        j
    }

    fn vertical(&self, down: bool, count: usize) -> Option<usize> {
        let col = self.cur - self.ls(self.cur);
        let mut i = self.cur;
        for step in 0..count {
            let edge = if down {
                self.le(i) >= self.t.len()
            } else {
                self.ls(i) == 0
            };
            if edge {
                // A large count goes as far as it can; no movement at all is a failure.
                if step == 0 {
                    return None;
                }
                break;
            }
            i = if down { self.le(i) + 1 } else { self.ls(i) - 1 };
        }
        Some((self.ls(i) + col).min(self.le(i)))
    }

    /// `f F t T` on the current line.
    fn find(&self, kind: char, ch: char, count: usize, repeat: bool) -> Option<usize> {
        let (s, e) = (self.ls(self.cur), self.le(self.cur));
        let till = matches!(kind, 't' | 'T');
        // `;` after `t` would otherwise stay stuck in front of the same character.
        let skip = usize::from(till && repeat);
        if matches!(kind, 'f' | 't') {
            (self.cur + 1 + skip..e)
                .filter(|&i| self.t[i] == ch)
                .nth(count - 1)
                .map(|i| if till { i - 1 } else { i })
        } else {
            (s..self.cur.saturating_sub(skip))
                .rev()
                .filter(|&i| self.t[i] == ch)
                .nth(count - 1)
                .map(|i| if till { i + 1 } else { i })
        }
    }

    fn match_bracket(&self) -> Option<usize> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        let end = self.le(self.cur);
        let i = (self.cur..end)
            .find(|&i| PAIRS.iter().any(|&(o, c)| self.t[i] == o || self.t[i] == c))?;
        let &(open, close) = PAIRS
            .iter()
            .find(|&&(o, c)| self.t[i] == o || self.t[i] == c)?;
        if self.t[i] == open {
            self.close_of(i + 1, open, close)
        } else {
            self.open_of(i, open, close)
        }
    }

    /// First unmatched `close` at or after `from`.
    fn close_of(&self, from: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0usize;
        for (i, &ch) in self.t.iter().enumerate().skip(from) {
            if ch == close {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            } else if ch == open {
                depth += 1;
            }
        }
        None
    }

    /// Last unmatched `open` before `before`.
    fn open_of(&self, before: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0usize;
        for i in (0..before).rev() {
            if self.t[i] == open {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            } else if self.t[i] == close {
                depth += 1;
            }
        }
        None
    }

    /// Range `[start, end)` of a text object such as `iw` or `a"`.
    fn text_object(&self, around: bool, obj: char) -> Option<(usize, usize)> {
        let (ls, le) = (self.ls(self.cur), self.le(self.cur));
        let blanks_after = |mut i: usize| {
            while i < le && self.t[i].is_whitespace() {
                i += 1;
            }
            i
        };
        let blanks_before = |mut i: usize| {
            while i > ls && self.t[i - 1].is_whitespace() {
                i -= 1;
            }
            i
        };
        match obj {
            'w' | 'W' => {
                if self.cur >= le {
                    return None;
                }
                let big = obj == 'W';
                let k = self.class(self.cur, big);
                let mut s = self.cur;
                while s > ls && self.class(s - 1, big) == k {
                    s -= 1;
                }
                let mut e = self.run_end(self.cur, big);
                if around {
                    if k == 0 {
                        e = self.run_end(e, big);
                    } else if blanks_after(e) > e {
                        e = blanks_after(e);
                    } else {
                        s = blanks_before(s);
                    }
                }
                Some((s, e))
            }
            '"' | '\'' | '`' => {
                let quotes: Vec<usize> = (ls..le).filter(|&i| self.t[i] == obj).collect();
                let pair = quotes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .find(|pair| pair[1] >= self.cur)?;
                if !around {
                    return Some((pair[0] + 1, pair[1]));
                }
                let e = pair[1] + 1;
                if blanks_after(e) > e {
                    Some((pair[0], blanks_after(e)))
                } else {
                    Some((blanks_before(pair[0]), e))
                }
            }
            _ => {
                let (open, close) = match obj {
                    '(' | ')' | 'b' => ('(', ')'),
                    '[' | ']' => ('[', ']'),
                    '{' | '}' | 'B' => ('{', '}'),
                    '<' | '>' => ('<', '>'),
                    _ => return None,
                };
                let s = if self.t.get(self.cur) == Some(&open) {
                    self.cur
                } else {
                    self.open_of(self.cur, open, close)?
                };
                let e = self.close_of(s + 1, open, close)?;
                Some(if around { (s, e + 1) } else { (s + 1, e) })
            }
        }
    }

    fn slice(&self, s: usize, e: usize) -> String {
        self.t[s..e].iter().collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Exclusive,
    Inclusive,
    Linewise,
}

/// Resolve a single-key motion. `None` means the key is no motion or cannot move.
fn motion(buf: &Buf, key: char, count: Option<usize>, op: Option<char>) -> Option<(usize, Kind)> {
    let n = count.unwrap_or(1);
    let cur = buf.cur;
    let repeat = |f: &dyn Fn(usize) -> usize, times: usize| (0..times).fold(cur, |i, _| f(i));
    Some(match key {
        'h' => (cur.saturating_sub(n).max(buf.ls(cur)), Kind::Exclusive),
        'l' | ' ' => ((cur + n).min(buf.le(cur)), Kind::Exclusive),
        '0' => (buf.ls(cur), Kind::Exclusive),
        '^' | '_' => (buf.first_nonblank(cur), Kind::Exclusive),
        '$' => {
            let mut i = cur;
            for _ in 1..n {
                i = (buf.le(i) + 1).min(buf.t.len());
            }
            (buf.le(i), Kind::Exclusive)
        }
        'w' | 'W' => {
            let big = key == 'W';
            if op.is_none() {
                (repeat(&|i| buf.next_word(i, big), n), Kind::Exclusive)
            } else {
                // Operators stop at the end of the line; `cw` also keeps the trailing space.
                let last = repeat(&|i| buf.next_word(i, big), n - 1);
                let end = if op == Some('c') {
                    buf.run_end(last, big)
                } else {
                    buf.next_word(last, big).min(buf.le(last))
                };
                (end, Kind::Exclusive)
            }
        }
        'b' | 'B' => (
            repeat(&|i| buf.prev_word(i, key == 'B'), n),
            Kind::Exclusive,
        ),
        'e' | 'E' => (repeat(&|i| buf.word_end(i, key == 'E'), n), Kind::Inclusive),
        'j' => (buf.vertical(true, n)?, Kind::Linewise),
        'k' => (buf.vertical(false, n)?, Kind::Linewise),
        // `g` stands for `gg`
        'g' | 'G' => {
            let line = match (key, count) {
                (_, Some(n)) => n - 1,
                ('g', None) => 0,
                _ => usize::MAX,
            };
            let mut i = 0;
            for _ in 0..line {
                let e = buf.le(i);
                if e >= buf.t.len() {
                    break;
                }
                i = e + 1;
            }
            (buf.first_nonblank(i), Kind::Linewise)
        }
        '%' => (buf.match_bracket()?, Kind::Inclusive),
        '}' => {
            let next = |i: usize| {
                (i + 1..buf.t.len())
                    .find(|&j| buf.is_empty_line(j))
                    .unwrap_or(buf.t.len())
            };
            (repeat(&next, n), Kind::Exclusive)
        }
        '{' => {
            let prev = |i: usize| (0..i).rev().find(|&j| buf.is_empty_line(j)).unwrap_or(0);
            (repeat(&prev, n), Kind::Exclusive)
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Key handling
// ---------------------------------------------------------------------------

/// Handle a key in normal or visual mode.
pub fn handle_key(c: &mut ComposerState, key: KeyEvent) -> VimAction {
    let idle = c.vim.mode == VimMode::Normal && c.vim.pending_label().is_empty();
    // `u`, `.` and Ctrl+R manage the undo stack themselves (but `ru` is an ordinary change).
    let is_undo = key.modifiers.contains(KeyModifiers::CONTROL)
        || (c.vim.mode == VimMode::Normal
            && c.vim.op.is_none()
            && c.vim.prefix.is_none()
            && matches!(key.code, KeyCode::Char('u' | '.')));
    if idle && !c.vim.replaying {
        c.vim.recording.clear();
        c.vim.recording_ok = true;
    }
    if c.vim.recording_ok {
        c.vim.recording.push(key);
    }

    let before = Snapshot::of(c);
    let action = dispatch(c, key);

    if c.vim.mode == VimMode::Insert {
        if c.vim.insert_start.is_none() {
            c.vim.insert_start = Some(before);
        }
        return action;
    }
    let buf = Buf::load(c);
    let cur = buf.clamp(buf.cur);
    Buf { cur, ..buf }.store(c);

    if c.vim.mode.is_visual() {
        // Replaying a visual change on other text is not supported.
        c.vim.drop_recording();
    } else if before.lines != c.lines && !is_undo {
        c.vim.push_undo(before);
        if c.vim.recording_ok && !c.vim.replaying {
            c.vim.last_change = std::mem::take(&mut c.vim.recording);
        }
    }
    action
}

fn dispatch(c: &mut ComposerState, key: KeyEvent) -> VimAction {
    let word_arrow =
        matches!(key.code, KeyCode::Left | KeyCode::Right) && !key.modifiers.is_empty();
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && !word_arrow {
        c.vim.reset_pending();
        return match key.code {
            KeyCode::Char('r') => {
                if redo(c) {
                    c.vim.mode = VimMode::Normal;
                }
                VimAction::None
            }
            KeyCode::Char('d') => VimAction::ScrollHalfPage { down: true },
            KeyCode::Char('u') => VimAction::ScrollHalfPage { down: false },
            _ => VimAction::None,
        };
    }
    if key.modifiers.contains(KeyModifiers::ALT) && !word_arrow {
        return VimAction::None;
    }

    let ch = match key.code {
        KeyCode::Esc => {
            let idle = c.vim.mode == VimMode::Normal && c.vim.pending_label().is_empty();
            c.vim.reset_pending();
            c.vim.mode = VimMode::Normal;
            return if idle {
                VimAction::LeaveComposer
            } else {
                VimAction::None
            };
        }
        KeyCode::Enter => {
            let send = c.vim.mode == VimMode::Normal
                && c.vim.pending_label().is_empty()
                && key.modifiers.is_empty();
            c.vim.reset_pending();
            return if send {
                VimAction::Submit
            } else {
                VimAction::None
            };
        }
        KeyCode::Backspace if !c.has_text() => return VimAction::Unhandled,
        KeyCode::Left if word_arrow => 'b',
        KeyCode::Right if word_arrow => 'w',
        KeyCode::Left | KeyCode::Backspace => 'h',
        KeyCode::Right => 'l',
        KeyCode::Up => 'k',
        KeyCode::Down => 'j',
        KeyCode::Home => '0',
        KeyCode::End => '$',
        KeyCode::Delete => 'x',
        KeyCode::Char(ch) => ch,
        _ => {
            c.vim.reset_pending();
            return VimAction::Unhandled;
        }
    };

    if let Some(prefix) = c.vim.prefix.take() {
        finish_prefix(c, prefix, ch, matches!(key.code, KeyCode::Char(_)));
        return VimAction::None;
    }

    // Counts (`0` is a motion unless a count already started)
    if let Some(d) = ch.to_digit(10)
        && key.code == KeyCode::Char(ch)
        && (d != 0 || c.vim.count.is_some())
    {
        let n = c.vim.count.unwrap_or(0) * 10 + d as usize;
        c.vim.count = Some(n.min(MAX_COUNT));
        return VimAction::None;
    }

    let visual = c.vim.mode.is_visual();
    let wants_object = visual || c.vim.op.is_some();
    if matches!(ch, 'g' | 'f' | 'F' | 't' | 'T')
        || (matches!(ch, 'i' | 'a') && wants_object)
        || (ch == 'r' && c.vim.op.is_none())
    {
        c.vim.prefix = Some(ch);
        return VimAction::None;
    }

    if matches!(ch, ';' | ',') {
        if let Some((kind, target)) = c.vim.last_find {
            let kind = match (ch, kind) {
                (';', k) => k,
                (_, 'f') => 'F',
                (_, 'F') => 'f',
                (_, 't') => 'T',
                _ => 't',
            };
            run_find(c, kind, target, true);
        }
        c.vim.reset_pending();
        return VimAction::None;
    }

    if let Some(op) = c.vim.op {
        if ch == op {
            // dd / cc / yy
            let n = total_count(c).unwrap_or(1);
            let buf = Buf::load(c);
            let mut end = buf.cur;
            for _ in 1..n {
                let e = buf.le(end);
                if e >= buf.t.len() {
                    break;
                }
                end = e + 1;
            }
            operate(c, op, buf.cur, end, Kind::Linewise);
            c.vim.reset_pending();
            return VimAction::None;
        }
        run_motion(c, ch);
        c.vim.reset_pending();
        return VimAction::None;
    }

    if visual {
        visual_key(c, ch);
        return VimAction::None;
    }
    normal_key(c, ch)
}

fn total_count(c: &ComposerState) -> Option<usize> {
    match (c.vim.op_count, c.vim.count) {
        (None, None) => None,
        (a, b) => Some((a.unwrap_or(1) * b.unwrap_or(1)).min(MAX_COUNT)),
    }
}

fn apply_target(c: &mut ComposerState, target: usize, kind: Kind) {
    let mut buf = Buf::load(c);
    if let Some(op) = c.vim.op {
        operate(c, op, buf.cur, target, kind);
    } else {
        buf.cur = buf.clamp(target);
        buf.store(c);
    }
}

fn run_motion(c: &mut ComposerState, ch: char) -> bool {
    let buf = Buf::load(c);
    match motion(&buf, ch, total_count(c), c.vim.op) {
        Some((target, kind)) => {
            apply_target(c, target, kind);
            true
        }
        None => false,
    }
}

fn run_find(c: &mut ComposerState, kind: char, target: char, repeat: bool) {
    let buf = Buf::load(c);
    if let Some(i) = buf.find(kind, target, total_count(c).unwrap_or(1), repeat) {
        let k = if matches!(kind, 'f' | 't') {
            Kind::Inclusive
        } else {
            Kind::Exclusive
        };
        apply_target(c, i, k);
    }
}

fn finish_prefix(c: &mut ComposerState, prefix: char, ch: char, is_char: bool) {
    match prefix {
        'g' if ch == 'g' => {
            run_motion(c, 'g');
        }
        'f' | 'F' | 't' | 'T' if is_char => {
            c.vim.last_find = Some((prefix, ch));
            run_find(c, prefix, ch, false);
        }
        'r' if is_char => {
            let mut buf = Buf::load(c);
            if c.vim.mode.is_visual() {
                let (s, e) = visual_range(c, &buf);
                for x in &mut buf.t[s..e] {
                    if *x != '\n' {
                        *x = ch;
                    }
                }
                buf.cur = s;
                c.vim.mode = VimMode::Normal;
                buf.store(c);
            } else {
                let n = c.vim.count.unwrap_or(1);
                let end = buf.cur + n;
                if end <= buf.le(buf.cur) {
                    buf.t[buf.cur..end].fill(ch);
                    buf.cur = end - 1;
                    buf.store(c);
                }
            }
        }
        'i' | 'a' if is_char => {
            let mut buf = Buf::load(c);
            if let Some((s, e)) = buf.text_object(prefix == 'a', ch) {
                if let Some(op) = c.vim.op {
                    operate(c, op, s, e, Kind::Exclusive);
                } else if e > s {
                    c.vim.mode = VimMode::Visual;
                    buf.cur = s;
                    Buf {
                        t: buf.t.clone(),
                        cur: s,
                    }
                    .store(c);
                    c.vim.anchor = (c.row, c.col);
                    buf.cur = e - 1;
                    buf.store(c);
                }
            }
        }
        _ => {}
    }
    c.vim.reset_pending();
}

/// Apply `d`, `c` or `y` between two offsets.
fn operate(c: &mut ComposerState, op: char, a: usize, b: usize, kind: Kind) {
    let mut buf = Buf::load(c);
    let (mut s, mut e) = ordered(a, b);
    let linewise = kind == Kind::Linewise;
    if linewise {
        s = buf.ls(s);
        e = buf.le(e);
    } else if kind == Kind::Inclusive {
        e = (e + 1).min(buf.t.len());
    }
    if linewise || s < e {
        c.vim.register = buf.slice(s, e);
        c.vim.register_linewise = linewise;
    }
    match op {
        'y' => {
            // Linewise yanks keep the column unless they reach upwards.
            buf.cur = if linewise && a <= b { buf.cur } else { s };
        }
        'd' if linewise => {
            if e < buf.t.len() {
                buf.t.drain(s..=e);
            } else {
                buf.t.drain(s.saturating_sub(1)..e);
            }
            buf.cur = buf.first_nonblank(s.min(buf.t.len()));
        }
        _ => {
            buf.t.drain(s..e);
            buf.cur = s;
        }
    }
    buf.store(c);
    if op == 'c' {
        c.vim.mode = VimMode::Insert;
    }
}

fn put(c: &mut ComposerState, after: bool, n: usize) {
    if c.vim.register.is_empty() && !c.vim.register_linewise {
        return;
    }
    let mut buf = Buf::load(c);
    if c.vim.register_linewise {
        let body = vec![c.vim.register.as_str(); n].join("\n");
        let (at, text) = if after {
            (buf.le(buf.cur), format!("\n{body}"))
        } else {
            (buf.ls(buf.cur), format!("{body}\n"))
        };
        buf.t.splice(at..at, text.chars());
        buf.cur = buf.first_nonblank(at + usize::from(after));
    } else {
        let text: Vec<char> = c.vim.register.repeat(n).chars().collect();
        let at = if after && buf.cur < buf.le(buf.cur) {
            buf.cur + 1
        } else {
            buf.cur
        };
        let len = text.len();
        let multiline = text.contains(&'\n');
        buf.t.splice(at..at, text);
        buf.cur = if multiline { at } else { at + len - 1 };
    }
    buf.store(c);
}

fn toggle_case(ch: char) -> char {
    let mut it: Box<dyn Iterator<Item = char>> = if ch.is_uppercase() {
        Box::new(ch.to_lowercase())
    } else {
        Box::new(ch.to_uppercase())
    };
    match (it.next(), it.next()) {
        (Some(x), None) => x,
        _ => ch, // e.g. ß has no one-character uppercase
    }
}

fn join_lines(buf: &mut Buf, times: usize) {
    for _ in 0..times {
        let e = buf.le(buf.cur);
        if e >= buf.t.len() {
            return;
        }
        let mut next = e + 1;
        while next < buf.t.len() && matches!(buf.t[next], ' ' | '\t') {
            next += 1;
        }
        let needs_space = e > buf.ls(e)
            && !buf.t[e - 1].is_whitespace()
            && next < buf.t.len()
            && buf.t[next] != '\n';
        buf.t.splice(e..next, needs_space.then_some(' '));
        buf.cur = e;
    }
}

fn normal_key(c: &mut ComposerState, ch: char) -> VimAction {
    let count = c.vim.count;
    let n = count.unwrap_or(1);
    let mut buf = Buf::load(c);
    let (cur, ls, le) = (buf.cur, buf.ls(buf.cur), buf.le(buf.cur));

    if matches!(ch, 'd' | 'c' | 'y') {
        c.vim.op = Some(ch);
        c.vim.op_count = c.vim.count.take();
        return VimAction::None;
    }
    c.vim.count = None;

    match ch {
        // Insert
        'i' | 'a' | 'I' | 'A' => {
            buf.cur = match ch {
                'a' => (cur + 1).min(le),
                'I' => buf.first_nonblank(cur),
                'A' => le,
                _ => cur,
            };
            buf.store(c);
            c.vim.mode = VimMode::Insert;
            c.vim.insert_again = n - 1;
        }
        'o' => {
            buf.t.insert(le, '\n');
            buf.cur = le + 1;
            buf.store(c);
            c.vim.mode = VimMode::Insert;
        }
        'O' => {
            buf.t.insert(ls, '\n');
            buf.cur = ls;
            buf.store(c);
            c.vim.mode = VimMode::Insert;
        }

        // Edit
        'x' => operate(c, 'd', cur, (cur + n).min(le), Kind::Exclusive),
        'X' => operate(c, 'd', cur.saturating_sub(n).max(ls), cur, Kind::Exclusive),
        's' => operate(c, 'c', cur, (cur + n).min(le), Kind::Exclusive),
        'D' => operate(c, 'd', cur, le, Kind::Exclusive),
        'C' => operate(c, 'c', cur, le, Kind::Exclusive),
        'S' | 'Y' => {
            let end = buf.vertical(true, n - 1).unwrap_or(buf.t.len());
            let op = if ch == 'S' { 'c' } else { 'y' };
            operate(c, op, cur, end, Kind::Linewise);
        }
        'p' => put(c, true, n),
        'P' => put(c, false, n),
        'J' => {
            join_lines(&mut buf, n.max(2) - 1);
            buf.store(c);
        }
        '~' => {
            let end = (cur + n).min(le);
            for x in &mut buf.t[cur..end] {
                *x = toggle_case(*x);
            }
            buf.cur = end;
            buf.store(c);
        }
        'u' => {
            for _ in 0..n {
                if !undo(c) {
                    break;
                }
            }
        }
        '.' => replay(c, n),

        // Select
        'v' | 'V' => {
            c.vim.anchor = (c.row, c.col);
            c.vim.mode = if ch == 'v' {
                VimMode::Visual
            } else {
                VimMode::VisualLine
            };
        }

        // Outside the prompt
        '/' | ':' if !c.has_text() => return VimAction::OpenCommandMenu,
        '?' => return VimAction::Help,

        _ => {
            c.vim.count = count;
            let moved = run_motion(c, ch);
            c.vim.count = None;
            if !moved && ch == 'k' {
                return VimAction::HistoryPrev;
            }
            if !moved && ch == 'j' {
                return VimAction::HistoryNext;
            }
        }
    }
    VimAction::None
}

fn offset_of(c: &ComposerState, (row, col): (usize, usize)) -> usize {
    let row = row.min(c.lines.len() - 1);
    let before: usize = c.lines[..row].iter().map(|l| l.chars().count() + 1).sum();
    before + col.min(c.lines[row].chars().count())
}

/// Selected offsets `[start, end)`.
fn visual_range(c: &ComposerState, buf: &Buf) -> (usize, usize) {
    let (s, e) = ordered(offset_of(c, c.vim.anchor), buf.cur);
    if c.vim.mode == VimMode::VisualLine {
        (buf.ls(s), buf.le(e))
    } else {
        (s, (e + 1).min(buf.t.len()))
    }
}

fn visual_key(c: &mut ComposerState, ch: char) {
    let mut buf = Buf::load(c);
    let (s, e) = visual_range(c, &buf);
    let kind = if c.vim.mode == VimMode::VisualLine {
        Kind::Linewise
    } else {
        Kind::Exclusive
    };
    match ch {
        'd' | 'x' | 'y' | 'c' | 's' => {
            let op = match ch {
                'x' => 'd',
                's' => 'c',
                other => other,
            };
            c.vim.mode = VimMode::Normal;
            operate(c, op, s, e, kind);
            if op == 'y' {
                let t = Buf::load(c).t;
                Buf { t, cur: s }.store(c);
            }
        }
        'p' | 'P' => {
            let (text, linewise) = (c.vim.register.clone(), c.vim.register_linewise);
            c.vim.mode = VimMode::Normal;
            // Replace the selection in place; the replaced text becomes the register.
            let mut new: Vec<char> = text.chars().collect();
            if linewise && kind != Kind::Linewise {
                new.insert(0, '\n');
                new.push('\n');
            }
            c.vim.register = buf.slice(s, e);
            c.vim.register_linewise = kind == Kind::Linewise;
            let len = new.len();
            buf.t.splice(s..e, new);
            buf.cur = if linewise || kind == Kind::Linewise {
                s
            } else {
                s + len.saturating_sub(1)
            };
            buf.store(c);
        }
        '~' | 'u' | 'U' => {
            for x in &mut buf.t[s..e] {
                let upper = x.is_uppercase();
                if ch == '~' || (ch == 'u' && upper) || (ch == 'U' && !upper) {
                    *x = toggle_case(*x);
                }
            }
            buf.cur = s;
            buf.store(c);
            c.vim.mode = VimMode::Normal;
        }
        'J' => {
            let breaks = buf.t[s..e].iter().filter(|&&x| x == '\n').count();
            buf.cur = s;
            join_lines(&mut buf, breaks.max(1));
            buf.store(c);
            c.vim.mode = VimMode::Normal;
        }
        'o' => {
            let here = (c.row, c.col);
            (c.row, c.col) = c.vim.anchor;
            c.vim.anchor = here;
        }
        'v' | 'V' => {
            let want = if ch == 'v' {
                VimMode::Visual
            } else {
                VimMode::VisualLine
            };
            c.vim.mode = if c.vim.mode == want {
                VimMode::Normal
            } else {
                want
            };
        }
        _ => {
            run_motion(c, ch);
        }
    }
    c.vim.reset_pending();
}

/// `.` feeds the keys of the last change back in.
fn replay(c: &mut ComposerState, times: usize) {
    let keys = c.vim.last_change.clone();
    if keys.is_empty() {
        return;
    }
    c.vim.drop_recording();
    c.vim.replaying = true;
    for _ in 0..times {
        for &key in &keys {
            if c.vim.mode != VimMode::Insert {
                handle_key(c, key);
            } else if key.code == KeyCode::Esc {
                leave_insert(c);
            } else {
                if c.vim.insert_again > 0 {
                    c.vim.inserted.push(key);
                }
                replay_insert_key(c, key);
            }
        }
    }
    c.vim.replaying = false;
}

fn replay_insert_key(c: &mut ComposerState, key: KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if editing::handle_key(c, key) {
        return;
    }
    match key.code {
        KeyCode::Enter => c.insert_newline(),
        KeyCode::Char('j') if ctrl => c.insert_newline(),
        KeyCode::Char(ch) if !ctrl && !alt => c.insert_char(ch),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Type `keys` in normal mode on `text` (cursor at the start). `\x1b` is Esc, `\x12` Ctrl+R.
    fn run(text: &str, keys: &str) -> ComposerState {
        let mut c = ComposerState {
            lines: text.split('\n').map(str::to_string).collect(),
            ..Default::default()
        };
        c.vim.mode = VimMode::Normal;
        feed(&mut c, keys);
        c
    }

    fn feed(c: &mut ComposerState, keys: &str) {
        for ch in keys.chars() {
            let key = match ch {
                '\x1b' => KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                '\x12' => KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
                _ => KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
            };
            if c.vim.mode != VimMode::Insert {
                handle_key(c, key);
            } else if ch == '\x1b' {
                leave_insert(c);
            } else {
                before_insert_key(c, key);
                replay_insert_key(c, key);
            }
        }
    }

    #[track_caller]
    fn check(text: &str, keys: &str, want: &str, pos: (usize, usize)) {
        let c = run(text, keys);
        assert_eq!(c.text(), want, "text after {keys:?}");
        assert_eq!((c.row, c.col), pos, "cursor after {keys:?}");
    }

    #[test]
    fn motions() {
        let t = "foo bar.baz  qux\n\n  last line";
        for (keys, pos) in [
            ("w", (0, 4)),
            ("ww", (0, 7)),
            ("2W", (0, 13)),
            ("3Ww", (2, 2)),
            ("e", (0, 2)),
            ("2e", (0, 6)),
            ("$", (0, 15)),
            ("$b", (0, 13)),
            ("$0", (0, 0)),
            ("G", (2, 2)),
            ("G$gg", (0, 0)),
            ("2G", (1, 0)),
            ("G0^", (2, 2)),
            ("fz", (0, 10)),
            ("tz", (0, 9)),
            ("fa;", (0, 9)),
            ("ta;", (0, 8)),
            ("fa;,", (0, 5)),
            ("$Fb", (0, 8)),
            ("$Tb", (0, 9)),
            ("}", (1, 0)),
            ("G{", (1, 0)),
            ("10l", (0, 10)),
            ("99l", (0, 15)),
            ("jj", (2, 0)),
        ] {
            check(t, keys, t, pos);
        }
        check("a (b [c] d) e", "%", "a (b [c] d) e", (0, 10));
        check("a (b [c] d) e", "%%", "a (b [c] d) e", (0, 2));
    }

    #[test]
    fn operators() {
        check("foo bar baz", "dw", "bar baz", (0, 0));
        check("foo bar baz", "2dw", "baz", (0, 0));
        check("foo bar baz", "d2w", "baz", (0, 0));
        check("foo\nbar", "dw", "\nbar", (0, 0));
        check("foo bar", "cwnew\x1b", "new bar", (0, 2));
        check("a bar", "cwx\x1b", "x bar", (0, 0));
        check("foo bar", "wd$", "foo ", (0, 3));
        check("foo bar", "wD", "foo ", (0, 3));
        check("foo bar", "wCend\x1b", "foo end", (0, 6));
        check("foo bar", "$db", "foo r", (0, 4));
        check("foo bar", "de", " bar", (0, 0));
        check("foo(bar)", "dt(", "(bar)", (0, 0));
        check("foo(bar)", "df(", "bar)", (0, 0));
        check("a\nb\nc", "dd", "b\nc", (0, 0));
        check("a\nb\nc", "Gdd", "a\nb", (1, 0));
        check("a\nb\nc", "2dd", "c", (0, 0));
        check("a\nb\nc", "dj", "c", (0, 0));
        check("a\nb\nc", "jdG", "a", (0, 0));
        check("a\nb\nc", "Gdgg", "", (0, 0));
        check("only", "dj", "only", (0, 0));
        check("only", "dd", "", (0, 0));
        check("a\nb", "ccnew\x1b", "new\nb", (0, 2));
        check("a\nb\nc", "2Sz\x1b", "z\nc", (0, 0));
        check("abcd", "2x", "cd", (0, 0));
        check("abcd", "$X", "abd", (0, 2));
        check("abcd", "sXY\x1b", "XYbcd", (0, 1));
        check("abcd", "2rz", "zzcd", (0, 1));
        check("abcd", "9rz", "abcd", (0, 0));
        check("abCd", "4~", "ABcD", (0, 3));
        check("a\n  b\nc", "J", "a b\nc", (0, 1));
        check("a\nb\nc", "3J", "a b c", (0, 3));
    }

    #[test]
    fn text_objects() {
        check("foo bar baz", "wdiw", "foo  baz", (0, 4));
        check("foo bar baz", "wdaw", "foo baz", (0, 4));
        check("foo bar", "wdaw", "foo", (0, 2));
        check(
            "say \"hi there\" now",
            "ci\"yo\x1b",
            "say \"yo\" now",
            (0, 6),
        );
        check("say \"hi\" now", "da\"", "say now", (0, 4));
        check("f(a, (b), c)", "fbdi(", "f(a, (), c)", (0, 6));
        check("f(a, (b), c)", "fadi(", "f()", (0, 2));
        check("f{a}", "fada{", "f", (0, 0));
        check("no quotes", "di\"", "no quotes", (0, 0));
    }

    #[test]
    fn yank_and_put() {
        check("foo bar", "yw$p", "foo barfoo ", (0, 10));
        check("foo bar", "ywP", "foo foo bar", (0, 3));
        check("a\nb", "yyjp", "a\nb\na", (2, 0));
        check("a\nb", "yyP", "a\na\nb", (0, 0));
        check("a\nb", "yy2p", "a\na\na\nb", (1, 0));
        check("ab", "xp", "ba", (0, 1));
        check("a\nb", "ddp", "b\na", (1, 0));
        check("foo", "p", "foo", (0, 0));
    }

    #[test]
    fn a_count_repeats_typed_text() {
        assert_eq!(run("ab", "3ix\x1b").lines, ["xxxab"]);
        assert_eq!(run("ab", "2Ayz\x1b").lines, ["abyzyz"]);
        // One step back, and `.` does the same again
        assert_eq!(run("ab", "3ix\x1bu").lines, ["ab"]);
        assert_eq!(run("ab", "2ix\x1b0.").lines, ["xxxxab"]);
        assert_eq!(run("ab", "3ix\x1biy\x1b").lines, ["xxyxab"]);
    }

    #[test]
    fn insert_entries_undo_redo_and_dot() {
        check("  ab", "$ix\x1b", "  axb", (0, 3));
        check("  ab", "Ix\x1b", "  xab", (0, 2));
        check("ab", "Ax\x1b", "abx", (0, 2));
        check("ab", "ax\x1b", "axb", (0, 1));
        check("a\nb", "ox\x1b", "a\nx\nb", (1, 0));
        check("a\nb", "Ox\x1b", "x\na\nb", (0, 0));

        check("foo bar", "dwu", "foo bar", (0, 0));
        check("foo bar", "dwu\x12", "bar", (0, 0));
        check("foo", "Axyz\x1bu", "foo", (0, 0));
        check("a b c d", "dwdw2u", "a b c d", (0, 0));
        check("foo", "ccbar\x1bu", "foo", (0, 0));

        check("a b c d", "dw..", "d", (0, 0));
        check("foo foo", "cwbar\x1bw.", "bar bar", (0, 6));
        check("foo foo", "cwbar\x1bw.u", "bar foo", (0, 4));
        check("a b c d", "dw2.", "d", (0, 0));
        check("a", "Ax\x1b..u", "axx", (0, 2));
    }

    #[test]
    fn visual_mode() {
        check("foo bar", "ved", " bar", (0, 0));
        check("foo bar", "vey$p", "foo barfoo", (0, 9));
        check("foo bar", "wviwcx\x1b", "foo x", (0, 4));
        check("a\nb\nc", "Vjd", "c", (0, 0));
        check("a\nb\nc", "Vyjp", "a\nb\na\nc", (2, 0));
        check("foo bar", "yiwwviwp", "foo foo", (0, 6));
        check("foo", "veU", "FOO", (0, 0));
        check("foo", "vlrx", "xxo", (0, 0));
        check("foo bar", "wvbd", "ar", (0, 0));
        check("foo", "vl\x1bx", "fo", (0, 1));
        let c = run("foo bar\nbaz", "wvj");
        assert_eq!(selected_cols(&c, 0), Some((4, usize::MAX)));
        assert_eq!(selected_cols(&c, 1), Some((0, 3)));
        assert_eq!(selected_cols(&c, 2), None);
    }

    #[test]
    fn unicode_and_empty_text_never_panic() {
        check("héé ñandú", "wdw", "héé ", (0, 3));
        check("日本 語", "x", "本 語", (0, 0));
        let commands = [
            "w", "b", "e", "ge", "$", "G", "gg", "%", "{", "}", "x", "X", "D", "C\x1b", "s\x1b",
            "S\x1b", "dd", "cc\x1b", "yy", "p", "P", "J", "~", "u", "\x12", ".", "rx", "diw",
            "daw", "ci(\x1b", "dw", "db", "de", "dG", "dgg", "vd", "Vd", "vp", "Vp", "vJ", "v~",
            "dj", "dk", "9.", "o\x1b", "O\x1b", "vy", "Vc\x1b", ";", ",", "fa", "99p", "vaw",
        ];
        for text in ["", "\n", "a", "a\n", "\n\na b\n", "  ", "(\n)"] {
            for a in commands {
                for b in commands {
                    let mut c = run(text, a);
                    feed(&mut c, b);
                    feed(&mut c, "\x1b");
                    assert!(c.row < c.lines.len(), "{text:?} {a:?} {b:?}");
                    assert!(c.col <= c.lines[c.row].chars().count());
                }
            }
        }
    }
}
