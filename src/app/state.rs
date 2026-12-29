use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::KeyEvent;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::acp::agy_api::AgyApi;
use crate::acp::backend::BackendEvent;
use crate::acp::protocol::{
    AutoReviewInfo, AvailableCommand, ConfigOption, ModeInfo, ModelInfo, PermissionRequest,
    QuestionRequest, SessionStateInit, SessionSummary, SessionUpdate, ToolCallData,
    ToolContentBlock, is_sign_in_error,
};
use crate::app::agy_data::{
    UsageData, fetch_agy_usage, load_cached_usage, mock_usage_data, save_cached_usage,
    usage_cache_path,
};
use crate::app::agy_settings::{AgySettings, schema_cache_path};
use crate::app::commands::COMMANDS;
use crate::app::delete_sessions::DeleteRequest;
use crate::app::files::index_workspace_files;
use crate::app::files::{fuzzy_filter, fuzzy_score};
use crate::app::image_store::{load_draft_images, load_session_images, save_draft_images};
use crate::app::models::{
    ModelFamily, ModelPickerFocus, OrchestratorConfig, agy_settings_path, filter_families,
    find_active_position, group_models, load_agy_orchestrator_settings, save_session_model_to,
    xagy_last_model_path,
};
use crate::app::notify::{
    Notification, NotificationKind, extract_assistant_preview, sanitize_line,
};
use crate::app::panel::Panel;
use crate::app::question::QuestionState;
use crate::app::requests::{Guard, describe as describe_permission};
use crate::app::send::{Open, Prompt};
use crate::app::session_list::{favorites_path, toggle_favorite};
use crate::app::shell::{ShellResult, ShellTask};
use crate::app::speed::Speed;
use crate::app::tools::ToolState;
use crate::app::transcript::Transcript;
use crate::app::vim::VimState;
use crate::config::{
    BackgroundPreset, BackgroundSpec, Config, DiffStyle, ThemeConfig, ThemeMode, ThemePreset,
    WatcherSource, parse_background_spec,
};
use crate::diff::DiffDocument;
use crate::markdown::Join;
use crate::theme::ThemePalette;
use crate::ui::clipboard::{ImageAttachment, MediaAttachment};
use crate::ui::diff_inspector::DiffRows;
use crate::ui::layout::SIDEBAR_MIN_WIDTH;

const BTW_TITLE: &str = "Side question";

/// Most files offered by the `@file` popup at once (it scrolls).
const MAX_POPUP_FILES: usize = 100;

/// Two Esc presses this close together interrupt agy in vim mode.
const DOUBLE_ESC_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor_x: u16,
    pub anchor_y: u16,
    pub end_x: u16,
    pub end_y: u16,
    pub active: bool,
}

impl TextSelection {
    pub fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        if (self.anchor_y, self.anchor_x) <= (self.end_y, self.end_x) {
            ((self.anchor_x, self.anchor_y), (self.end_x, self.end_y))
        } else {
            ((self.end_x, self.end_y), (self.anchor_x, self.anchor_y))
        }
    }

    pub fn contains(&self, x: u16, y: u16, clamp: Option<Rect>) -> bool {
        if let Some(r) = clamp
            && (x < r.x || x >= r.x + r.width || y < r.y || y >= r.y + r.height)
        {
            return false;
        }
        let ((sx, sy), (ex, ey)) = self.ordered();
        if y < sy || y > ey {
            return false;
        }
        if sy == ey {
            x >= sx && x <= ex
        } else if y == sy {
            x >= sx
        } else if y == ey {
            x <= ex
        } else {
            true
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KittyImagePlacement {
    pub id: u32,
    pub rect: Rect,
    pub png_base64: String,
    pub badge: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Composer,
    Conversation,
    Sidebar,
    DiffInspector,
}

pub use crate::config::{ActivityTab, SidebarTab};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OrchestratorPhase {
    #[default]
    Idle,
    Planning,
    Executing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Subagent,
    Swarm,
    Workflow,
}

impl AgentKind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Subagent => "subagent",
            Self::Swarm => "swarm",
            Self::Workflow => "workflow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStatus {
    Running,
    Waiting,
    Done,
    Failed,
}

#[derive(Debug, Clone)]
pub struct TrackedAgent {
    pub id: String,
    pub name: String,
    pub kind: AgentKind,
    pub model: String,
    pub task: String,
    pub status: AgentStatus,
    pub started_at: Instant,
    pub duration_ms: Option<u64>,
    pub conversation_id: Option<String>,
}

/// A change that work in the background makes when it is done.
pub struct Update(pub Box<dyn FnOnce(&mut AppState) + Send>);

impl std::fmt::Debug for Update {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Update")
    }
}

#[derive(Debug)]
pub enum UiAsyncEvent {
    Update(Update),
    UsageLoaded(Result<UsageData, String>),
    InfoLoaded {
        title: String,
        content: String,
    },
    DeletionSize {
        ids: Vec<String>,
        size: String,
    },
    SessionsDeleted {
        ids: Vec<String>,
        result: Result<(), String>,
    },
    FilesIndexed {
        cwd: String,
        files: Vec<String>,
    },
    CommitTreeLoaded {
        cwd: String,
        commits: Vec<GitCommitEntry>,
    },
    GitDiffLoaded {
        cwd: String,
        files: Vec<ChangedFileRecord>,
    },
    SettingsListRefreshed(Result<(), String>),
}

/// Work that needs the terminal for itself, or a new connection to agy. The event loop does it.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Open the conversation in agy, optionally passing extra flags or standalone subcommands.
    OpenAgy(Vec<String>),
    Open(Open),
    Login,
    Logout,
    Doctor,
    UpdateAgy,
    Reconnect,
    /// Open a file, at a line if one is given.
    Edit(std::path::PathBuf, Option<usize>),
    /// Open a file or folder with a specific configured command (e.g. `nvim`, `yazi`, `code`).
    OpenWith {
        command: String,
        path: std::path::PathBuf,
        line: Option<usize>,
    },
    /// Open a file, folder, or URL with the OS default app (falls back to editor if headless).
    OpenExternal {
        target: String,
        fallback_edit: Option<(std::path::PathBuf, Option<usize>)>,
    },
    EditPrompt,
}

/// A yes or no question from xagy. Enter runs `job`.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub title: String,
    pub lines: Vec<String>,
    /// What Enter does, for the hint.
    pub action: String,
    pub job: Option<Job>,
    /// Message that is sent as it is, with Enter or `s` if there is a job.
    pub text: Option<String>,
}

/// `/btw`: a question answered in a copy of the conversation.
#[derive(Debug, Clone)]
pub struct Btw {
    pub session_id: String,
    pub model: String,
    pub question: String,
    pub answer: String,
    pub done: bool,
}

#[derive(Debug, Clone)]
pub enum AgentRequest {
    Permission(Box<PermissionRequest>),
    Question(QuestionRequest),
}

impl AgentRequest {
    pub fn session_id(&self) -> &str {
        match self {
            Self::Permission(r) => &r.session_id,
            Self::Question(r) => &r.session_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    SessionSwitcher,
    PermissionPrompt,
    ModelPicker,
    ModePicker,
    ThemePicker,
    Help,
    ImagePreview,
    UsageModal,
    InfoModal,
    Question,
    Confirm,
    DeleteSessions,
    Panel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePickerPane {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeCategory {
    Builtin,
    Matugen,
    Caelestia,
    Pywal,
    Ansi,
    Background,
}

impl ThemeCategory {
    pub const ALL: [Self; 6] = [
        Self::Builtin,
        Self::Matugen,
        Self::Caelestia,
        Self::Pywal,
        Self::Ansi,
        Self::Background,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "Themes",
            Self::Matugen => "Matugen",
            Self::Caelestia => "Caelestia",
            Self::Pywal => "Pywal",
            Self::Ansi => "Terminal ANSI",
            Self::Background => "Background",
        }
    }

    pub fn right_item_count(self) -> usize {
        match self {
            Self::Builtin => ThemePreset::ALL.len(),
            Self::Matugen | Self::Caelestia | Self::Pywal => 2,
            Self::Ansi => 1,
            Self::Background => BackgroundPreset::ALL.len() + 1,
        }
    }

    pub fn watcher_source(self) -> Option<WatcherSource> {
        match self {
            Self::Matugen => Some(WatcherSource::Matugen),
            Self::Caelestia => Some(WatcherSource::Caelestia),
            Self::Pywal => Some(WatcherSource::Pywal),
            Self::Builtin | Self::Ansi | Self::Background => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

#[derive(Debug, Clone)]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub title: String,
    pub kind: String,
    pub status: ToolStatus,
    pub locations: Vec<String>,
    pub diffs: Vec<DiffDocument>,
    pub command_line: Option<String>,
    pub output_preview: String,
    pub auto_review: Option<AutoReviewInfo>,
    pub started_at: Instant,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffMode {
    #[default]
    AllChanges,
    PerTurn,
    CommitTree,
}

impl DiffMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::AllChanges => "All Changes",
            Self::PerTurn => "Per Turn",
            Self::CommitTree => "Commit Tree",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::AllChanges => Self::PerTurn,
            Self::PerTurn => Self::CommitTree,
            Self::CommitTree => Self::AllChanges,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TurnDiffGroup {
    pub turn: usize,
    pub label: String,
    pub files: Vec<ChangedFileRecord>,
}

#[derive(Debug, Clone)]
pub struct GitCommitEntry {
    pub hash: String,
    pub subject: String,
    pub date: String,
    pub files: Vec<ChangedFileRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffComment {
    pub path: String,
    pub line_ref: String,
    pub line_text: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct ChangedFileRecord {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    pub latest_diff: DiffDocument,
    pub tool_call_id: String,
}

#[derive(Debug, Clone)]
pub struct ConvImageSlot {
    pub turn_idx: usize,
    pub img_idx: usize,
    pub line_start: usize,
    pub line_height: usize,
    pub col_offset: u16,
    pub col_width: u16,
    pub overflow_more: usize,
    pub image_id: usize,
    pub width: u32,
    pub height: u32,
    pub thumb_rgb: Vec<Vec<(u8, u8, u8)>>,
    pub png_base64: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ConvImageNav {
    pub turn_idx: usize,
    pub line_offset: usize,
    pub prev_col: u16,
    pub prev_width: u16,
    pub next_col: u16,
    pub next_width: u16,
    pub can_prev: bool,
    pub can_next: bool,
    pub max_offset: usize,
}

#[derive(Debug, Clone)]
pub enum Turn {
    User {
        prompt_index: usize,
        text: String,
        images: Vec<ImageAttachment>,
        media: Vec<MediaAttachment>,
    },
    Assistant {
        thinking: String,
        thinking_expanded: bool,
        thinking_started_at: Option<Instant>,
        thinking_duration_ms: u64,
        text: String,
        streaming: bool,
        message_id: Option<String>,
    },
    /// The user stopped agy here.
    Interrupted,
    /// `!command` run by the user. No output yet while it runs.
    Shell {
        id: u64,
        command: String,
        /// Folder it ran in.
        cwd: String,
        /// Folder after it, if it changed.
        moved_to: Option<String>,
        output: Option<String>,
        ok: bool,
    },
    /// A message from xagy itself.
    Notice(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupMention {
    pub label: String,
    pub insert: String,
    pub keep_open: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PopupState {
    pub active: bool,
    pub trigger_row: usize,
    pub trigger_col: usize,
    pub query: String,
    pub selected: usize,
    pub scroll: usize,
}

#[derive(Debug, Clone)]
pub struct ComposerState {
    pub lines: Vec<String>,
    pub row: usize,
    pub col: usize,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    /// What was being written before ↑ recalled an older prompt.
    pub history_draft: String,
    pub file_popup: PopupState,
    pub cmd_popup: PopupState,
    pub images: Vec<ImageAttachment>,
    pub next_image_id: usize,
    pub image_offset: usize,
    pub media: Vec<MediaAttachment>,
    pub next_media_id: usize,
    pub vim: VimState,
}

impl Default for ComposerState {
    fn default() -> Self {
        Self {
            lines: vec![String::new()],
            row: 0,
            col: 0,
            history: Vec::new(),
            history_idx: None,
            history_draft: String::new(),
            file_popup: PopupState::default(),
            cmd_popup: PopupState::default(),
            images: Vec::new(),
            next_image_id: 1,
            image_offset: 0,
            media: Vec::new(),
            next_media_id: 1,
            vim: VimState::default(),
        }
    }
}

impl ComposerState {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn has_text(&self) -> bool {
        !(self.lines.len() == 1 && self.lines[0].is_empty())
    }

    pub fn is_empty(&self) -> bool {
        !self.has_text() && self.images.is_empty() && self.media.is_empty()
    }

    pub fn clear(&mut self) {
        self.lines = vec![String::new()];
        self.row = 0;
        self.col = 0;
        self.history_idx = None;
        self.history_draft.clear();
        self.file_popup.active = false;
        self.cmd_popup.active = false;
        self.images.clear();
        self.image_offset = 0;
        self.media.clear();
        self.vim.on_clear();
    }

    pub fn set_text(&mut self, text: &str) {
        self.lines = text.split('\n').map(str::to_string).collect();
        self.row = 0;
        self.col = self.lines[0].chars().count();
    }

    pub fn insert_char(&mut self, ch: char) {
        let line = &mut self.lines[self.row];
        let byte_idx = char_to_byte_idx(line, self.col);
        line.insert(byte_idx, ch);
        self.col += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        // Many terminals paste a line break as `\r`
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        for (i, part) in s.split('\n').enumerate() {
            if i > 0 {
                self.insert_newline();
            }
            let line = &mut self.lines[self.row];
            let at = char_to_byte_idx(line, self.col);
            line.insert_str(at, part);
            self.col += part.chars().count();
        }
    }

    pub fn insert_newline(&mut self) {
        let line = &mut self.lines[self.row];
        let byte_idx = char_to_byte_idx(line, self.col);
        let tail = line.split_off(byte_idx);
        self.row += 1;
        self.lines.insert(self.row, tail);
        self.col = 0;
    }

    /// Characters such as 👍🏽 and é can be several chars. The cursor skips them as one.
    fn char_before(&self) -> usize {
        let line = &self.lines[self.row];
        let before = &line[..char_to_byte_idx(line, self.col)];
        let last = before.graphemes(true).next_back();
        last.map_or(0, |g| g.chars().count())
    }

    fn char_after(&self) -> usize {
        let line = &self.lines[self.row];
        let after = &line[char_to_byte_idx(line, self.col)..];
        let first = after.graphemes(true).next();
        first.map_or(0, |g| g.chars().count())
    }

    pub fn backspace(&mut self) {
        if self.col > 0 {
            let from = self.col - self.char_before();
            let line = &mut self.lines[self.row];
            let start = char_to_byte_idx(line, from);
            let end = char_to_byte_idx(line, self.col);
            line.replace_range(start..end, "");
            self.col = from;
        } else if self.row > 0 {
            let tail = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
            self.lines[self.row].push_str(&tail);
        }
    }

    pub fn delete(&mut self) {
        let after = self.char_after();
        if after > 0 {
            let line = &mut self.lines[self.row];
            let start = char_to_byte_idx(line, self.col);
            let end = char_to_byte_idx(line, self.col + after);
            line.replace_range(start..end, "");
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
    }

    pub fn delete_word_before_cursor(&mut self) {
        if self.col == 0 {
            if self.row > 0 {
                self.backspace();
            }
            return;
        }
        let line = &mut self.lines[self.row];
        let chars: Vec<char> = line.chars().collect();
        let mut new_col = self.col.min(chars.len());
        while new_col > 0 && chars[new_col - 1].is_whitespace() {
            new_col -= 1;
        }
        while new_col > 0 && !chars[new_col - 1].is_whitespace() {
            new_col -= 1;
        }
        let start = char_to_byte_idx(line, new_col);
        let end = char_to_byte_idx(line, self.col);
        line.replace_range(start..end, "");
        self.col = new_col;
    }

    pub fn move_left(&mut self) {
        if self.col > 0 {
            self.col -= self.char_before();
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
        }
    }

    pub fn move_right(&mut self) {
        let after = self.char_after();
        if after > 0 {
            self.col += after;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn current_word_after_trigger(
        &self,
        trigger_row: usize,
        trigger_col: usize,
    ) -> Option<String> {
        if self.row != trigger_row || self.col <= trigger_col {
            return None;
        }
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        chars.get(trigger_col)?;
        let slice: String = chars[trigger_col + 1..self.col.min(chars.len())]
            .iter()
            .collect();
        if slice.contains(char::is_whitespace) {
            None
        } else {
            Some(slice)
        }
    }

    pub fn replace_trigger_span(
        &mut self,
        trigger_row: usize,
        trigger_col: usize,
        replacement: &str,
    ) {
        if trigger_row >= self.lines.len() {
            return;
        }
        let line = &mut self.lines[trigger_row];
        let start_b = char_to_byte_idx(line, trigger_col);
        let end_b = char_to_byte_idx(line, self.col.min(line.chars().count()));
        line.replace_range(start_b..end_b, replacement);
        self.row = trigger_row;
        self.col = trigger_col + replacement.chars().count();
    }
}

/// A folder with `~` for the home folder, cut at the front if it is too long.
pub fn display_path(path: &str, max_chars: usize) -> String {
    let path = std::path::Path::new(path);
    let raw = match dirs::home_dir().and_then(|h| path.strip_prefix(h).ok().map(|r| r.to_owned())) {
        Some(rel) if rel.as_os_str().is_empty() => "~".to_string(),
        Some(rel) => format!("~{}{}", std::path::MAIN_SEPARATOR, rel.display()),
        None => path.display().to_string(),
    };
    let count = raw.chars().count();
    if count <= max_chars || max_chars < 6 {
        return raw;
    }
    let tail: String = raw.chars().skip(count - (max_chars - 1)).collect();
    format!("…{tail}")
}

/// One line of at most this width. What is cut off is shown as `…`.
pub fn fit(text: &str, width: usize) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.width() <= width {
        return text;
    }
    let mut out = String::new();
    let mut used = 1;
    for g in text.graphemes(true) {
        used += g.width();
        if used > width {
            break;
        }
        out.push_str(g);
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Break a line into parts that fit the width, at spaces where possible, returning whether
/// a single space was dropped before each continuation part.
pub fn wrap_line_with_joins(line: &str, width: usize) -> Vec<(String, bool)> {
    let width = width.max(8);
    let line = expand_tabs(line);
    let mut out = Vec::new();
    // Start of the part, whether a space was dropped before it, its width so far, and last good break
    let (mut start, mut dropped_space, mut used, mut space) = (0, false, 0, None);
    for (i, g) in line.grapheme_indices(true) {
        let w = g.width();
        if used + w > width && i > start {
            let at = space.unwrap_or(i);
            out.push((line[start..at].to_string(), dropped_space));
            dropped_space = line[at..].starts_with(' ');
            start = at + usize::from(dropped_space);
            space = None;
            if start > i {
                used = 0; // the space itself was too much
                continue;
            }
            used = line[start..i].width();
        }
        if g == " " && used > width / 2 {
            space = Some(i);
        }
        used += w;
    }
    out.push((line[start..].to_string(), dropped_space));
    out
}

/// Break a line into parts that fit the width, at spaces where possible.
pub fn wrap_line(line: &str, width: usize) -> Vec<String> {
    wrap_line_with_joins(line, width)
        .into_iter()
        .map(|(part, _)| part)
        .collect()
}

/// Break a line of code into parts that fill the width.
pub fn wrap_code(line: &str, width: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for g in expand_tabs(line).graphemes(true) {
        if used + g.width() > width.max(2) {
            out.push(String::new());
            used = 0;
        }
        out.last_mut().unwrap().push_str(g);
        used += g.width();
    }
    out
}

/// Tabs as spaces. Terminals do not draw them inside a window.
pub fn expand_tabs(line: &str) -> std::borrow::Cow<'_, str> {
    if line.contains('\t') {
        line.replace('\t', "    ").into()
    } else {
        line.into()
    }
}

pub const MAX_SHELL_CONTEXT_CHARS: usize = 16_000;

pub fn cap_shell_context(text: String) -> String {
    let count = text.chars().count();
    if count <= MAX_SHELL_CONTEXT_CHARS {
        return text;
    }
    const PREFIX: &str = "[earlier shell output truncated]\n";
    let keep = MAX_SHELL_CONTEXT_CHARS.saturating_sub(PREFIX.chars().count());
    let tail: String = text.chars().skip(count.saturating_sub(keep)).collect();
    format!("{PREFIX}{tail}")
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(idx, _)| idx)
}

#[derive(Debug, Clone)]
pub struct SlashCommandItem {
    pub name: String,
    pub description: String,
    pub is_local: bool,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub expires_at: Instant,
}

/// An attached image, ready to be drawn.
#[derive(Clone)]
pub enum PreviewImage {
    Png(String),
    Pixels(Vec<Vec<(u8, u8, u8)>>),
}

pub struct AppState {
    pub config: Config,
    pub palette: ThemePalette,
    pub cwd: String,
    pub should_quit: bool,

    // Session metadata
    pub agent_name: String,
    pub session_id: Option<String>,
    pub session_title: String,
    pub models: Vec<ModelInfo>,
    pub current_model_id: Option<String>,
    pub modes: Vec<ModeInfo>,
    pub current_mode_id: Option<String>,
    pub config_options: Vec<ConfigOption>,
    pub available_commands: Vec<AvailableCommand>,

    // Token / context / velocity telemetry
    pub context_used: u64,
    pub context_size: u64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cached_read_tokens: u64,
    pub total_cached_write_tokens: u64,
    pub total_thought_tokens: u64,
    pub total_tokens: u64,

    // Conversation & tools
    pub turns: Vec<Turn>,
    pub tool_calls: Vec<ToolCallRecord>,
    pub tool_index: HashMap<String, usize>,
    pub changed_files: Vec<ChangedFileRecord>,
    pub prompt_count: usize,

    // Rendered cache
    pub transcript: Transcript,
    pub render_dirty: bool,

    // Navigation & layout
    pub focus: Focus,
    pub sidebar_open: bool,
    pub conv_scroll: usize,
    pub conv_max_scroll: usize,
    pub conv_follow_tail: bool,
    pub sidebar_selected: usize,
    pub sidebar_scroll: usize,
    pub diff_inspector_open: bool,
    pub diff_mode: DiffMode,
    pub diff_selected_file: usize,
    pub diff_scroll: usize,
    pub diff_max_scroll: usize,
    pub diff_style: DiffStyle,
    pub diff_filter: String,
    pub diff_filter_editing: bool,
    pub turn_diffs: Vec<TurnDiffGroup>,
    pub diff_selected_turn: usize,
    pub diff_commits: Vec<GitCommitEntry>,
    pub diff_selected_commit: usize,
    pub diff_commits_loading: bool,
    pub diff_git_files: Vec<ChangedFileRecord>,
    pub diff_git_loading: bool,
    pub diff_comments: Vec<DiffComment>,
    pub diff_comment_editing: bool,
    pub diff_comment_draft: String,
    pub diff_comment_target: Option<(String, String, String)>,
    pub permission_amending: bool,
    pub permission_amend_text: String,

    // Composer & modals
    pub composer: ComposerState,
    pub modal: ActiveModal,
    pub session_list: Vec<SessionSummary>,
    pub session_query: String,
    /// Vim mode: keys move in the list instead of filtering it.
    pub session_view: bool,
    /// Conversations chosen for deleting several at once.
    pub session_marks: Vec<String>,
    pub delete_request: Option<DeleteRequest>,
    /// Deleted in this run. agy may still list them.
    pub deleted_sessions: std::collections::HashSet<String>,
    /// Buttons of the session list and the delete dialog, with the key each one stands for.
    pub key_buttons: Vec<(Rect, KeyEvent)>,
    pub request_guard: Guard,
    pub request_scroll: usize,
    /// Lines of a request that fit on screen.
    pub request_page: usize,
    /// Open again when the request is answered.
    pub modal_behind: ActiveModal,
    pub panel: Option<Panel>,
    pub tools: ToolState,
    /// The next key becomes the shortcut of this action.
    pub key_capture: Option<String>,
    pub git_branch: Option<String>,
    branch_checked: Option<Instant>,
    pub favorites: Vec<String>,
    /// Favorites are protected from deleting, so without the list nothing is deleted.
    pub favorites_error: Option<String>,
    pub favorites_path: Option<std::path::PathBuf>,
    pub session_modal_rect: Option<Rect>,
    pub session_rows_rect: Option<Rect>,
    /// The "Jump to bottom" button, while the chat is scrolled up.
    pub jump_rect: Option<Rect>,
    /// Clickable copy badges on visible code block headers `(block_index, rect)`.
    pub code_copy_rects: Vec<(usize, Rect)>,
    /// Clickable markdown hyperlinks visible in the conversation `(url, rect)`.
    pub link_rects: Vec<(String, Rect)>,
    /// URL of the link currently hovered by the mouse pointer, if any.
    pub hovered_link: Option<String>,
    pub session_selected: usize,
    pub session_scroll: usize,
    pub model_families: Vec<ModelFamily>,
    pub model_picker_family: usize,
    pub model_picker_variants: Vec<usize>,
    pub model_picker_scroll: usize,
    pub model_picker_query: String,
    pub model_picker_focus: ModelPickerFocus,
    pub orch_config: OrchestratorConfig,
    pub orch_cleared_planner: bool,
    pub orch_cleared_executor: bool,
    pub orch_settings_path: Option<std::path::PathBuf>,
    pub picker_selected: usize,
    pub pending_permission: Option<PermissionRequest>,
    pub workspace_files: Vec<String>,
    files_read_at: Option<Instant>,
    pub streaming: bool,
    /// Prompts sent but not answered yet (a second one can be sent while agy works).
    pub prompts_in_flight: usize,
    pub working_since: Option<Instant>,
    /// An interrupt was sent and agy has not confirmed it yet.
    pub cancelling: bool,
    /// Vim mode: first of the two Esc presses that interrupt agy.
    pub esc_armed_at: Option<Instant>,
    pub last_error: Option<String>,
    /// Unseen error from the most recent finished turn (cleared on next keypress or prompt).
    pub unseen_turn_error: Option<String>,
    /// Clean plain-text preview from the most recent completed turn for OSC 7501.
    pub last_done_preview: Option<String>,
    pub remote_control_active: bool,
    pub remote_control_persistent: Option<bool>,
    pub remote_control_name: Option<String>,
    pub remote_control_gen: u64,
    pub toast: Option<Toast>,
    pub spinner_tick: usize,

    // Visualizer
    pub speed: Speed,

    // Mouse text selection & pane bounds
    pub selection: Option<TextSelection>,
    /// What was drawn last.
    pub screen: Buffer,
    /// Of rows in the chat, the prompt and the diff: where the text starts, and how it goes on
    /// from the row above.
    pub copy_rows: HashMap<u16, (u16, Join)>,
    /// Parts of the chat pane where the mouse selects text by itself.
    pub copy_panes: Vec<Rect>,
    pub main_pane_rect: Rect,
    pub sidebar_rect: Option<Rect>,
    pub composer_rect: Rect,
    pub last_copied_text: Option<String>,

    // Sidebar inspector, inline image controls, & agy modals
    pub is_demo: bool,
    pub ui_tx: Option<tokio::sync::mpsc::UnboundedSender<UiAsyncEvent>>,
    pub sidebar_tab: SidebarTab,
    /// Upper sidebar panel: Thinking / Tools / Files (Alt+1).
    pub show_inspector: bool,
    /// Lower sidebar panel: Live Activity (Alt+2).
    pub show_activity: bool,
    pub thinking_scroll: usize,
    pub thinking_max_scroll: usize,
    /// Wrapped thinking of each message, and what it was made from.
    pub thinking_rows: HashMap<usize, (u64, Vec<String>)>,
    pub diff_rows: DiffRows,
    pub thinking_follow_tail: bool,
    pub sidebar_tab_rects: Vec<(SidebarTab, Rect)>,
    pub sidebar_file_rects: Vec<(usize, Rect)>,
    pub sidebar_diff_hint_rect: Option<Rect>,
    pub sidebar_tool_rects: Vec<(usize, Rect)>,
    pub activity_tab: ActivityTab,
    pub activity_tab_rects: Vec<(ActivityTab, Rect)>,
    pub tracked_agents: Vec<TrackedAgent>,
    pub orchestrator_phase: OrchestratorPhase,
    pub image_remove_rects: Vec<(usize, Rect)>,
    pub image_preview_rects: Vec<(usize, Rect)>,
    pub composer_image_nav_rects: Vec<(i32, usize, Rect)>,
    pub chat_image_preview_rects: Vec<(usize, usize, Rect)>,
    pub chat_image_offsets: HashMap<usize, usize>,
    pub chat_image_nav_rects: Vec<(usize, i32, usize, Rect)>,
    pub image_preview_idx: usize,
    pub preview_chat_image: Option<(usize, usize)>,
    pub draft_images_dir: Option<std::path::PathBuf>,
    pub session_images_dir: Option<std::path::PathBuf>,
    pub cached_session_images: HashMap<usize, Vec<ImageAttachment>>,
    /// The enlarged image, with its number and size in cells.
    pub preview_cache: Option<(usize, Rect, PreviewImage)>,
    pub overflow_thumb_cache: HashMap<(usize, usize), String>,
    pub usage_data: Option<UsageData>,
    pub usage_loading: bool,
    pub usage_refresh_queued: bool,
    pub usage_post_turn_refresh_at: Option<Instant>,
    pub usage_failed_at: Option<Instant>,
    pub usage_failures: u32,
    pub usage_cache_path: Option<std::path::PathBuf>,
    pub usage_scroll: usize,
    pub usage_max_scroll: usize,
    /// Of the agy that is running. It knows the quota.
    pub agy_server: Option<Arc<AgyApi>>,
    pub usage_error: Option<String>,
    pub agy_settings: AgySettings,
    pub settings_schema_path: Option<std::path::PathBuf>,
    pub job: Option<Job>,
    pub confirm: Option<Confirm>,
    pub question: Option<QuestionState>,
    pub question_row_rects: Vec<(usize, Rect)>,
    /// Requests from agy that arrived while another one was on screen.
    pub waiting_requests: std::collections::VecDeque<AgentRequest>,
    pub btw: Option<Btw>,
    pub finished_btw: Option<String>,
    /// Prompts held until agy is done (agy's `queuedMessages` setting).
    pub queued: Vec<Prompt>,
    /// Prompts agy is currently working on, in submission order.
    pub in_flight_prompts: VecDeque<Prompt>,
    /// Accumulated thinking duration (ms) before the active thinking burst.
    pub thinking_base_ms: u64,
    /// Whether the next thinking burst needs a paragraph break after non-thinking activity.
    pub thinking_needs_sep: bool,
    /// The user's model, while one message runs on another.
    pub model_back: Option<String>,
    /// `--model`, for new conversations too.
    pub start_model: Option<String>,
    /// Conversations that were on screen. agy may still have them open.
    pub opened_sessions: HashSet<String>,
    /// Requests from a conversation the user has left. Nobody can answer them.
    pub stale_requests: Vec<AgentRequest>,
    pub quit_armed_at: Option<Instant>,
    /// `!commands` that run, and the last ones that are done.
    pub shells: Vec<ShellTask>,
    pub next_shell_id: u64,
    /// Folder for `!commands`. `!cd` changes it.
    pub shell_cwd: String,
    pub shell_previous_cwd: Option<String>,
    /// Output of `!commands`, added to the next prompt.
    pub shell_context: String,
    pub activity: super::activity::Activity,
    /// The "Tab" chip at the right edge.
    pub tab_chip_rect: Option<Rect>,
    pub status_script: super::status_script::Script,
    pub title_script: super::status_script::Script,
    pub extra_dirs: Vec<String>,
    /// Mode given on the command line.
    pub start_mode: Option<String>,
    /// Background startup (`agy` spawn + initialize + session open) is still in progress.
    pub connecting: bool,
    /// agy stopped. Holds the reason.
    pub agent_lost: Option<String>,
    /// Whether the terminal window has focus, if the terminal tells.
    pub focused: Option<bool>,
    /// Desktop / terminal notification to deliver.
    pub notify: Option<Notification>,
    pub help_scroll: usize,
    /// Rows of the open `/command` or `@file` popup, for mouse clicks.
    pub popup_rows_rect: Option<Rect>,
    /// A popup row was clicked and should be accepted as if Enter was pressed.
    pub clicked_key: Option<KeyEvent>,
    pub info_modal_title: String,
    pub info_modal_lines: Vec<String>,
    pub info_modal_scroll: usize,
    /// Lines of the open info dialog after wrapping.
    pub info_modal_rows: usize,
    pub kitty_graphics: bool,
    pub kitty_placements: Vec<KittyImagePlacement>,
    pub last_model_path: Option<std::path::PathBuf>,
    pub usage_fetched_at: Option<Instant>,
    pub preview_modal_rect: Option<Rect>,
    pub preview_remove_rect: Option<Rect>,
    pub preview_close_rect: Option<Rect>,
    pub preview_prev_rects: Vec<Rect>,
    pub preview_next_rects: Vec<Rect>,
    pub preview_index_rects: Vec<(usize, Rect)>,
    pub config_save_path: Option<std::path::PathBuf>,
    /// Config as read from the file, and after command line flags were applied.
    pub config_before_flags: Option<(Config, Config)>,
    /// What the file had when it was last read or written.
    pub saved_config: Option<Config>,
    pub theme_watcher_dirty: bool,
    pub theme_picker_pane: ThemePickerPane,
    pub theme_picker_category: usize,
    pub theme_picker_item: usize,
    pub theme_picker_backup: Option<ThemeConfig>,
    pub theme_modal_rect: Option<Rect>,
    pub theme_left_rects: Vec<(usize, Rect)>,
    pub theme_right_rects: Vec<(usize, Rect)>,
    pub theme_bg_editing: bool,
    pub theme_bg_input: String,
}

impl AppState {
    pub fn new(config: Config, cwd: String) -> Self {
        let palette = ThemePalette::from_config(&config.theme);
        let sidebar_open = config.ui.sidebar_open;
        let mut show_inspector = config.ui.show_inspector;
        let mut show_activity = config.ui.show_activity;
        if sidebar_open && !show_inspector && !show_activity {
            show_inspector = true;
            show_activity = true;
        }
        let sidebar_tab = config.ui.sidebar_tab;
        let activity_tab = config.ui.activity_tab;
        let diff_style = config.ui.diff_style;

        Self {
            config,
            palette,
            cwd: cwd.clone(),
            should_quit: false,
            agent_name: "agy".to_string(),
            session_id: None,
            session_title: "New Session".to_string(),
            models: Vec::new(),
            current_model_id: None,
            modes: Vec::new(),
            current_mode_id: None,
            config_options: Vec::new(),
            available_commands: Vec::new(),
            context_used: 0,
            context_size: 0,
            total_input_tokens: 0,
            total_output_tokens: 0,
            total_cached_read_tokens: 0,
            total_cached_write_tokens: 0,
            total_thought_tokens: 0,
            total_tokens: 0,
            turns: Vec::new(),
            tool_calls: Vec::new(),
            tool_index: HashMap::new(),
            changed_files: Vec::new(),
            prompt_count: 0,
            transcript: Transcript::default(),
            render_dirty: true,
            focus: Focus::Composer,
            sidebar_open,
            conv_scroll: 0,
            conv_max_scroll: 0,
            conv_follow_tail: true,
            sidebar_selected: 0,
            sidebar_scroll: 0,
            diff_inspector_open: false,
            diff_mode: DiffMode::AllChanges,
            diff_selected_file: 0,
            diff_scroll: 0,
            diff_max_scroll: 0,
            diff_style,
            diff_filter: String::new(),
            diff_filter_editing: false,
            turn_diffs: Vec::new(),
            diff_selected_turn: 0,
            diff_commits: Vec::new(),
            diff_selected_commit: 0,
            diff_commits_loading: false,
            diff_git_files: Vec::new(),
            diff_git_loading: false,
            diff_comments: Vec::new(),
            diff_comment_editing: false,
            diff_comment_draft: String::new(),
            diff_comment_target: None,
            permission_amending: false,
            permission_amend_text: String::new(),
            composer: ComposerState::default(),
            modal: ActiveModal::None,
            session_list: Vec::new(),
            session_query: String::new(),
            session_view: false,
            session_marks: Vec::new(),
            delete_request: None,
            deleted_sessions: std::collections::HashSet::new(),
            key_buttons: Vec::new(),
            request_guard: Guard::default(),
            request_scroll: 0,
            request_page: 0,
            modal_behind: ActiveModal::None,
            panel: None,
            tools: ToolState::default(),
            key_capture: None,
            git_branch: None,
            branch_checked: None,
            favorites: Vec::new(),
            favorites_error: None,
            favorites_path: favorites_path(),
            session_modal_rect: None,
            session_rows_rect: None,
            jump_rect: None,
            code_copy_rects: Vec::new(),
            link_rects: Vec::new(),
            hovered_link: None,
            session_selected: 0,
            session_scroll: 0,
            model_families: Vec::new(),
            model_picker_family: 0,
            model_picker_variants: Vec::new(),
            model_picker_scroll: 0,
            model_picker_query: String::new(),
            model_picker_focus: ModelPickerFocus::List,
            orch_config: OrchestratorConfig::default(),
            orch_cleared_planner: false,
            orch_cleared_executor: false,
            orch_settings_path: agy_settings_path(),
            picker_selected: 0,
            pending_permission: None,
            workspace_files: Vec::new(),
            files_read_at: None,
            streaming: false,
            prompts_in_flight: 0,
            working_since: None,
            cancelling: false,
            esc_armed_at: None,
            last_error: None,
            unseen_turn_error: None,
            last_done_preview: None,
            remote_control_active: false,
            remote_control_persistent: None,
            remote_control_name: None,
            remote_control_gen: 0,
            toast: None,
            spinner_tick: 0,
            speed: Speed::default(),
            selection: None,
            screen: Buffer::default(),
            copy_rows: HashMap::new(),
            copy_panes: Vec::new(),
            main_pane_rect: Rect::default(),
            sidebar_rect: None,
            composer_rect: Rect::default(),
            last_copied_text: None,
            is_demo: false,
            ui_tx: None,
            sidebar_tab,
            show_inspector,
            show_activity,
            thinking_scroll: 0,
            thinking_max_scroll: 0,
            thinking_rows: HashMap::new(),
            diff_rows: DiffRows::default(),
            thinking_follow_tail: true,
            sidebar_tab_rects: Vec::new(),
            sidebar_file_rects: Vec::new(),
            sidebar_diff_hint_rect: None,
            sidebar_tool_rects: Vec::new(),
            activity_tab,
            activity_tab_rects: Vec::new(),
            tracked_agents: Vec::new(),
            orchestrator_phase: OrchestratorPhase::Idle,
            image_remove_rects: Vec::new(),
            image_preview_rects: Vec::new(),
            composer_image_nav_rects: Vec::new(),
            chat_image_preview_rects: Vec::new(),
            chat_image_offsets: HashMap::new(),
            chat_image_nav_rects: Vec::new(),
            image_preview_idx: 0,
            preview_chat_image: None,
            draft_images_dir: None,
            session_images_dir: None,
            cached_session_images: HashMap::new(),
            preview_cache: None,
            overflow_thumb_cache: HashMap::new(),
            usage_data: None,
            usage_loading: false,
            usage_refresh_queued: false,
            usage_post_turn_refresh_at: None,
            usage_failed_at: None,
            usage_failures: 0,
            usage_cache_path: usage_cache_path(),
            usage_scroll: 0,
            usage_max_scroll: 0,
            agy_server: None,
            usage_error: None,
            agy_settings: AgySettings::load(
                agy_settings_path().as_deref(),
                schema_cache_path().as_deref(),
            ),
            settings_schema_path: schema_cache_path(),
            job: None,
            confirm: None,
            question: None,
            question_row_rects: Vec::new(),
            waiting_requests: std::collections::VecDeque::new(),
            btw: None,
            finished_btw: None,
            queued: Vec::new(),
            in_flight_prompts: VecDeque::new(),
            thinking_base_ms: 0,
            thinking_needs_sep: false,
            model_back: None,
            start_model: None,
            opened_sessions: HashSet::new(),
            stale_requests: Vec::new(),
            quit_armed_at: None,
            shells: Vec::new(),
            next_shell_id: 0,
            shell_cwd: cwd,
            shell_previous_cwd: None,
            shell_context: String::new(),
            activity: Default::default(),
            tab_chip_rect: None,
            status_script: Default::default(),
            title_script: Default::default(),
            extra_dirs: Vec::new(),
            start_mode: None,
            connecting: false,
            agent_lost: None,
            focused: None,
            notify: None,
            help_scroll: 0,
            popup_rows_rect: None,
            clicked_key: None,
            info_modal_title: String::new(),
            info_modal_lines: Vec::new(),
            info_modal_scroll: 0,
            info_modal_rows: 0,
            kitty_graphics: false,
            kitty_placements: Vec::new(),
            last_model_path: xagy_last_model_path(),
            usage_fetched_at: None,
            preview_modal_rect: None,
            preview_remove_rect: None,
            preview_close_rect: None,
            preview_prev_rects: Vec::new(),
            preview_next_rects: Vec::new(),
            preview_index_rects: Vec::new(),
            config_save_path: Some(Config::config_path()),
            config_before_flags: None,
            saved_config: None,
            theme_watcher_dirty: false,
            theme_picker_pane: ThemePickerPane::Left,
            theme_picker_category: 0,
            theme_picker_item: 0,
            theme_picker_backup: None,
            theme_modal_rect: None,
            theme_left_rects: Vec::new(),
            theme_right_rects: Vec::new(),
            theme_bg_editing: false,
            theme_bg_input: String::new(),
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        let message = msg.into();
        // Enough time to read it
        let seconds = (message.chars().count() as u64 / 15).clamp(3, 8);
        self.toast = Some(Toast {
            message,
            expires_at: Instant::now() + std::time::Duration::from_secs(seconds),
        });
    }

    /// Do something in the background, and then change the state with what it returns.
    pub fn spawn<F>(&self, work: impl Future<Output = Option<F>> + Send + 'static)
    where
        F: FnOnce(&mut Self) + Send + 'static,
    {
        if let Some(tx) = self.ui_tx.clone() {
            tokio::spawn(async move {
                if let Some(change) = work.await {
                    let _ = tx.send(UiAsyncEvent::Update(Update(Box::new(change))));
                }
            });
        }
    }

    /// Show last saved quota immediately at startup while live quota loads.
    pub fn load_cached_usage(&mut self) {
        if self.usage_data.is_none()
            && let Some(data) = load_cached_usage(self.usage_cache_path.as_deref())
        {
            self.usage_data = Some(data);
        }
    }

    /// True when the user can see live quota in the modal or status line.
    pub fn wants_live_usage(&self) -> bool {
        self.modal == ActiveModal::UsageModal
            || self
                .config
                .ui
                .status_line
                .iter()
                .any(|s| s == "quota" || s == "reset")
            || self.agy_settings.list_has("usageIndicators", "quota")
            || self.agy_settings.list_has("usageIndicators", "reset")
    }

    pub fn usage_retry_backoff(&self) -> Duration {
        if self.usage_failures == 0 {
            Duration::ZERO
        } else {
            Duration::from_secs((15u64 << (self.usage_failures - 1).min(5)).min(300))
        }
    }

    pub fn usage_refresh_interval(&self) -> Option<Duration> {
        if self.is_demo || self.connecting || self.agent_lost.is_some() {
            return None;
        }
        if self.modal == ActiveModal::UsageModal {
            Some(Duration::from_secs(15))
        } else if self
            .config
            .ui
            .status_line
            .iter()
            .any(|s| s == "quota" || s == "reset")
            || self.agy_settings.list_has("usageIndicators", "quota")
            || self.agy_settings.list_has("usageIndicators", "reset")
        {
            Some(Duration::from_secs(if self.streaming { 20 } else { 30 }))
        } else {
            None
        }
    }

    pub fn next_usage_refresh_delay(&self, interval: Duration) -> Duration {
        if let Some(failed_at) = self.usage_failed_at {
            self.usage_retry_backoff()
                .saturating_sub(failed_at.elapsed())
        } else {
            match self.usage_fetched_at {
                Some(ts) => interval.saturating_sub(ts.elapsed()),
                None => Duration::ZERO,
            }
        }
    }

    /// Get the quota in the background, unless it is newer than this.
    pub fn refresh_usage(&mut self, seconds: u64) {
        self.refresh_usage_with_force(seconds, seconds == 0);
    }

    pub fn refresh_usage_with_force(&mut self, seconds: u64, force: bool) {
        if force {
            self.usage_failed_at = None;
            self.usage_failures = 0;
        }
        let recent = |t: Instant| t.elapsed() < Duration::from_secs(seconds);
        if self.is_demo {
            if !self.usage_fetched_at.is_some_and(recent) {
                self.usage_data = Some(mock_usage_data());
                self.usage_fetched_at = Some(Instant::now());
            }
            return;
        }
        if self.connecting {
            self.usage_loading = true;
            return;
        }
        if self.usage_loading {
            if seconds == 0 {
                self.usage_refresh_queued = true;
            }
            return;
        }
        if self.usage_fetched_at.is_some_and(recent) {
            return;
        }
        if let Some(tx) = self.ui_tx.clone() {
            self.usage_loading = true;
            self.usage_error = None;
            let server = self.agy_server.clone();
            tokio::spawn(async move {
                let res = fetch_agy_usage(server, force).await;
                let _ = tx.send(UiAsyncEvent::UsageLoaded(res));
            });
        }
    }

    /// Put text into the prompt, with a space before it if needed.
    pub fn insert_in_prompt(&mut self, text: &str) {
        let c = &mut self.composer;
        let before = c.lines[c.row].chars().nth(c.col.wrapping_sub(1));
        if before.is_some_and(|b| !b.is_whitespace()) {
            c.insert_char(' ');
        }
        c.insert_str(text);
        self.focus = Focus::Composer;
        if self.config.ui.vim_mode {
            self.composer.vim.mode = super::vim::VimMode::Insert;
        }
    }

    /// Read the branch again if it is shown somewhere and a few seconds have passed.
    pub fn refresh_branch(&mut self) {
        let ui = &self.config.ui;
        let used = |ids: &[String]| ids.iter().any(|i| i == "branch");
        let open = self.modal == ActiveModal::Panel;
        if !(open || used(&ui.status_line) || used(&ui.window_title))
            || self
                .branch_checked
                .is_some_and(|t| t.elapsed().as_secs() < 3)
        {
            return;
        }
        self.branch_checked = Some(Instant::now());
        if self.ui_tx.is_some() {
            let cwd = self.cwd.clone();
            self.spawn(async move {
                let check_cwd = cwd.clone();
                let branch = tokio::task::spawn_blocking(move || {
                    super::status::git_branch(std::path::Path::new(&check_cwd))
                })
                .await
                .ok()
                .flatten();
                Some(move |app: &mut AppState| {
                    if app.cwd == cwd {
                        app.git_branch = branch;
                    }
                })
            });
        } else {
            self.git_branch = super::status::git_branch(std::path::Path::new(&self.cwd));
        }
    }

    /// A `!command` has ended.
    pub fn shell_done(&mut self, done_id: u64, done: ShellResult) {
        let mut text = done.output;
        if self.shells.iter().any(|t| t.id == done_id && t.stopped) {
            text = format!("{text}\n(stopped)").trim_start().to_string();
        }
        let mut shown = false;
        for turn in self.turns.iter_mut().rev() {
            if let Turn::Shell {
                id,
                command,
                cwd,
                moved_to,
                output,
                ok,
            } = turn
                && *id == done_id
            {
                let shared = truncate_tail(&text, 8000);
                self.shell_context.push_str(&format!(
                    "I ran `{command}` in {cwd}. Output:\n```\n{shared}\n```\n\n"
                ));
                self.shell_context = cap_shell_context(std::mem::take(&mut self.shell_context));
                // Unless another command has moved on since
                if let Some(now) = done.cwd.filter(|n| n != cwd && *cwd == self.shell_cwd) {
                    self.shell_previous_cwd = Some(cwd.clone());
                    self.shell_cwd.clone_from(&now);
                    *moved_to = Some(now);
                }
                *output = Some(std::mem::take(&mut text));
                *ok = done.ok;
                shown = true;
                break;
            }
        }
        if !shown && let Some(task) = self.shells.iter().find(|t| t.id == done_id) {
            // Started in a conversation that is no longer on screen
            let how = if done.ok { "Done" } else { "Failed" };
            let note = format!(
                "{how}: {} · /tasks shows the output",
                fit(&task.command, 30)
            );
            self.set_toast(note);
        }
        super::tools::tasks::finished(self, done_id, done.ok);
        self.render_dirty = true;
    }

    /// agy waits for an answer from the user.
    pub fn needs_answer(&self) -> bool {
        self.pending_permission.is_some() || self.question.is_some()
    }

    /// Commands that run now: the user's and agy's.
    pub fn running_tasks(&self) -> usize {
        self.shells.iter().filter(|t| t.took.is_none()).count()
            + self
                .tool_calls
                .iter()
                .filter(|t| t.status == ToolStatus::InProgress)
                .count()
    }

    /// The conversation has messages, not only `!commands` and notes from xagy.
    pub fn has_chat(&self) -> bool {
        self.turns
            .iter()
            .any(|t| matches!(t, Turn::User { .. } | Turn::Assistant { .. }))
    }

    /// The folder agy works in has changed.
    pub fn set_workspace(&mut self, cwd: String) {
        if self.cwd != cwd {
            self.cwd.clone_from(&cwd);
            self.workspace_files.clear();
            self.branch_checked = None;
            self.index_files();
        }
        if self.shell_cwd != cwd {
            self.shell_previous_cwd = Some(std::mem::replace(&mut self.shell_cwd, cwd));
        }
    }

    /// Find the files for the `@` menu in the background.
    pub fn index_files(&mut self) {
        self.files_read_at = Some(Instant::now());
        if let Some(tx) = self.ui_tx.clone() {
            let cwd = self.cwd.clone();
            tokio::task::spawn_blocking(move || {
                let files = index_workspace_files(std::path::Path::new(&cwd), 8000);
                let _ = tx.send(UiAsyncEvent::FilesIndexed { cwd, files });
            });
        }
    }

    /// The `@` menu opens: look for new files, but not for each `@`.
    pub fn refresh_files(&mut self) {
        let old = |t: Instant| t.elapsed() > std::time::Duration::from_secs(5);
        if self.files_read_at.is_none_or(old) {
            self.index_files();
        }
    }

    /// The prompt holds a `!command`.
    pub fn typing_shell_command(&self) -> bool {
        self.composer
            .lines
            .iter()
            .find(|l| !l.trim().is_empty())
            .is_some_and(|l| l.trim_start().starts_with('!'))
    }

    /// The end of the chat is out of view.
    pub fn scrolled_up(&self) -> bool {
        !self.conv_follow_tail
            && self.conv_scroll < self.conv_max_scroll
            && !self.diff_inspector_open
    }

    pub fn jump_to_bottom(&mut self) {
        self.conv_follow_tail = true;
        self.conv_scroll = self.conv_max_scroll;
    }

    /// Star or unstar the selected conversation. The selection follows it to its new place.
    pub fn toggle_selected_favorite(&mut self) {
        let Some(id) = self
            .filtered_sessions()
            .get(self.session_selected)
            .map(|s| s.session_id.clone())
        else {
            return;
        };
        if let Some(path) = &self.favorites_path {
            match toggle_favorite(path, &id) {
                Ok(list) => self.favorites = list,
                Err(e) => {
                    self.set_toast(format!("Favorite not saved: {e}"));
                    return;
                }
            }
        } else if self.favorites.contains(&id) {
            self.favorites.retain(|f| *f != id);
        } else {
            self.favorites.push(id.clone());
        }
        self.session_selected = self
            .filtered_sessions()
            .iter()
            .position(|s| s.session_id == id)
            .unwrap_or(0);
    }

    pub fn ask(&mut self, confirm: Confirm) {
        self.confirm = Some(confirm);
        self.show_modal(ActiveModal::Confirm);
    }

    pub fn ask_to_sign_in(&mut self) {
        self.ask(Confirm {
            title: "You are signed out".to_string(),
            lines: vec!["agy needs you to sign in before it can answer.".to_string()],
            action: "sign in".to_string(),
            job: Some(Job::Login),
            text: None,
        });
    }

    pub fn open_info(&mut self, title: &str, lines: Vec<String>) {
        self.info_modal_title = title.to_string();
        self.info_modal_lines = lines;
        if self.info_modal_lines.is_empty() {
            self.info_modal_lines.push("Nothing to show".to_string());
        }
        self.info_modal_scroll = 0;
        self.show_modal(ActiveModal::InfoModal);
    }

    /// Show the latest side question, or update it if it is already open.
    pub fn show_btw(&mut self) {
        let Some(b) = &self.btw else { return };
        let mut lines = vec![format!("› {}", b.question), String::new()];
        lines.extend(b.answer.lines().map(str::to_string));
        if !b.done {
            lines.push("Thinking…".to_string());
        }
        let scroll = self.info_modal_scroll;
        let open = self.modal == ActiveModal::InfoModal && self.info_modal_title == BTW_TITLE;
        self.open_info(BTW_TITLE, lines);
        if open {
            self.info_modal_scroll = scroll;
        }
    }

    fn refresh_open_btw(&mut self) {
        if self.modal == ActiveModal::InfoModal && self.info_modal_title == BTW_TITLE {
            self.show_btw();
        }
    }

    /// Show a dialog, but never in front of a request from agy.
    pub fn show_modal(&mut self, modal: ActiveModal) {
        if self.needs_answer() {
            self.modal_behind = modal;
        } else {
            self.modal = modal;
        }
    }

    /// Show a request from agy, or keep it until the one on screen is answered.
    fn receive_request(&mut self, req: AgentRequest) {
        let id = req.session_id();
        let child_agent = !id.is_empty()
            && self
                .tracked_agents
                .iter()
                .any(|a| a.conversation_id.as_deref() == Some(id));
        let known = id.is_empty()
            || self.session_id.as_deref() == Some(id)
            || self.btw.as_ref().map(|b| b.session_id.as_str()) == Some(id)
            || child_agent
            || self.session_id.is_none();
        if !known {
            self.stale_requests.push(req);
            return;
        }
        if self.needs_answer() {
            self.waiting_requests.push_back(req);
            self.sync_waiting_agents();
            return;
        }
        if self.modal == ActiveModal::ThemePicker {
            self.cancel_theme_picker();
        }
        self.key_capture = None;
        self.modal_behind = self.modal;
        let (req_kind, req_body) = match &req {
            AgentRequest::Question(q) => {
                let first = q
                    .fields
                    .first()
                    .map(|f| f.title.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&q.message);
                let extra = if q.fields.len() > 1 {
                    format!(" ({} questions)", q.fields.len())
                } else {
                    String::new()
                };
                (
                    NotificationKind::Question,
                    format!("{}{}", sanitize_line(first, 110), extra),
                )
            }
            AgentRequest::Permission(p) => {
                let (title, lines) = describe_permission(p);
                let detail = lines
                    .iter()
                    .map(|(l, _)| l.trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                let summary = if detail.is_empty() {
                    title
                } else {
                    format!("{title}: {detail}")
                };
                (NotificationKind::Permission, sanitize_line(&summary, 130))
            }
        };
        self.show_request(req);
        self.sync_waiting_agents();
        self.queue_notification(req_kind, req_body);
    }

    fn show_request(&mut self, req: AgentRequest) {
        self.request_guard.start();
        self.request_scroll = 0;
        match req {
            AgentRequest::Permission(p) => {
                self.pending_permission = Some(*p);
                self.modal = ActiveModal::PermissionPrompt;
                self.picker_selected = 0;
            }
            AgentRequest::Question(q) => {
                self.question = Some(QuestionState::new(q));
                self.modal = ActiveModal::Question;
            }
        }
    }

    /// The request on screen was answered: show the next one, or what was open before.
    pub fn request_answered(&mut self) {
        self.pending_permission = None;
        self.question = None;
        self.permission_amending = false;
        self.permission_amend_text.clear();
        self.modal = self.modal_behind;
        if let Some(next) = self.waiting_requests.pop_front() {
            self.show_request(next);
        } else {
            self.modal_behind = ActiveModal::None;
        }
        self.sync_waiting_agents();
    }

    /// agy does not wait for these answers anymore. Returns them, to tell agy so.
    pub fn drop_requests(&mut self, session: Option<&str>) -> Vec<AgentRequest> {
        let of_session = |r: &AgentRequest| session.is_none_or(|s| r.session_id() == s);
        let (mut dropped, kept): (Vec<_>, Vec<_>) =
            self.waiting_requests.drain(..).partition(of_session);
        self.waiting_requests = kept.into();
        let open = match (&self.pending_permission, &self.question) {
            (Some(p), _) => Some(AgentRequest::Permission(Box::new(p.clone()))),
            (None, Some(q)) => Some(AgentRequest::Question(q.request.clone())),
            (None, None) => None,
        };
        if let Some(open) = open.filter(of_session) {
            dropped.push(open);
            self.request_answered();
        }
        self.sync_waiting_agents();
        dropped
    }

    fn sync_waiting_agents(&mut self) {
        let waiting_for = |cid: &str| {
            self.pending_permission
                .as_ref()
                .is_some_and(|p| p.session_id == cid)
                || self
                    .question
                    .as_ref()
                    .is_some_and(|q| q.request.session_id == cid)
                || self.waiting_requests.iter().any(|r| r.session_id() == cid)
        };
        for agent in &mut self.tracked_agents {
            let Some(cid) = agent.conversation_id.as_deref() else {
                continue;
            };
            if waiting_for(cid) {
                if agent.status == AgentStatus::Running {
                    agent.status = AgentStatus::Waiting;
                }
            } else if agent.status == AgentStatus::Waiting {
                agent.status = AgentStatus::Running;
            }
        }
    }

    pub fn queue_notification(&mut self, kind: NotificationKind, body: String) {
        let cfg = &self.config.notifications;
        if cfg.mode == crate::config::NotificationMode::Off
            || self.agy_settings.values.get("notifications") == Some(&Value::Bool(false))
        {
            return;
        }
        let kind_enabled = match kind {
            NotificationKind::Done => cfg.on_done,
            NotificationKind::Reply => cfg.on_reply,
            NotificationKind::Question => cfg.on_question,
            NotificationKind::Permission => cfg.on_permission,
            NotificationKind::Error => cfg.on_error,
        };
        if !kind_enabled {
            return;
        }
        if cfg.when == crate::config::NotificationWhen::Unfocused && self.focused == Some(true) {
            return;
        }
        self.build_and_set_notification(kind, body);
    }

    /// Always queues a sample notification for `/settings` "Test notification".
    pub fn send_test_notification(&mut self) {
        self.build_and_set_notification(
            NotificationKind::Done,
            "Notifications are ready — responses and approvals will appear here.".to_string(),
        );
    }

    fn build_and_set_notification(&mut self, kind: NotificationKind, body: String) {
        let title = crate::app::notify::format_title(kind, &self.cwd, dirs::home_dir().as_deref());
        self.notify = Some(Notification {
            kind,
            title,
            body,
            session_title: self.session_title.clone(),
            workspace: self.cwd.clone(),
        });
    }

    pub fn save_current_model(&self) {
        let Some(id) = self.current_model_id.as_deref() else {
            return;
        };
        let name = self
            .models
            .iter()
            .find(|m| m.model_id == id)
            .map_or(id, |m| m.name.as_str());
        let _ = save_session_model_to(
            self.last_model_path.as_deref(),
            self.orch_settings_path.as_deref(),
            self.session_id.as_deref(),
            id,
            name,
        );
    }

    pub fn sync_draft_images(&self) {
        save_draft_images(
            self.draft_images_dir.as_deref(),
            &self.cwd,
            &self.composer.images,
        );
    }

    pub fn load_draft_images(&mut self) {
        let loaded = load_draft_images(self.draft_images_dir.as_deref(), &self.cwd);
        if !loaded.is_empty() {
            let max_id = loaded.iter().map(|i| i.id).max().unwrap_or(0);
            self.composer.next_image_id = self.composer.next_image_id.max(max_id + 1);
            self.composer.images = loaded;
        }
    }

    pub fn is_orchestrator_active(&self) -> bool {
        self.current_model_id
            .as_deref()
            .is_some_and(|id| id.to_ascii_lowercase().contains("orchestrator"))
            || self
                .current_model_label()
                .to_ascii_lowercase()
                .contains("orchestrator")
    }

    pub fn active_model_for_subagent(&self, requested: Option<&str>) -> String {
        let req = requested.map(str::trim).unwrap_or("");
        if req.is_empty() || req.eq_ignore_ascii_case("inherit") {
            if self.is_orchestrator_active() {
                let role_model = match self.orchestrator_phase {
                    OrchestratorPhase::Planning => self.orch_config.planner.display_label(),
                    OrchestratorPhase::Executing | OrchestratorPhase::Idle => {
                        self.orch_config.executor.display_label()
                    }
                };
                if let Some(m) = role_model {
                    return m;
                }
            }
            return self.current_model_label();
        }
        if let Some(found) = self
            .models
            .iter()
            .find(|m| m.model_id.eq_ignore_ascii_case(req) || m.name.eq_ignore_ascii_case(req))
        {
            return found.name.clone();
        }
        match req.to_ascii_lowercase().as_str() {
            "flash_lite" => "Flash Lite".to_string(),
            "flash" => "Flash".to_string(),
            "pro" => "Pro".to_string(),
            _ => req.to_string(),
        }
    }

    pub fn active_agent_count(&self) -> usize {
        1 + usize::from(self.btw.is_some()) + self.tracked_agents.len()
    }

    pub fn running_agent_count(&self) -> usize {
        usize::from(self.streaming)
            + usize::from(self.btw.as_ref().is_some_and(|b| !b.done))
            + self
                .tracked_agents
                .iter()
                .filter(|a| matches!(a.status, AgentStatus::Running | AgentStatus::Waiting))
                .count()
    }

    pub fn reload_agy_settings(&mut self) {
        if let Some(path) = &self.orch_settings_path {
            self.agy_settings = AgySettings::load(Some(path), self.settings_schema_path.as_deref());
        }
    }

    pub fn toggle_all_thinking(&mut self) {
        let expand = !self.config.ui.expand_thinking_by_default;
        self.config.ui.expand_thinking_by_default = expand;
        for turn in &mut self.turns {
            if let Turn::Assistant {
                thinking_expanded, ..
            } = turn
            {
                *thinking_expanded = expand;
            }
        }
        self.render_dirty = true;
        self.set_toast(if expand {
            "Thinking is shown in the chat"
        } else {
            "Thinking is collapsed"
        });
        self.save_config();
    }

    pub fn reload_theme(&mut self) {
        self.palette = ThemePalette::from_config(&self.config.theme);
        self.render_dirty = true;
    }

    /// The pane where the selection started. It does not leave it.
    pub fn selection_clamp_rect(&self, sel: &TextSelection) -> Option<Rect> {
        let panes = [
            Some(self.main_pane_rect),
            self.sidebar_rect,
            Some(self.composer_rect),
        ];
        let panes = panes.into_iter().flatten();
        self.copy_panes
            .iter()
            .copied()
            .chain(panes)
            .find(|r| r.contains((sel.anchor_x, sel.anchor_y).into()))
    }

    /// The columns of a screen row that are selected and have text.
    pub fn selected_columns(&self, sel: &TextSelection, y: u16) -> Option<(u16, u16)> {
        let pane = self
            .selection_clamp_rect(sel)
            .unwrap_or(self.screen.area)
            .intersection(self.screen.area);
        let ((sx, sy), (ex, ey)) = sel.ordered();
        if y < pane.y.max(sy) || y >= pane.bottom() || y > ey {
            return None;
        }
        let gutter = match self.copy_rows.get(&y) {
            Some(row) if self.sidebar_rect != Some(pane) => row.0,
            _ => 0,
        };
        let from = if y == sy { sx } else { 0 }.max(pane.x).max(gutter);
        // Scroll bars are no text
        let bar = match Some(pane) {
            p if p == Some(self.main_pane_rect) => 2,
            p if p == self.sidebar_rect => 1,
            _ => 0,
        };
        let to = if y == ey { ex } else { u16::MAX };
        let to = to.min(pane.right().saturating_sub(bar + 1));
        let mut filled = (from..=to).filter(|&x| !self.screen[(x, y)].symbol().trim().is_empty());
        let first = filled.next()?;
        let first = if gutter > 0 { from } else { first };
        Some((first, filled.next_back().unwrap_or(first)))
    }

    pub fn extract_selected_text(&self, sel: &TextSelection) -> String {
        let in_sidebar =
            self.sidebar_rect.is_some() && self.selection_clamp_rect(sel) == self.sidebar_rect;
        let ((_, sy), (_, ey)) = sel.ordered();
        let mut text = String::new();
        for y in sy..=ey.min(self.screen.area.bottom().saturating_sub(1)) {
            let join = match self.copy_rows.get(&y) {
                Some(row) if !in_sidebar => row.1,
                _ => Join::Newline,
            };
            if y > sy {
                text.push_str(match join {
                    Join::Newline => "\n",
                    Join::Space => " ",
                    Join::Nothing => "",
                });
            }
            let Some((mut x, last)) = self.selected_columns(sel, y) else {
                continue;
            };
            while x <= last {
                let symbol = self.screen[(x, y)].symbol();
                text.push_str(symbol);
                // Wide characters fill two columns
                x += symbol.width().max(1) as u16;
            }
        }
        text.trim_matches('\n').to_string()
    }

    /// Save what changed. Say so after other messages, since a failure is shown as one.
    pub fn save_config(&mut self) {
        let Some(path) = &self.config_save_path else {
            return;
        };
        let new = self.config_to_save();
        let before = self.saved_config.get_or_insert_with(|| {
            let start = self.config_before_flags.as_ref();
            start.map_or_else(Config::default, |(file, _)| file.clone())
        });
        match new.save_changes(before, path) {
            Ok(()) => self.saved_config = Some(new),
            Err(e) => self.set_toast(format!("Not saved: {e:#}")),
        }
    }

    /// The config without command line flags: those apply to one run only. Saving them could,
    /// for example, skip permission prompts forever.
    fn config_to_save(&self) -> Config {
        let mut out = self.config.clone();
        if let Some((file, launched)) = &self.config_before_flags {
            out.backend = file.backend.clone();
            if out.theme == launched.theme {
                out.theme = file.theme.clone();
            }
        }
        out
    }

    pub fn toggle_glass(&mut self) {
        if self.config.theme.mode == ThemeMode::Ansi {
            self.set_toast("This theme always uses the terminal's background");
            return;
        }
        self.config.theme.glass = !self.config.theme.glass;
        self.reload_theme();
        self.set_toast(if self.palette.glass {
            "Transparent background"
        } else {
            "Solid background"
        });
        self.save_config();
    }

    pub fn open_theme_picker(&mut self) {
        self.theme_picker_backup = Some(self.config.theme.clone());
        self.theme_picker_category = match self.config.theme.mode {
            ThemeMode::Dark => 0,
            ThemeMode::Watcher => match self.config.theme.watcher_source {
                WatcherSource::Matugen => 1,
                WatcherSource::Caelestia => 2,
                WatcherSource::Pywal => 3,
            },
            ThemeMode::Ansi => 4,
        };
        self.theme_bg_editing = false;
        self.theme_bg_input.clear();
        self.sync_theme_picker_item_for_category();
        self.theme_picker_pane = ThemePickerPane::Left;
        self.modal = ActiveModal::ThemePicker;
    }

    pub fn open_theme_background_picker(&mut self) {
        self.open_theme_picker();
        self.theme_picker_category = 5;
        self.sync_theme_picker_item_for_category();
        self.theme_picker_pane = ThemePickerPane::Right;
        self.preview_theme_picker_selection();
    }

    pub fn sync_theme_picker_item_for_category(&mut self) {
        let cat = ThemeCategory::ALL[self.theme_picker_category.min(ThemeCategory::ALL.len() - 1)];
        self.theme_picker_item = match cat {
            ThemeCategory::Builtin => ThemePreset::ALL
                .iter()
                .position(|&p| p == self.config.theme.preset)
                .unwrap_or(0),
            ThemeCategory::Matugen | ThemeCategory::Caelestia | ThemeCategory::Pywal => {
                if self.config.theme.glass { 0 } else { 1 }
            }
            ThemeCategory::Ansi => 0,
            ThemeCategory::Background => match self.config.theme.background_spec() {
                BackgroundSpec::Preset(p) => BackgroundPreset::ALL
                    .iter()
                    .position(|&x| x == p)
                    .unwrap_or(0),
                BackgroundSpec::CustomHex(_, _) => BackgroundPreset::ALL.len(),
            },
        };
    }

    pub fn preview_theme_picker_selection(&mut self) {
        let cat = ThemeCategory::ALL[self.theme_picker_category.min(ThemeCategory::ALL.len() - 1)];
        match cat {
            ThemeCategory::Builtin => {
                let idx = self.theme_picker_item.min(ThemePreset::ALL.len() - 1);
                self.config.theme.mode = ThemeMode::Dark;
                self.config.theme.preset = ThemePreset::ALL[idx];
            }
            ThemeCategory::Matugen | ThemeCategory::Caelestia | ThemeCategory::Pywal => {
                if let Some(src) = cat.watcher_source() {
                    if self.config.theme.watcher_source != src {
                        self.config.theme.watcher_path = None;
                    }
                    self.config.theme.mode = ThemeMode::Watcher;
                    self.config.theme.watcher_source = src;
                    self.config.theme.glass = self.theme_picker_item == 0;
                }
            }
            ThemeCategory::Ansi => {
                self.config.theme.mode = ThemeMode::Ansi;
            }
            ThemeCategory::Background => {
                if self.config.theme.mode == ThemeMode::Ansi {
                    self.config.theme.mode = ThemeMode::Dark;
                }
                self.config.theme.glass = false;
                if self.theme_picker_item < BackgroundPreset::ALL.len() {
                    self.config.theme.background = BackgroundPreset::ALL[self.theme_picker_item]
                        .slug()
                        .to_string();
                } else if let Some(spec) = parse_background_spec(&self.theme_bg_input) {
                    self.config.theme.background = spec.canonical_string();
                }
            }
        }
        self.reload_theme();
    }

    pub fn start_theme_bg_edit(&mut self) {
        self.theme_bg_editing = true;
        self.theme_bg_input = match self.config.theme.background_spec() {
            BackgroundSpec::CustomHex(_, hex) => hex,
            BackgroundSpec::Preset(_) => "#".to_string(),
        };
    }

    pub fn cycle_solid_background(&mut self, forward: bool) {
        if self.config.theme.mode == ThemeMode::Ansi {
            self.config.theme.mode = ThemeMode::Dark;
        }
        self.config.theme.glass = false;
        let next = match self.config.theme.background_spec() {
            BackgroundSpec::Preset(p) => p.step(forward),
            BackgroundSpec::CustomHex(_, _) => {
                if forward {
                    BackgroundPreset::Auto
                } else {
                    *BackgroundPreset::ALL
                        .last()
                        .unwrap_or(&BackgroundPreset::Auto)
                }
            }
        };
        self.config.theme.background = next.slug().to_string();
        self.reload_theme();
    }

    pub fn commit_theme_picker(&mut self) {
        self.preview_theme_picker_selection();
        self.theme_picker_backup = None;
        self.theme_bg_editing = false;
        self.theme_bg_input.clear();
        self.theme_watcher_dirty = true;
        self.modal = ActiveModal::None;
        let msg = if !self.config.theme.glass && self.config.theme.background != "auto" {
            format!(
                "Theme: {} · {}",
                self.config.theme.display_label(),
                self.config.theme.background_label()
            )
        } else {
            format!("Theme: {}", self.config.theme.display_label())
        };
        self.set_toast(msg);
        self.save_config();
    }

    pub fn cancel_theme_picker(&mut self) {
        self.theme_bg_editing = false;
        self.theme_bg_input.clear();
        if let Some(prev) = self.theme_picker_backup.take() {
            self.config.theme = prev;
            self.reload_theme();
        }
        self.modal = ActiveModal::None;
    }

    pub fn open_model_picker(&mut self, initial_query: &str) {
        self.model_families = group_models(&self.models);
        let active_pos =
            find_active_position(&self.model_families, self.current_model_id.as_deref());
        let active_label = active_pos.and_then(|(fi, vi)| {
            self.model_families
                .get(fi)
                .and_then(|f| f.variants.get(vi))
                .map(|v| v.label.clone())
        });

        self.model_picker_variants = self
            .model_families
            .iter()
            .enumerate()
            .map(|(fi, fam)| {
                if let Some((afi, avi)) = active_pos
                    && afi == fi
                {
                    return avi;
                }
                if let Some(ref lbl) = active_label
                    && let Some(idx) = fam.variants.iter().position(|v| &v.label == lbl)
                {
                    return idx;
                }
                fam.variants
                    .iter()
                    .position(|v| v.label.eq_ignore_ascii_case("High"))
                    .or_else(|| {
                        fam.variants
                            .iter()
                            .position(|v| v.label.eq_ignore_ascii_case("Medium"))
                    })
                    .unwrap_or(0)
            })
            .collect();

        self.model_picker_query = initial_query.trim().to_string();
        if self.model_picker_query.is_empty() {
            self.model_picker_family = active_pos.map_or(0, |(fi, _)| fi);
        } else {
            self.model_picker_family = 0;
            self.sync_model_filter_variant();
        }
        self.model_picker_scroll = 0;
        self.model_picker_focus = ModelPickerFocus::List;
        self.orch_config = load_agy_orchestrator_settings(self.orch_settings_path.as_deref());
        self.orch_cleared_planner = false;
        self.orch_cleared_executor = false;
        self.modal = ActiveModal::ModelPicker;
    }

    pub fn filtered_model_families(&self) -> Vec<(usize, Option<usize>)> {
        filter_families(&self.model_families, &self.model_picker_query)
    }

    pub fn sync_model_filter_variant(&mut self) {
        let filtered = self.filtered_model_families();
        if filtered.is_empty() {
            self.model_picker_family = 0;
            return;
        }
        self.model_picker_family = self.model_picker_family.min(filtered.len() - 1);
        if let Some((fi, Some(vi))) = filtered.get(self.model_picker_family).copied()
            && let Some(slot) = self.model_picker_variants.get_mut(fi)
        {
            *slot = vi;
        }
    }

    pub fn apply_session_init(&mut self, init: SessionStateInit, clear_turns: bool) {
        if self.session_id.as_ref() != Some(&init.session_id) {
            // Held messages were meant for the other conversation
            let held = std::mem::take(&mut self.queued);
            self.give_back(held);
            self.in_flight_prompts.clear();
            self.model_back = None;
        }
        self.opened_sessions.insert(init.session_id.clone());
        self.session_id = Some(init.session_id.clone());
        self.stop_working();
        self.diff_inspector_open = false;
        self.diff_filter_editing = false;
        self.diff_comment_editing = false;
        self.diff_comment_draft.clear();
        self.diff_comment_target = None;
        self.conv_follow_tail = true;
        self.preview_chat_image = None;
        self.usage_scroll = 0;
        if self.orch_settings_path.is_some() {
            self.orch_config = load_agy_orchestrator_settings(self.orch_settings_path.as_deref());
        }
        if clear_turns {
            self.unseen_turn_error = None;
            self.last_done_preview = None;
            self.turns.clear();
            self.thinking_rows.clear();
            self.in_flight_prompts.clear();
            self.chat_image_offsets.clear();
            self.overflow_thumb_cache.clear();
            self.shell_context.clear();
            self.tool_calls.clear();
            self.tool_index.clear();
            self.changed_files.clear();
            self.tracked_agents.clear();
            self.orchestrator_phase = OrchestratorPhase::Idle;
            self.prompt_count = 0;
            self.conv_scroll = 0;
            self.context_used = 0;
            self.context_size = 0;
            self.total_input_tokens = 0;
            self.total_output_tokens = 0;
            self.total_cached_read_tokens = 0;
            self.total_cached_write_tokens = 0;
            self.total_thought_tokens = 0;
            self.total_tokens = 0;
            self.diff_selected_file = 0;
            self.diff_mode = DiffMode::AllChanges;
            self.turn_diffs.clear();
            self.diff_selected_turn = 0;
            self.diff_comments.clear();
            self.diff_comment_editing = false;
            self.diff_comment_draft.clear();
            self.diff_comment_target = None;
            self.diff_filter.clear();
            self.diff_filter_editing = false;
            self.speed.reset();
        }
        self.cached_session_images = if self.turns.is_empty() {
            load_session_images(self.session_images_dir.as_deref(), &init.session_id)
        } else {
            HashMap::new()
        };
        if let Some(m) = init.models {
            self.current_model_id = m.current_model_id;
            self.models = m.available_models;
        }
        if let Some(modes) = init.modes {
            self.current_mode_id = modes.current_mode_id;
            self.modes = modes.available_modes;
        }
        if !init.config_options.is_empty() {
            self.config_options = init.config_options;
        }
        self.render_dirty = true;
    }

    pub fn current_model_label(&self) -> String {
        if let Some(id) = &self.current_model_id {
            if let Some(found) = self.models.iter().find(|m| &m.model_id == id) {
                return found.name.clone();
            }
            return id.clone();
        }
        "default".to_string()
    }

    pub fn current_mode_label(&self) -> String {
        if let Some(id) = &self.current_mode_id {
            if let Some(found) = self.modes.iter().find(|m| &m.id == id) {
                return found.name.clone();
            }
            return id.clone();
        }
        "Default".to_string()
    }

    pub fn is_animating(&self) -> bool {
        if self.modal != ActiveModal::None && self.modal != ActiveModal::UsageModal {
            return false;
        }
        if self.composer.file_popup.active || self.composer.cmd_popup.active {
            return false;
        }
        let has_running_tool = self
            .tool_calls
            .iter()
            .any(|t| matches!(t.status, ToolStatus::Pending | ToolStatus::InProgress));
        let has_running_agent = self.btw.as_ref().is_some_and(|b| !b.done)
            || self
                .tracked_agents
                .iter()
                .any(|a| matches!(a.status, AgentStatus::Running | AgentStatus::Waiting));
        self.streaming
            || has_running_tool
            || has_running_agent
            || self.usage_loading
            || self.connecting
    }

    pub fn toast_remaining(&self) -> Option<std::time::Duration> {
        let toast = self.toast.as_ref()?;
        let now = Instant::now();
        if toast.expires_at > now {
            Some(toast.expires_at - now)
        } else {
            None
        }
    }

    pub fn push_user_turn(&mut self, text: String) {
        let next_idx = self.prompt_count + 1;
        let images = self
            .cached_session_images
            .remove(&next_idx)
            .unwrap_or_default();
        if let Some(max_id) = images.iter().map(|i| i.id).max() {
            self.composer.next_image_id = self.composer.next_image_id.max(max_id + 1);
        }
        self.push_user_turn_with_images(text, images);
    }

    pub fn push_user_turn_with_images(&mut self, text: String, images: Vec<ImageAttachment>) {
        self.push_user_turn_with_attachments(text, images, Vec::new());
    }

    pub fn push_user_turn_with_attachments(
        &mut self,
        text: String,
        images: Vec<ImageAttachment>,
        media: Vec<MediaAttachment>,
    ) {
        self.prompt_count += 1;
        self.turns.push(Turn::User {
            prompt_index: self.prompt_count,
            text,
            images,
            media,
        });
        self.conv_follow_tail = true;
        self.thinking_follow_tail = true;
        self.render_dirty = true;
    }

    pub fn handle_ui_async_event(&mut self, ev: UiAsyncEvent) {
        match ev {
            UiAsyncEvent::UsageLoaded(res) => {
                self.usage_loading = false;
                let ok = res.is_ok();
                match res {
                    Ok(data) => {
                        save_cached_usage(self.usage_cache_path.as_deref(), &data);
                        self.usage_data = Some(data);
                        self.usage_error = None;
                        self.usage_fetched_at = Some(Instant::now());
                        self.usage_failed_at = None;
                        self.usage_failures = 0;
                    }
                    Err(e) => {
                        self.usage_error = Some(e);
                        self.usage_failures = self.usage_failures.saturating_add(1);
                        self.usage_failed_at = Some(Instant::now());
                    }
                }
                if self.usage_refresh_queued {
                    self.usage_refresh_queued = false;
                    if ok {
                        self.refresh_usage(0);
                    }
                }
            }
            UiAsyncEvent::InfoLoaded { title, content } => {
                if self.modal != ActiveModal::InfoModal || self.info_modal_title != title {
                    return; // closed before it was loaded
                }
                self.info_modal_lines = content.lines().map(str::to_string).collect();
                if self.info_modal_lines.is_empty() {
                    self.info_modal_lines.push("(empty output)".to_string());
                }
                self.info_modal_scroll = 0;
            }
            UiAsyncEvent::Update(update) => (update.0)(self),
            UiAsyncEvent::DeletionSize { ids, size } => {
                if let Some(request) = self.delete_request.as_mut().filter(|r| r.ids == ids) {
                    request.size = Some(size);
                }
            }
            UiAsyncEvent::SessionsDeleted { ids, result } => self.sessions_deleted(&ids, result),
            UiAsyncEvent::FilesIndexed { cwd, files } => {
                if cwd == self.cwd {
                    self.workspace_files = files;
                }
            }
            UiAsyncEvent::CommitTreeLoaded { cwd, commits } => {
                if cwd == self.shell_cwd || cwd == self.cwd {
                    self.diff_commits = commits;
                    self.diff_commits_loading = false;
                    if self.diff_selected_commit >= self.diff_commits.len() {
                        self.diff_selected_commit = 0;
                    }
                    self.diff_selected_file = 0;
                    self.diff_scroll = 0;
                }
            }
            UiAsyncEvent::GitDiffLoaded { cwd, files } => {
                if cwd == self.shell_cwd || cwd == self.cwd {
                    self.diff_git_files = files;
                    self.diff_git_loading = false;
                    self.diff_selected_file = 0;
                    self.diff_scroll = 0;
                }
            }
            UiAsyncEvent::SettingsListRefreshed(res) => match res {
                Ok(()) => {
                    self.reload_agy_settings();
                    crate::app::tools::settings::refresh(self);
                    self.set_toast("The list is up to date");
                }
                Err(e) => self.set_toast(format!("Could not refresh: {e}")),
            },
        }
    }

    fn ensure_assistant_turn(&mut self) -> usize {
        if let Some(idx) = self.turns.len().checked_sub(1)
            && matches!(self.turns[idx], Turn::Assistant { .. })
        {
            return idx;
        }
        let expand = self.config.ui.expand_thinking_by_default;
        self.thinking_base_ms = 0;
        self.thinking_needs_sep = false;
        self.turns.push(Turn::Assistant {
            thinking: String::new(),
            thinking_expanded: expand,
            thinking_started_at: None,
            thinking_duration_ms: 0,
            text: String::new(),
            // Replayed history is not live work
            streaming: self.streaming,
            message_id: None,
        });
        self.turns.len() - 1
    }

    fn pause_thinking(&mut self) -> bool {
        let Some(Turn::Assistant {
            thinking,
            thinking_started_at,
            thinking_duration_ms,
            ..
        }) = self.turns.last_mut()
        else {
            return false;
        };
        if let Some(st) = thinking_started_at.take() {
            *thinking_duration_ms = self
                .thinking_base_ms
                .saturating_add(st.elapsed().as_millis() as u64);
            self.thinking_base_ms = *thinking_duration_ms;
            if !thinking.is_empty() {
                self.thinking_needs_sep = true;
            }
            return true;
        }
        false
    }

    pub fn save_sidebar_state(&mut self) {
        let ui = &mut self.config.ui;
        if ui.sidebar_open == self.sidebar_open
            && ui.show_inspector == self.show_inspector
            && ui.show_activity == self.show_activity
            && ui.sidebar_tab == self.sidebar_tab
            && ui.activity_tab == self.activity_tab
        {
            return;
        }
        ui.sidebar_open = self.sidebar_open;
        ui.show_inspector = self.show_inspector;
        ui.show_activity = self.show_activity;
        ui.sidebar_tab = self.sidebar_tab;
        ui.activity_tab = self.activity_tab;
        self.save_config();
    }

    pub fn set_sidebar_tab(&mut self, tab: SidebarTab) {
        self.sidebar_tab = tab;
        self.save_sidebar_state();
    }

    pub fn set_activity_tab(&mut self, tab: ActivityTab) {
        self.activity_tab = tab;
        self.save_sidebar_state();
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar_open = !self.sidebar_open;
        let width = self.screen.area.width;
        if self.sidebar_open && (1..SIDEBAR_MIN_WIDTH).contains(&width) {
            self.sidebar_open = false;
            self.set_toast(format!(
                "The side panels need a window of {SIDEBAR_MIN_WIDTH} columns"
            ));
            return;
        }
        if self.sidebar_open && !self.show_inspector && !self.show_activity {
            self.show_inspector = true;
            self.show_activity = true;
        }
        self.leave_hidden_sidebar();
        self.save_sidebar_state();
    }

    pub fn show_thinking(&mut self) {
        self.sidebar_open = true;
        self.show_inspector = true;
        self.sidebar_tab = SidebarTab::Thinking;
        self.save_sidebar_state();
    }

    /// Alt+1: show Thinking, or hide its panel if it is already on screen.
    pub fn toggle_thinking_panel(&mut self) {
        if !self.sidebar_open {
            self.show_activity = false;
            self.show_thinking();
        } else if self.show_inspector && self.sidebar_tab == SidebarTab::Thinking {
            self.show_inspector = false;
            self.sidebar_open = self.show_activity;
        } else {
            self.show_thinking();
        }
        self.leave_hidden_sidebar();
        self.save_sidebar_state();
    }

    /// Alt+2: show or hide Live Activity.
    pub fn toggle_activity_panel(&mut self) {
        if !self.sidebar_open {
            self.sidebar_open = true;
            self.show_inspector = false;
            self.show_activity = true;
        } else {
            self.show_activity = !self.show_activity;
            self.sidebar_open = self.show_inspector || self.show_activity;
        }
        self.leave_hidden_sidebar();
        self.save_sidebar_state();
    }

    pub(crate) fn leave_hidden_sidebar(&mut self) {
        if self.focus == Focus::Sidebar && !(self.sidebar_open && self.show_inspector) {
            self.focus = Focus::Conversation;
        }
    }

    pub fn begin_prompt(&mut self) {
        self.prompts_in_flight += 1;
        self.streaming = true;
        self.cancelling = false;
        self.unseen_turn_error = None;
        self.last_done_preview = None;
        self.working_since.get_or_insert_with(Instant::now);
        if self.is_orchestrator_active() && self.orchestrator_phase == OrchestratorPhase::Idle {
            self.orchestrator_phase = OrchestratorPhase::Planning;
        }
    }

    /// One prompt was answered, interrupted or failed.
    pub fn end_prompt(&mut self) {
        self.prompts_in_flight = self.prompts_in_flight.saturating_sub(1);
        if self.prompts_in_flight == 0 {
            self.stop_working();
        }
    }

    pub fn stop_working(&mut self) {
        self.prompts_in_flight = 0;
        self.streaming = false;
        self.cancelling = false;
        self.working_since = None;
        self.esc_armed_at = None;
        self.thinking_base_ms = 0;
        self.thinking_needs_sep = false;
        self.orchestrator_phase = OrchestratorPhase::Idle;
        for agent in &mut self.tracked_agents {
            if matches!(agent.status, AgentStatus::Running | AgentStatus::Waiting) {
                agent.status = AgentStatus::Done;
                agent.duration_ms = Some(agent.started_at.elapsed().as_millis() as u64);
            }
        }
    }

    /// Tools cut off by an interrupt never report back, so their spinners must be stopped here.
    fn fail_running_tools(&mut self) {
        for t in &mut self.tool_calls {
            if matches!(t.status, ToolStatus::Pending | ToolStatus::InProgress) {
                t.status = ToolStatus::Failed;
            }
        }
        for agent in &mut self.tracked_agents {
            if matches!(agent.status, AgentStatus::Running | AgentStatus::Waiting) {
                agent.status = AgentStatus::Failed;
                agent.duration_ms = Some(agent.started_at.elapsed().as_millis() as u64);
            }
        }
    }

    /// Indices into `changed_files` matching the current `/diff` filter.
    pub fn active_diff_files(&self) -> &[ChangedFileRecord] {
        match self.diff_mode {
            DiffMode::AllChanges => {
                if !self.changed_files.is_empty() {
                    &self.changed_files
                } else {
                    &self.diff_git_files
                }
            }
            DiffMode::PerTurn => self
                .turn_diffs
                .get(self.diff_selected_turn)
                .map_or(&[][..], |g| g.files.as_slice()),
            DiffMode::CommitTree => self
                .diff_commits
                .get(self.diff_selected_commit)
                .map_or(&[][..], |c| c.files.as_slice()),
        }
    }

    pub fn load_git_diff(&mut self) {
        if self.diff_git_loading || self.is_demo {
            return;
        }
        let Some(tx) = self.ui_tx.clone() else {
            return;
        };
        let cwd = self.shell_cwd.clone();
        self.diff_git_loading = true;
        tokio::spawn(async move {
            let res = crate::app::shell::run_shell("git --no-pager diff HEAD", &cwd, None).await;
            let files = if res.ok {
                DiffDocument::parse_unified_patch(&res.output)
                    .into_iter()
                    .map(|doc| ChangedFileRecord {
                        path: doc.path.clone(),
                        additions: doc.additions,
                        deletions: doc.deletions,
                        latest_diff: doc,
                        tool_call_id: "git:HEAD".to_string(),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let _ = tx.send(UiAsyncEvent::GitDiffLoaded { cwd, files });
        });
    }

    pub fn load_commit_tree(&mut self) {
        if self.diff_commits_loading {
            return;
        }
        if self.is_demo {
            if self.diff_commits.is_empty() {
                let doc = DiffDocument::from_texts(
                    "src/demo.rs",
                    "pub fn demo() -> &'static str {\n    \"before\"\n}\n",
                    "pub fn demo() -> &'static str {\n    \"after\"\n}\n",
                );
                self.diff_commits = vec![GitCommitEntry {
                    hash: "demo001".to_string(),
                    subject: "Demo commit".to_string(),
                    date: "just now".to_string(),
                    files: vec![ChangedFileRecord {
                        path: doc.path.clone(),
                        additions: doc.additions,
                        deletions: doc.deletions,
                        latest_diff: doc,
                        tool_call_id: "commit:demo001".to_string(),
                    }],
                }];
            }
            return;
        }
        let Some(tx) = self.ui_tx.clone() else {
            return;
        };
        let cwd = self.shell_cwd.clone();
        self.diff_commits_loading = true;
        tokio::spawn(async move {
            let res = crate::app::shell::run_shell(
                "git --no-pager log -n 10 --patch --pretty=format:__XAGY_COMMIT__%x09%h%x09%s%x09%cr",
                &cwd,
                None,
            )
            .await;
            let commits = if res.ok {
                parse_git_commit_tree(&res.output)
            } else {
                Vec::new()
            };
            let _ = tx.send(UiAsyncEvent::CommitTreeLoaded { cwd, commits });
        });
    }

    pub fn filtered_changed_file_indices(&self) -> Vec<usize> {
        let filter = crate::ui::diff_inspector::parse_diff_filter(&self.diff_filter);
        self.active_diff_files()
            .iter()
            .enumerate()
            .filter(|(_, f)| crate::ui::diff_inspector::file_matches_filter(f, &filter))
            .map(|(i, _)| i)
            .collect()
    }

    /// Completed assistant turns with ACP `messageId`s for per-turn `/fork`, as `(turn_idx, message_id, preview)`.
    pub fn forkable_turns(&self) -> Vec<(usize, String, String)> {
        let mut last_user: Option<String> = None;
        let mut out = Vec::new();
        for (idx, turn) in self.turns.iter().enumerate() {
            match turn {
                Turn::User {
                    text,
                    images,
                    media,
                    ..
                } => {
                    let line = text
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim();
                    if !line.is_empty() {
                        last_user = Some(line.chars().take(60).collect());
                    } else if !images.is_empty() || !media.is_empty() {
                        last_user = Some("(attached media)".to_string());
                    } else {
                        last_user = None;
                    }
                }
                Turn::Assistant {
                    message_id: Some(mid),
                    text,
                    ..
                } if !mid.is_empty() => {
                    let ans = text
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim();
                    let preview = match (&last_user, ans.is_empty()) {
                        (Some(u), false) => {
                            let a: String = ans.chars().take(50).collect();
                            format!("{u} -> {a}")
                        }
                        (Some(u), true) => u.clone(),
                        (None, false) => ans.chars().take(80).collect(),
                        (None, true) => mid.clone(),
                    };
                    out.push((idx, mid.clone(), preview));
                }
                _ => {}
            }
        }
        out
    }

    pub fn esc_armed(&self) -> bool {
        self.esc_armed_at
            .is_some_and(|t| t.elapsed() < DOUBLE_ESC_WINDOW)
    }

    /// What agy is doing right now, for the pulse in the chat.
    pub fn activity_label(&self) -> &'static str {
        if self.cancelling {
            return "Stopping";
        }
        if self
            .tool_calls
            .iter()
            .any(|t| matches!(t.status, ToolStatus::Pending | ToolStatus::InProgress))
        {
            return "Running tool";
        }
        match self.turns.last() {
            Some(Turn::Assistant {
                thinking_started_at: Some(_),
                ..
            }) => "Thinking",
            Some(Turn::Assistant { text, .. }) if !text.is_empty() => "Writing",
            _ => "Working",
        }
    }

    pub fn handle_backend_event(&mut self, ev: BackendEvent) {
        match ev {
            BackendEvent::SessionUpdate { session_id, update } => {
                if let Some(b) = self.btw.as_mut().filter(|b| b.session_id == session_id) {
                    if let SessionUpdate::AgentMessageChunk { content, .. } = update {
                        b.answer.push_str(&content.text);
                        self.refresh_open_btw();
                    }
                } else if self.session_id.as_ref().is_none_or(|s| *s == session_id) {
                    self.apply_session_update(update);
                }
            }
            BackendEvent::PermissionRequested(req) => {
                self.receive_request(AgentRequest::Permission(Box::new(req)));
            }
            BackendEvent::QuestionAsked(req) => {
                self.receive_request(AgentRequest::Question(req));
            }
            BackendEvent::PromptFinished { session_id, result } => {
                if let Some(b) = self.btw.as_mut().filter(|b| b.session_id == session_id) {
                    b.done = true;
                    if let Err(e) = result {
                        b.answer.push_str(&format!("\nError: {e}"));
                    }
                    self.finished_btw = Some(session_id);
                    self.refresh_open_btw();
                    return;
                }
                if self.session_id.as_ref().is_some_and(|s| *s != session_id) {
                    return; // left over from a session the user already switched away from
                }
                // agy can finish while the interrupt is on its way. Then nothing was cut off, but
                // the user still wanted it to stop.
                let stopped = self.cancelling;
                let interrupted = match &result {
                    Ok(res) => res.stop_reason.as_deref() == Some("cancelled"),
                    Err(_) => stopped,
                };
                let failed = result.is_err();
                let last_base = self.thinking_base_ms;
                self.end_prompt();
                let finalize_before = if self.prompts_in_flight > 0 {
                    self.turns
                        .iter()
                        .rposition(|t| matches!(t, Turn::User { .. }))
                        .unwrap_or(self.turns.len())
                } else {
                    self.turns.len()
                };
                let last_idx = self.turns.len().checked_sub(1);
                for (i, turn) in self.turns.iter_mut().take(finalize_before).enumerate() {
                    if let Turn::Assistant {
                        streaming,
                        thinking_started_at,
                        thinking_duration_ms,
                        ..
                    } = turn
                    {
                        *streaming = false;
                        if let Some(started) = thinking_started_at.take() {
                            let elapsed = started.elapsed().as_millis() as u64;
                            *thinking_duration_ms = if Some(i) == last_idx {
                                last_base.saturating_add(elapsed)
                            } else {
                                (*thinking_duration_ms).max(elapsed)
                            };
                        }
                    }
                }
                if interrupted {
                    self.fail_running_tools();
                    self.drop_requests(Some(&session_id));
                    self.unseen_turn_error = None;
                    self.last_done_preview = None;
                    self.turns.push(Turn::Interrupted);
                } else if self.prompts_in_flight == 0 {
                    if let Err(err) = &result {
                        let clean = sanitize_line(err, 120);
                        self.unseen_turn_error = Some(clean.clone());
                        self.last_done_preview = None;
                        self.queue_notification(NotificationKind::Error, sanitize_line(err, 130));
                    } else {
                        let (kind, body) = self
                            .turns
                            .iter()
                            .rev()
                            .take_while(|t| !matches!(t, Turn::User { .. }))
                            .find_map(|t| match t {
                                Turn::Assistant { text, .. } if !text.trim().is_empty() => {
                                    Some(extract_assistant_preview(text))
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| {
                                (
                                    NotificationKind::Done,
                                    NotificationKind::Done.fallback_body().to_string(),
                                )
                            });
                        let osc_msg = if body == NotificationKind::Done.fallback_body() {
                            "Task complete".to_string()
                        } else {
                            sanitize_line(&body, 120)
                        };
                        self.last_done_preview = Some(osc_msg);
                        self.unseen_turn_error = None;
                        self.queue_notification(kind, body);
                    }
                }
                let last = self.in_flight_prompts.pop_front();
                if interrupted || stopped || failed {
                    // Held messages go back to the editor instead of starting agy again
                    let mut back = std::mem::take(&mut self.queued);
                    if result.as_ref().is_err_and(|e| is_sign_in_error(e)) {
                        back.splice(0..0, last);
                        while let Some(other) = self.in_flight_prompts.pop_front() {
                            back.push(other);
                        }
                    }
                    self.give_back(back);
                }
                match result {
                    Err(_) if interrupted => {}
                    Ok(res) => {
                        if let Some(u) = res.effective_usage() {
                            self.total_input_tokens += u.input_tokens;
                            self.total_output_tokens += u.output_tokens;
                            self.total_cached_read_tokens += u.cached_read_tokens;
                            self.total_cached_write_tokens += u.cached_write_tokens;
                            self.total_thought_tokens += u.thought_tokens;
                            self.total_tokens += if u.total_tokens > 0 {
                                u.total_tokens
                            } else {
                                u.input_tokens
                                    .saturating_add(u.cached_read_tokens)
                                    .saturating_add(u.cached_write_tokens)
                                    .saturating_add(u.thought_tokens)
                                    .saturating_add(u.output_tokens)
                            };
                        }
                    }
                    Err(e) => {
                        if is_sign_in_error(&e) {
                            self.ask_to_sign_in();
                        } else if self.agent_lost.is_none() {
                            self.turns.push(Turn::Notice(format!("Error: {e}")));
                        }
                    }
                }
                if self.wants_live_usage() {
                    if self.modal == ActiveModal::UsageModal {
                        self.refresh_usage(0);
                    }
                    if !self.is_demo {
                        self.usage_post_turn_refresh_at =
                            Some(Instant::now() + Duration::from_secs(3));
                    }
                }
                self.render_dirty = true;
            }
            BackendEvent::StderrLine(line) => {
                if line.to_lowercase().contains("error") {
                    self.last_error = Some(line);
                }
            }
            BackendEvent::Disconnected(msg) => {
                self.stop_working();
                self.fail_running_tools();
                self.drop_requests(None);
                self.in_flight_prompts.clear();
                let held = std::mem::take(&mut self.queued);
                self.give_back(held);
                self.finished_btw = self.btw.take().map(|b| b.session_id);
                let mut text = format!("{msg}. Press Enter to restart it, or type /doctor.");
                if let Some(e) = self.last_error.take() {
                    text.push_str(&format!("\n{e}"));
                }
                self.turns.push(Turn::Notice(text));
                self.agent_lost = Some(msg.clone());
                self.unseen_turn_error = Some(sanitize_line(&msg, 120));
                self.last_done_preview = None;
                self.conv_follow_tail = true;
                self.queue_notification(NotificationKind::Error, sanitize_line(&msg, 130));
                self.render_dirty = true;
            }
        }
    }

    fn apply_session_update(&mut self, update: SessionUpdate) {
        match update {
            SessionUpdate::UserMessageChunk { content } => {
                // Each text is a message of its own
                if let Some(Turn::User { text, .. }) = self.turns.last_mut()
                    && text.is_empty()
                {
                    text.push_str(&content.text);
                } else {
                    self.push_user_turn(content.text);
                }
                self.render_dirty = true;
            }
            SessionUpdate::AgentThoughtChunk {
                content,
                message_id,
            } => {
                self.speed.add(&content.text);
                let idx = self.ensure_assistant_turn();
                if let Turn::Assistant {
                    thinking,
                    thinking_started_at,
                    thinking_duration_ms,
                    message_id: turn_msg_id,
                    ..
                } = &mut self.turns[idx]
                {
                    if let Some(mid) = message_id.filter(|s| !s.is_empty()) {
                        *turn_msg_id = Some(mid);
                    }
                    if thinking_started_at.is_none() {
                        self.thinking_base_ms = *thinking_duration_ms;
                        *thinking_started_at = Some(Instant::now());
                        if self.thinking_needs_sep
                            && !thinking.is_empty()
                            && !thinking.ends_with('\n')
                            && !content.text.starts_with('\n')
                        {
                            thinking.push_str("\n\n");
                        }
                        self.thinking_needs_sep = false;
                    }
                    if let Some(st) = thinking_started_at {
                        *thinking_duration_ms = self
                            .thinking_base_ms
                            .saturating_add(st.elapsed().as_millis() as u64);
                    }
                    thinking.push_str(&content.text);
                }
                self.render_dirty = true;
            }
            SessionUpdate::AgentMessageChunk {
                content,
                message_id,
            } => {
                self.speed.add(&content.text);
                let idx = self.ensure_assistant_turn();
                self.pause_thinking();
                if let Turn::Assistant {
                    text,
                    message_id: turn_msg_id,
                    ..
                } = &mut self.turns[idx]
                {
                    if let Some(mid) = message_id.filter(|s| !s.is_empty()) {
                        *turn_msg_id = Some(mid);
                    }
                    text.push_str(&content.text);
                }
                self.render_dirty = true;
            }
            SessionUpdate::ToolCall(tc) | SessionUpdate::ToolCallUpdate(tc) => {
                self.upsert_tool_call(tc);
            }
            SessionUpdate::AvailableCommandsUpdate { available_commands } => {
                self.available_commands = available_commands;
                self.render_dirty = true;
            }
            SessionUpdate::ConfigOptionUpdate { config_options } => {
                let prev_model = self.current_model_id.clone();
                let thought_level = config_options
                    .iter()
                    .find(|o| o.id == "thought_level")
                    .and_then(|o| o.current_value.as_deref());
                for opt in &config_options {
                    if opt.id == "model"
                        && let Some(val) = &opt.current_value
                    {
                        if self.models.iter().any(|m| &m.model_id == val) {
                            self.current_model_id = Some(val.clone());
                        } else if let Some(lvl) = thought_level {
                            let combined = format!("{val}-{lvl}");
                            if self.models.iter().any(|m| m.model_id == combined) {
                                self.current_model_id = Some(combined);
                            }
                        }
                    } else if opt.id == "mode"
                        && let Some(val) = &opt.current_value
                    {
                        self.current_mode_id = Some(val.clone());
                    }
                }
                self.config_options = config_options;
                if self.current_model_id != prev_model && self.model_back.is_none() {
                    self.save_current_model();
                }
            }
            SessionUpdate::SessionInfoUpdate { title } => {
                if let Some(t) = title
                    && !t.trim().is_empty()
                {
                    self.session_title = t;
                }
            }
            SessionUpdate::UsageUpdate { used, size } => {
                self.context_used = used;
                if size > 0 {
                    self.context_size = size;
                }
            }
            SessionUpdate::CurrentModeUpdate { current_mode_id } => {
                if current_mode_id.is_some() {
                    self.current_mode_id = current_mode_id;
                }
            }
            SessionUpdate::Unknown => {}
        }
    }

    fn upsert_tool_call(&mut self, tc: ToolCallData) {
        let known = self.tool_index.get(&tc.tool_call_id).copied();
        let status = match tc.status.as_deref() {
            // An update without a status only adds details
            None if known.is_some() => {
                known.map_or(ToolStatus::InProgress, |i| self.tool_calls[i].status)
            }
            Some("completed") => ToolStatus::Completed,
            Some("failed") | Some("error") => ToolStatus::Failed,
            Some("pending") => ToolStatus::Pending,
            _ => ToolStatus::InProgress,
        };
        self.track_agent_from_tool(&tc, status);

        let mut diffs = Vec::new();
        for block in &tc.content {
            if let ToolContentBlock::Diff {
                path,
                old_text,
                new_text,
            } = block
            {
                let doc = DiffDocument::from_texts(
                    path.clone(),
                    old_text.as_deref().unwrap_or(""),
                    new_text,
                );
                self.upsert_changed_file(doc.clone(), &tc.tool_call_id);
                diffs.push(doc);
            }
        }

        let auto_review = tc.auto_review();
        let cmd_extracted = extract_command_line(&tc);
        let out_snippet = extract_output_snippet(&tc);
        let locations: Vec<String> = tc.locations.iter().map(|l| l.path.clone()).collect();
        if let Some(&idx) = self.tool_index.get(&tc.tool_call_id) {
            let rec = &mut self.tool_calls[idx];
            if let Some(name) = tc.name {
                rec.name = name;
            }
            if let Some(title) = tc.title {
                rec.title = title;
            }
            if let Some(kind) = tc.kind {
                rec.kind = kind;
            }
            if cmd_extracted.is_some() {
                rec.command_line = cmd_extracted;
            }
            if !out_snippet.is_empty() {
                // Each update has all of the output so far
                rec.output_preview = truncate_tail(&out_snippet, 2000);
            }
            if auto_review.is_some() {
                rec.auto_review = auto_review;
            }
            rec.status = status;
            if matches!(status, ToolStatus::Completed | ToolStatus::Failed)
                && rec.duration_ms.is_none()
            {
                rec.duration_ms = Some(rec.started_at.elapsed().as_millis() as u64);
            }
            if !locations.is_empty() {
                rec.locations = locations;
            }
            if !diffs.is_empty() {
                rec.diffs = diffs;
            }
        } else {
            let id = tc.tool_call_id.clone();
            let name = tc.name.unwrap_or_else(|| "tool".to_string());
            let title = tc.title.unwrap_or_else(|| name.clone());
            let kind = tc.kind.unwrap_or_else(|| "other".to_string());
            let command_line = cmd_extracted.or_else(|| Some(title.clone()));
            let duration_ms = if matches!(status, ToolStatus::Completed | ToolStatus::Failed) {
                Some(0)
            } else {
                None
            };
            let rec_idx = self.tool_calls.len();
            self.tool_calls.push(ToolCallRecord {
                id: id.clone(),
                name,
                title,
                kind,
                status,
                locations,
                diffs,
                command_line,
                output_preview: truncate_tail(&out_snippet, 2000),
                auto_review,
                started_at: Instant::now(),
                duration_ms,
            });
            self.tool_index.insert(id, rec_idx);
            let paused = self.pause_thinking();
            let prev_turns = self.turns.len();
            self.ensure_assistant_turn();
            if self.turns.len() != prev_turns || paused {
                self.render_dirty = true;
            }
        }
        if known.is_some()
            && matches!(status, ToolStatus::Pending | ToolStatus::InProgress)
            && self.pause_thinking()
        {
            self.render_dirty = true;
        }
    }

    fn upsert_changed_file(&mut self, doc: DiffDocument, tool_call_id: &str) {
        let turn_num = self.prompt_count.max(1);
        let turn_label = self
            .turns
            .iter()
            .rev()
            .find_map(|t| match t {
                Turn::User { text, .. } => {
                    let first = text.lines().next().unwrap_or("").trim();
                    let short: String = first.chars().take(48).collect();
                    Some(if short.is_empty() {
                        format!("Turn {turn_num}")
                    } else {
                        short
                    })
                }
                _ => None,
            })
            .unwrap_or_else(|| format!("Turn {turn_num}"));
        let group = if let Some(g) = self.turn_diffs.iter_mut().find(|g| g.turn == turn_num) {
            g
        } else {
            self.turn_diffs.push(TurnDiffGroup {
                turn: turn_num,
                label: turn_label,
                files: Vec::new(),
            });
            self.diff_selected_turn = self.turn_diffs.len().saturating_sub(1);
            self.turn_diffs.last_mut().unwrap()
        };
        if let Some(existing) = group.files.iter_mut().find(|f| f.path == doc.path) {
            existing.additions = doc.additions;
            existing.deletions = doc.deletions;
            existing.latest_diff = doc.clone();
            existing.tool_call_id = tool_call_id.to_string();
        } else {
            group.files.push(ChangedFileRecord {
                path: doc.path.clone(),
                additions: doc.additions,
                deletions: doc.deletions,
                latest_diff: doc.clone(),
                tool_call_id: tool_call_id.to_string(),
            });
        }

        if let Some(existing) = self.changed_files.iter_mut().find(|f| f.path == doc.path) {
            existing.additions = doc.additions;
            existing.deletions = doc.deletions;
            existing.latest_diff = doc;
            existing.tool_call_id = tool_call_id.to_string();
        } else {
            self.changed_files.push(ChangedFileRecord {
                path: doc.path.clone(),
                additions: doc.additions,
                deletions: doc.deletions,
                latest_diff: doc,
                tool_call_id: tool_call_id.to_string(),
            });
        }
    }

    fn track_agent_from_tool(&mut self, tc: &ToolCallData, status: ToolStatus) {
        let existing_name = self
            .tool_index
            .get(&tc.tool_call_id)
            .and_then(|&i| self.tool_calls.get(i))
            .map(|r| r.name.as_str());
        let name = tc
            .name
            .as_deref()
            .or(existing_name)
            .or(tc.title.as_deref())
            .unwrap_or("");
        let name_lower = name.to_ascii_lowercase();
        let input = tc.raw_input.as_ref().or(tc.args.as_ref());

        if name_lower.ends_with("exit_plan_mode") {
            if self.is_orchestrator_active() {
                self.orchestrator_phase = OrchestratorPhase::Executing;
            }
            return;
        }
        if name_lower.ends_with("enter_plan_mode") {
            if self.is_orchestrator_active() {
                self.orchestrator_phase = OrchestratorPhase::Planning;
            }
            return;
        }

        if name_lower.ends_with("invoke_subagent") || name_lower == "subagent" {
            let role = input_str(input, &["Role", "role"]);
            let type_name = input_str(input, &["TypeName", "type_name", "typeName"]);
            let agent_name = role.or(type_name);
            let req_model = input_str(input, &["Model", "model"]);
            let model = req_model
                .as_deref()
                .map(|m| self.active_model_for_subagent(Some(m)))
                .or_else(|| {
                    (!self.tracked_agents.iter().any(|a| a.id == tc.tool_call_id))
                        .then(|| self.active_model_for_subagent(None))
                });
            let task = input_str(input, &["Prompt", "prompt"]).map(|p| sanitize_line(&p, 100));
            let conv_id = extract_conversation_id(tc);
            let launched_bg = conv_id.is_some()
                || output_mentions(tc, "in the background")
                || output_mentions(tc, "launched");
            let agent_status = match status {
                ToolStatus::Failed => AgentStatus::Failed,
                ToolStatus::Completed if launched_bg && self.streaming => AgentStatus::Running,
                ToolStatus::Completed => AgentStatus::Done,
                ToolStatus::Pending | ToolStatus::InProgress => AgentStatus::Running,
            };
            self.upsert_tracked_agent(
                tc.tool_call_id.clone(),
                AgentKind::Subagent,
                agent_name,
                model,
                task,
                agent_status,
                conv_id,
                "Subagent",
            );
            return;
        }

        if name_lower.ends_with("run_workflow") {
            let task = input_str(
                input,
                &["Description", "description", "ScriptPath", "script_path"],
            )
            .map(|s| sanitize_line(&s, 100));
            let model = (!self.tracked_agents.iter().any(|a| a.id == tc.tool_call_id))
                .then(|| self.active_model_for_subagent(None));
            let agent_status = match status {
                ToolStatus::Failed => AgentStatus::Failed,
                ToolStatus::Completed => AgentStatus::Done,
                ToolStatus::Pending | ToolStatus::InProgress => AgentStatus::Running,
            };
            self.upsert_tracked_agent(
                tc.tool_call_id.clone(),
                AgentKind::Workflow,
                Some("Workflow".to_string()),
                model,
                task,
                agent_status,
                None,
                "Workflow",
            );
            return;
        }

        if name_lower.ends_with("swarm") {
            let Some(action) = input_str(input, &["action", "Action"]) else {
                return;
            };
            match action.to_ascii_lowercase().as_str() {
                "add" => {
                    let base =
                        input_str(input, &["name", "Name"]).unwrap_or_else(|| "worker".to_string());
                    let model = self.active_model_for_subagent(
                        input_str(input, &["model", "Model"]).as_deref(),
                    );
                    let brief = input_str(input, &["brief", "Brief"]).unwrap_or_default();
                    let obj = input.and_then(|v| v.as_object());
                    if let Some(tasks) = obj
                        .and_then(|o| o.get("tasks").or_else(|| o.get("Tasks")))
                        .and_then(|v| v.as_array())
                        && !tasks.is_empty()
                    {
                        for (i, item) in tasks.iter().take(32).enumerate() {
                            let worker = format!("{base}-{}", i + 1);
                            let task = item
                                .as_str()
                                .map(|s| sanitize_line(s, 100))
                                .unwrap_or_else(|| sanitize_line(&brief, 100));
                            self.upsert_tracked_agent(
                                format!("swarm:{worker}"),
                                AgentKind::Swarm,
                                Some(worker),
                                Some(model.clone()),
                                (!task.is_empty()).then_some(task),
                                AgentStatus::Running,
                                None,
                                "worker",
                            );
                        }
                    } else {
                        let n = obj
                            .and_then(|o| o.get("n").or_else(|| o.get("N")))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(1)
                            .clamp(1, 32);
                        let task = sanitize_line(&brief, 100);
                        for i in 1..=n {
                            let worker = if n > 1 {
                                format!("{base}-{i}")
                            } else {
                                base.clone()
                            };
                            self.upsert_tracked_agent(
                                format!("swarm:{worker}"),
                                AgentKind::Swarm,
                                Some(worker),
                                Some(model.clone()),
                                (!task.is_empty()).then_some(task.clone()),
                                AgentStatus::Running,
                                None,
                                "worker",
                            );
                        }
                    }
                }
                "model" => {
                    if let Some(worker) = input_str(input, &["name", "Name"]) {
                        let model = self.active_model_for_subagent(
                            input_str(input, &["model", "Model"]).as_deref(),
                        );
                        for agent in &mut self.tracked_agents {
                            if agent.kind == AgentKind::Swarm && agent.name == worker {
                                agent.model = model.clone();
                            }
                        }
                    }
                }
                "kill" => {
                    if let Some(worker) = input_str(input, &["name", "Name"]) {
                        for agent in &mut self.tracked_agents {
                            if agent.kind == AgentKind::Swarm
                                && agent.name == worker
                                && agent.status == AgentStatus::Running
                            {
                                agent.status = AgentStatus::Done;
                                agent.duration_ms =
                                    Some(agent.started_at.elapsed().as_millis() as u64);
                            }
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        if name_lower.ends_with("manage_subagents") {
            let Some(action) = input_str(input, &["action", "Action"]) else {
                return;
            };
            let action = action.to_ascii_lowercase();
            if action == "kill_all" {
                for agent in &mut self.tracked_agents {
                    if agent.kind == AgentKind::Subagent && agent.status == AgentStatus::Running {
                        agent.status = AgentStatus::Done;
                        agent.duration_ms = Some(agent.started_at.elapsed().as_millis() as u64);
                    }
                }
            } else if action == "kill" {
                let ids: Vec<String> = input
                    .and_then(|v| v.as_object())
                    .and_then(|o| {
                        o.get("ConversationIds")
                            .or_else(|| o.get("conversationIds"))
                    })
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
                for agent in &mut self.tracked_agents {
                    if agent
                        .conversation_id
                        .as_deref()
                        .is_some_and(|cid| ids.iter().any(|x| x == cid))
                        && agent.status == AgentStatus::Running
                    {
                        agent.status = AgentStatus::Done;
                        agent.duration_ms = Some(agent.started_at.elapsed().as_millis() as u64);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_tracked_agent(
        &mut self,
        id: String,
        kind: AgentKind,
        name: Option<String>,
        model: Option<String>,
        task: Option<String>,
        status: AgentStatus,
        conversation_id: Option<String>,
        fallback_name: &str,
    ) {
        if let Some(existing) = self.tracked_agents.iter_mut().find(|a| a.id == id) {
            if let Some(n) = name.filter(|s| !s.is_empty()) {
                existing.name = n;
            }
            if let Some(m) = model.filter(|s| !s.is_empty()) {
                existing.model = m;
            }
            if let Some(t) = task.filter(|s| !s.is_empty()) {
                existing.task = t;
            }
            if let Some(cid) = conversation_id {
                existing.conversation_id = Some(cid);
            }
            existing.status = status;
            if matches!(status, AgentStatus::Done | AgentStatus::Failed)
                && existing.duration_ms.is_none()
            {
                existing.duration_ms = Some(existing.started_at.elapsed().as_millis() as u64);
            } else if status == AgentStatus::Running {
                existing.duration_ms = None;
            }
        } else {
            let duration_ms =
                matches!(status, AgentStatus::Done | AgentStatus::Failed).then_some(0);
            self.tracked_agents.push(TrackedAgent {
                id,
                name: name.unwrap_or_else(|| fallback_name.to_string()),
                kind,
                model: model.unwrap_or_else(|| self.current_model_label()),
                task: task.unwrap_or_default(),
                status,
                started_at: Instant::now(),
                duration_ms,
                conversation_id,
            });
        }
    }

    pub fn all_slash_commands(&self) -> Vec<SlashCommandItem> {
        let mut items: Vec<SlashCommandItem> = COMMANDS
            .iter()
            .map(|c| SlashCommandItem {
                name: c.name.to_string(),
                description: c.help.to_string(),
                is_local: true,
            })
            .collect();
        for cmd in &self.available_commands {
            if !items.iter().any(|i| i.name == cmd.name) {
                items.push(SlashCommandItem {
                    name: cmd.name.clone(),
                    description: cmd.description.clone(),
                    is_local: false,
                });
            }
        }
        items
    }

    pub fn known_slash_command_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .all_slash_commands()
            .into_iter()
            .map(|c| c.name)
            .collect();
        names.extend(
            COMMANDS
                .iter()
                .flat_map(|c| c.aliases)
                .map(|a| (*a).to_string()),
        );
        names
    }

    pub fn is_valid_slash_command(&self, name: &str) -> bool {
        !name.is_empty()
            && self
                .known_slash_command_names()
                .iter()
                .any(|n| n.eq_ignore_ascii_case(name))
    }

    pub fn is_slash_command_prefix(&self, partial: &str) -> bool {
        if partial.is_empty() {
            return true;
        }
        let p = partial.to_ascii_lowercase();
        self.known_slash_command_names()
            .iter()
            .any(|n| n.to_ascii_lowercase().starts_with(&p))
    }

    pub fn filtered_slash_commands(&self) -> Vec<SlashCommandItem> {
        let q = self.composer.cmd_popup.query.as_str();
        let all = self.all_slash_commands();
        let mut scored: Vec<(i32, SlashCommandItem)> = all
            .into_iter()
            .filter_map(|item| {
                let aliases = crate::app::commands::find(&item.name)
                    .filter(|_| item.is_local)
                    .map_or(&[] as &[&str], |c| c.aliases);
                let mut names = std::iter::once(item.name.as_str()).chain(aliases.iter().copied());
                // What was typed in full wins, then what starts with it
                let score = if names.clone().any(|n| n.eq_ignore_ascii_case(q)) {
                    Some(i32::MAX)
                } else if !q.is_empty() && names.any(|n| n.starts_with(q)) {
                    Some(fuzzy_score(q, &item.name).unwrap_or(0) + 100_000)
                } else {
                    fuzzy_score(q, &item.name)
                };
                score.map(|sc| (sc, item))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored.into_iter().map(|(_, item)| item).collect()
    }

    pub fn filtered_popup_files(&self) -> Vec<&str> {
        fuzzy_filter(
            &self.composer.file_popup.query,
            &self.workspace_files,
            MAX_POPUP_FILES,
        )
    }

    pub fn is_conversation_mention_query(query: &str) -> Option<&str> {
        let lower = query.to_ascii_lowercase();
        if lower.starts_with("conversation:") {
            Some(&query["conversation:".len()..])
        } else if lower.starts_with("conv:") {
            Some(&query["conv:".len()..])
        } else {
            None
        }
    }

    pub fn filtered_popup_mentions(&self) -> Vec<PopupMention> {
        let query = &self.composer.file_popup.query;
        if let Some(sub) = Self::is_conversation_mention_query(query) {
            let mut scored: Vec<(i32, &SessionSummary)> = self
                .session_list
                .iter()
                .filter(|s| {
                    !self.deleted_sessions.contains(&s.session_id)
                        && self.session_id.as_deref() != Some(s.session_id.as_str())
                        && !s.is_headless()
                })
                .filter_map(|s| {
                    let score = fuzzy_score(sub, s.display_title())
                        .into_iter()
                        .chain(fuzzy_score(sub, &s.session_id))
                        .max();
                    score.map(|sc| (sc, s))
                })
                .collect();
            if !sub.is_empty() {
                scored.sort_by_key(|a| std::cmp::Reverse(a.0));
            }
            return scored
                .into_iter()
                .take(MAX_POPUP_FILES)
                .map(|(_, s)| {
                    let short: String = s.session_id.chars().take(8).collect();
                    let ago = s
                        .updated_at
                        .as_deref()
                        .map(crate::app::session_list::time_ago)
                        .unwrap_or_default();
                    let label = if ago.is_empty() {
                        format!("{short:<8}  {}", s.display_title())
                    } else {
                        format!("{short:<8}  {}  ({ago})", s.display_title())
                    };
                    PopupMention {
                        label,
                        insert: format!("@conversation:{} ", s.session_id),
                        keep_open: false,
                    }
                })
                .collect();
        }

        let mut items: Vec<PopupMention> = self
            .filtered_popup_files()
            .into_iter()
            .map(|path| PopupMention {
                label: path.to_string(),
                insert: format!("@{path} "),
                keep_open: false,
            })
            .collect();
        let q_lower = query.to_ascii_lowercase();
        let conv_hint = PopupMention {
            label: "conversation:  (mention a past conversation)".to_string(),
            insert: "@conversation:".to_string(),
            keep_open: true,
        };
        if !q_lower.is_empty() && "conversation:".starts_with(&q_lower) && q_lower.len() >= 2 {
            items.insert(0, conv_hint);
        } else if q_lower.is_empty() && !self.session_list.is_empty() {
            items.push(conv_hint);
        }
        items
    }

    pub fn show_headless_sessions(&self) -> bool {
        self.agy_settings
            .values
            .get("showHeadlessSessions")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true)
    }

    /// The open autocomplete popup and its number of entries.
    pub fn active_popup(&mut self) -> Option<(&mut PopupState, usize)> {
        if self.composer.file_popup.active {
            let total = self.filtered_popup_mentions().len();
            Some((&mut self.composer.file_popup, total))
        } else if self.composer.cmd_popup.active {
            let total = self.filtered_slash_commands().len();
            Some((&mut self.composer.cmd_popup, total))
        } else {
            None
        }
    }

    pub fn toggle_vim_mode(&mut self) {
        self.config.ui.vim_mode = !self.config.ui.vim_mode;
        self.composer.vim = VimState::default();
        self.set_toast(if self.config.ui.vim_mode {
            "Vim mode on · Esc for NORMAL"
        } else {
            "Vim mode off"
        });
        self.save_config();
    }

    pub fn filtered_sessions(&self) -> Vec<&SessionSummary> {
        let q = self.session_query.as_str();
        let show_headless = self.show_headless_sessions();
        let mut scored: Vec<(i32, &SessionSummary)> = self
            .session_list
            .iter()
            .filter(|s| {
                !self.deleted_sessions.contains(&s.session_id)
                    && (show_headless || !s.is_headless() || s.session_id == q)
            })
            .filter_map(|s| {
                fuzzy_score(q, s.display_title())
                    .into_iter()
                    .chain(fuzzy_score(q, &s.session_id))
                    .max()
                    .map(|sc| (sc, s))
            })
            .collect();
        // Both sorts keep the order of equal rows, which is newest first
        if !q.is_empty() {
            scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        }
        scored.sort_by_key(|(_, s)| !self.favorites.contains(&s.session_id));
        scored.into_iter().map(|(_, s)| s).collect()
    }

    pub fn toggle_latest_thinking(&mut self) {
        for turn in self.turns.iter_mut().rev() {
            if let Turn::Assistant {
                thinking,
                thinking_expanded,
                ..
            } = turn
                && !thinking.trim().is_empty()
            {
                *thinking_expanded = !*thinking_expanded;
                self.render_dirty = true;
                return;
            }
        }
    }
}

pub fn extract_command_line(tc: &ToolCallData) -> Option<String> {
    const KEYS: [&str; 9] = [
        "CommandLine",
        "commandLine",
        "command",
        "cmd",
        "script",
        "Path",
        "path",
        "query",
        "Query",
    ];
    for source in [&tc.args, &tc.raw_input] {
        if let Some(obj) = source.as_ref().and_then(|v| v.as_object()) {
            for k in KEYS {
                if let Some(s) = obj.get(k).and_then(|v| v.as_str())
                    && !s.trim().is_empty()
                {
                    return Some(s.trim().to_string());
                }
            }
        }
    }
    tc.locations.first().map(|l| l.path.clone())
}

fn extract_output_snippet(tc: &ToolCallData) -> String {
    let mut parts = Vec::new();
    for block in &tc.content {
        match block {
            ToolContentBlock::Text { text } if !text.trim().is_empty() => {
                parts.push(text.trim().to_string());
            }
            ToolContentBlock::Content { content } => {
                if let Some(s) = content.as_str()
                    && !s.trim().is_empty()
                {
                    parts.push(s.trim().to_string());
                } else if let Some(s) = content.get("text").and_then(|v| v.as_str())
                    && !s.trim().is_empty()
                {
                    parts.push(s.trim().to_string());
                }
            }
            _ => {}
        }
    }
    if let Some(raw) = &tc.raw_output {
        if let Some(s) = raw.as_str()
            && !s.trim().is_empty()
        {
            parts.push(s.trim().to_string());
        } else if let Some(obj) = raw.as_object() {
            for k in ["stdout", "output", "text", "stderr"] {
                if let Some(s) = obj.get(k).and_then(|v| v.as_str())
                    && !s.trim().is_empty()
                {
                    parts.push(s.trim().to_string());
                }
            }
        }
    }
    parts.join("\n")
}

fn truncate_tail(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        s.chars().skip(count - max_chars).collect()
    }
}

fn input_str(input: Option<&Value>, keys: &[&str]) -> Option<String> {
    let obj = input?.as_object()?;
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(|v| v.as_str())
            && !s.trim().is_empty()
        {
            return Some(s.trim().to_string());
        }
    }
    None
}

fn output_mentions(tc: &ToolCallData, needle: &str) -> bool {
    let snippet = extract_output_snippet(tc);
    snippet.to_ascii_lowercase().contains(needle)
}

fn extract_conversation_id(tc: &ToolCallData) -> Option<String> {
    if let Some(obj) = tc.raw_output.as_ref().and_then(|v| v.as_object()) {
        for k in ["conversationId", "conversation_id"] {
            if let Some(s) = obj.get(k).and_then(|v| v.as_str())
                && !s.trim().is_empty()
            {
                return Some(s.trim().to_string());
            }
        }
    }
    let text = extract_output_snippet(tc);
    for key in ["conversationId", "conversation_id"] {
        if let Some(pos) = text.find(key) {
            let tail = &text[pos + key.len()..];
            let cleaned = tail.trim_start_matches(['"', '\'', ':', '=', ' ']);
            let tok: String = cleaned
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect();
            if tok.len() >= 8 {
                return Some(tok);
            }
        }
    }
    None
}

pub fn parse_git_commit_tree(raw: &str) -> Vec<GitCommitEntry> {
    let mut commits = Vec::new();
    let mut current: Option<(String, String, String, String)> = None;

    let flush = |commits: &mut Vec<GitCommitEntry>,
                 cur: &mut Option<(String, String, String, String)>| {
        if let Some((hash, subject, date, patch)) = cur.take() {
            let files = DiffDocument::parse_unified_patch(&patch)
                .into_iter()
                .map(|doc| ChangedFileRecord {
                    path: doc.path.clone(),
                    additions: doc.additions,
                    deletions: doc.deletions,
                    latest_diff: doc,
                    tool_call_id: format!("commit:{hash}"),
                })
                .collect();
            commits.push(GitCommitEntry {
                hash,
                subject,
                date,
                files,
            });
        }
    };

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("__XAGY_COMMIT__\t") {
            flush(&mut commits, &mut current);
            let mut parts = rest.splitn(3, '\t');
            let hash = parts.next().unwrap_or("").trim().to_string();
            let subject = parts.next().unwrap_or("").trim().to_string();
            let date = parts.next().unwrap_or("").trim().to_string();
            if !hash.is_empty() {
                current = Some((hash, subject, date, String::new()));
            }
        } else if let Some((_, _, _, patch)) = current.as_mut() {
            patch.push_str(line);
            patch.push('\n');
        }
    }
    flush(&mut commits, &mut current);
    commits
}
