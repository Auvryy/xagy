use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::text::Line;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::acp::backend::BackendEvent;
use crate::acp::protocol::{
    AvailableCommand, ConfigOption, ModeInfo, ModelInfo, PermissionRequest, QuestionRequest,
    SessionStateInit, SessionSummary, SessionUpdate, ToolCallData, ToolContentBlock,
    is_sign_in_error,
};
use crate::app::agy_data::{UsageData, fetch_agy_usage};
use crate::app::agy_settings::{AgySettings, schema_cache_path};
use crate::app::commands::COMMANDS;
use crate::app::delete_sessions::DeleteRequest;
use crate::app::files::index_workspace_files;
use crate::app::files::{fuzzy_filter, fuzzy_score};
use crate::app::models::{
    ModelFamily, ModelPickerFocus, OrchestratorConfig, agy_settings_path, filter_families,
    find_active_position, group_models, load_agy_orchestrator_settings, xagy_last_model_path,
};
use crate::app::panel::Panel;
use crate::app::question::QuestionState;
use crate::app::requests::Guard;
use crate::app::send::{Open, Prompt};
use crate::app::session_list::{favorites_path, toggle_favorite};
use crate::app::shell::{ShellResult, ShellTask};
use crate::app::tools::ToolState;
use crate::app::vim::VimState;
use crate::config::{
    Config, DiffStyle, ThemeConfig, ThemeMode, ThemePreset, VisualizerMode, WatcherSource,
};
use crate::diff::DiffDocument;
use crate::markdown::{CodeBlock, render_markdown};
use crate::theme::ThemePalette;
use crate::ui::clipboard::ImageAttachment;
use crate::visualizer::{StreamKind, VisualizerEngine};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Composer,
    Conversation,
    Sidebar,
    DiffInspector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Thinking,
    Tools,
    Files,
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
    SettingsListRefreshed(Result<(), String>),
}

/// Work that needs the terminal for itself, or a new connection to agy. The event loop does it.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Open the conversation in agy, to use the named command there.
    OpenAgy,
    Open(Open),
    Login,
    Logout,
    Doctor,
    UpdateAgy,
    Reconnect,
    /// Open a file, at a line if one is given.
    Edit(std::path::PathBuf, Option<usize>),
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
    SettingsModal,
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
}

impl ThemeCategory {
    pub const ALL: [Self; 5] = [
        Self::Builtin,
        Self::Matugen,
        Self::Caelestia,
        Self::Pywal,
        Self::Ansi,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "Themes",
            Self::Matugen => "Matugen",
            Self::Caelestia => "Caelestia",
            Self::Pywal => "Pywal",
            Self::Ansi => "Terminal ANSI",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Builtin => "Built-in palettes",
            Self::Matugen => "Wallpaper sync",
            Self::Caelestia => "Shell scheme sync",
            Self::Pywal => "Wal cache sync",
            Self::Ansi => "16-color native",
        }
    }

    pub fn right_item_count(self) -> usize {
        match self {
            Self::Builtin => ThemePreset::ALL.len(),
            Self::Matugen | Self::Caelestia | Self::Pywal => 2,
            Self::Ansi => 1,
        }
    }

    pub fn watcher_source(self) -> Option<WatcherSource> {
        match self {
            Self::Matugen => Some(WatcherSource::Matugen),
            Self::Caelestia => Some(WatcherSource::Caelestia),
            Self::Pywal => Some(WatcherSource::Pywal),
            Self::Builtin | Self::Ansi => None,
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
    pub started_at: Instant,
    pub duration_ms: Option<u64>,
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
    pub line_start: usize,
    pub line_height: usize,
    pub image_id: usize,
    pub width: u32,
    pub height: u32,
    pub thumb_rgb: Vec<Vec<(u8, u8, u8)>>,
    pub png_base64: String,
}

#[derive(Debug, Clone)]
pub enum Turn {
    User {
        prompt_index: usize,
        text: String,
        images: Vec<ImageAttachment>,
    },
    Assistant {
        thinking: String,
        thinking_expanded: bool,
        thinking_started_at: Option<Instant>,
        thinking_duration_ms: u64,
        text: String,
        tool_call_ids: Vec<String>,
        streaming: bool,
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
        !self.has_text() && self.images.is_empty()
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
        for ch in s.chars() {
            if ch == '\n' {
                self.insert_newline();
            } else if ch != '\r' {
                self.insert_char(ch);
            }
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

    pub fn backspace(&mut self) {
        if self.col > 0 {
            let line = &mut self.lines[self.row];
            let start = char_to_byte_idx(line, self.col - 1);
            let end = char_to_byte_idx(line, self.col);
            line.replace_range(start..end, "");
            self.col -= 1;
        } else if self.row > 0 {
            let tail = self.lines.remove(self.row);
            self.row -= 1;
            let prev_chars = self.lines[self.row].chars().count();
            self.lines[self.row].push_str(&tail);
            self.col = prev_chars;
        }
    }

    pub fn delete(&mut self) {
        let len = self.lines[self.row].chars().count();
        if self.col < len {
            let line = &mut self.lines[self.row];
            let start = char_to_byte_idx(line, self.col);
            let end = char_to_byte_idx(line, self.col + 1);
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
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
        }
    }

    pub fn move_right(&mut self) {
        let len = self.lines[self.row].chars().count();
        if self.col < len {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn move_up(&mut self) -> bool {
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(self.lines[self.row].chars().count());
            true
        } else {
            false
        }
    }

    pub fn move_down(&mut self) -> bool {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.lines[self.row].chars().count());
            true
        } else {
            false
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

/// Break a line into parts that fit the width, at spaces where possible.
pub fn wrap_line(line: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let line = line.replace('\t', "    ");
    let mut out = Vec::new();
    let mut rest = line.as_str();
    while rest.width() > width {
        // Where the width is reached, and the last space before that
        let (mut used, mut cut, mut space) = (0, rest.len(), None);
        for (i, c) in rest.char_indices() {
            if c == ' ' && used > width / 2 {
                space = Some(i);
            }
            used += c.width().unwrap_or(0);
            if used > width {
                cut = i;
                break;
            }
        }
        let at = space.unwrap_or(cut);
        out.push(rest[..at].to_string());
        rest = &rest[at..];
        rest = rest.strip_prefix(' ').unwrap_or(rest);
    }
    out.push(rest.to_string());
    out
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

    // Conversation & tools
    pub turns: Vec<Turn>,
    pub tool_calls: Vec<ToolCallRecord>,
    pub tool_index: HashMap<String, usize>,
    pub changed_files: Vec<ChangedFileRecord>,
    pub prompt_count: usize,

    // Rendered cache
    pub rendered_lines: Vec<Line<'static>>,
    pub prompt_line_offsets: Vec<usize>,
    pub code_blocks: Vec<CodeBlock>,
    pub last_render_width: usize,
    pub render_dirty: bool,

    // Navigation & layout
    pub focus: Focus,
    pub sidebar_open: bool,
    pub visualizer_mode: VisualizerMode,
    pub conv_scroll: usize,
    pub conv_max_scroll: usize,
    pub conv_follow_tail: bool,
    pub sidebar_selected: usize,
    pub sidebar_scroll: usize,
    pub diff_inspector_open: bool,
    pub diff_selected_file: usize,
    pub diff_scroll: usize,
    pub diff_max_scroll: usize,
    pub diff_style: DiffStyle,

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
    pub favorites_path: Option<std::path::PathBuf>,
    pub session_modal_rect: Option<Rect>,
    pub session_rows_rect: Option<Rect>,
    /// The "Jump to bottom" button, while the chat is scrolled up.
    pub jump_rect: Option<Rect>,
    pub session_selected: usize,
    pub session_scroll: usize,
    pub model_families: Vec<ModelFamily>,
    pub model_picker_family: usize,
    pub model_picker_variants: Vec<usize>,
    pub model_picker_scroll: usize,
    pub model_picker_query: String,
    pub model_picker_focus: ModelPickerFocus,
    pub orch_config: OrchestratorConfig,
    pub orch_settings_path: Option<std::path::PathBuf>,
    pub picker_selected: usize,
    pub pending_permission: Option<PermissionRequest>,
    pub workspace_files: Vec<String>,
    pub streaming: bool,
    /// Prompts sent but not answered yet (a second one can be sent while agy works).
    pub prompts_in_flight: usize,
    pub working_since: Option<Instant>,
    /// An interrupt was sent and agy has not confirmed it yet.
    pub cancelling: bool,
    /// Vim mode: first of the two Esc presses that interrupt agy.
    pub esc_armed_at: Option<Instant>,
    pub last_error: Option<String>,
    pub toast: Option<Toast>,
    pub spinner_tick: usize,

    // Visualizer
    pub visualizer: VisualizerEngine,

    // Mouse text selection & pane bounds
    pub selection: Option<TextSelection>,
    pub screen_cells: Vec<Vec<String>>,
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
    pub thinking_follow_tail: bool,
    pub sidebar_tab_rects: Vec<(SidebarTab, Rect)>,
    pub image_remove_rects: Vec<(usize, Rect)>,
    pub image_preview_rects: Vec<(usize, Rect)>,
    pub image_preview_idx: usize,
    pub usage_data: Option<UsageData>,
    pub usage_loading: bool,
    pub usage_error: Option<String>,
    pub agy_settings: AgySettings,
    pub settings_schema_path: Option<std::path::PathBuf>,
    pub job: Option<Job>,
    pub confirm: Option<Confirm>,
    pub question: Option<QuestionState>,
    /// Requests from agy that arrived while another one was on screen.
    pub waiting_requests: std::collections::VecDeque<AgentRequest>,
    pub btw: Option<Btw>,
    pub finished_btw: Option<String>,
    /// Prompts held until agy is done (agy's `queuedMessages` setting).
    pub queued: Vec<Prompt>,
    /// The message agy works on, in case it cannot answer.
    pub last_sent: Option<Prompt>,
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
    pub extra_dirs: Vec<String>,
    /// Mode given on the command line.
    pub start_mode: Option<String>,
    /// agy stopped. Holds the reason.
    pub agent_lost: Option<String>,
    /// Whether the terminal window has focus, if the terminal tells.
    pub focused: Option<bool>,
    /// Desktop notification to send.
    pub notify: Option<String>,
    pub settings_selected: usize,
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
    pub conv_image_slots: Vec<ConvImageSlot>,
    pub last_model_path: Option<std::path::PathBuf>,
    pub usage_fetched_at: Option<Instant>,
    pub preview_modal_rect: Option<Rect>,
    pub preview_remove_rect: Option<Rect>,
    pub preview_close_rect: Option<Rect>,
    pub config_save_path: Option<std::path::PathBuf>,
    /// Config as read from the file, and after command line flags were applied.
    pub config_before_flags: Option<(Config, Config)>,
    pub theme_watcher_dirty: bool,
    pub theme_picker_pane: ThemePickerPane,
    pub theme_picker_category: usize,
    pub theme_picker_item: usize,
    pub theme_picker_backup: Option<ThemeConfig>,
    pub theme_modal_rect: Option<Rect>,
    pub theme_left_rects: Vec<(usize, Rect)>,
    pub theme_right_rects: Vec<(usize, Rect)>,
}

impl AppState {
    pub fn new(config: Config, cwd: String) -> Self {
        let palette = ThemePalette::from_config(&config.theme);
        let sidebar_open = config.ui.sidebar_open;
        let visualizer_mode = config.ui.visualizer;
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
            turns: Vec::new(),
            tool_calls: Vec::new(),
            tool_index: HashMap::new(),
            changed_files: Vec::new(),
            prompt_count: 0,
            rendered_lines: Vec::new(),
            prompt_line_offsets: Vec::new(),
            code_blocks: Vec::new(),
            last_render_width: 0,
            render_dirty: true,
            focus: Focus::Composer,
            sidebar_open,
            visualizer_mode,
            conv_scroll: 0,
            conv_max_scroll: 0,
            conv_follow_tail: true,
            sidebar_selected: 0,
            sidebar_scroll: 0,
            diff_inspector_open: false,
            diff_selected_file: 0,
            diff_scroll: 0,
            diff_max_scroll: 0,
            diff_style,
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
            favorites_path: favorites_path(),
            session_modal_rect: None,
            session_rows_rect: None,
            jump_rect: None,
            session_selected: 0,
            session_scroll: 0,
            model_families: Vec::new(),
            model_picker_family: 0,
            model_picker_variants: Vec::new(),
            model_picker_scroll: 0,
            model_picker_query: String::new(),
            model_picker_focus: ModelPickerFocus::List,
            orch_config: OrchestratorConfig::default(),
            orch_settings_path: agy_settings_path(),
            picker_selected: 0,
            pending_permission: None,
            workspace_files: Vec::new(),
            streaming: false,
            prompts_in_flight: 0,
            working_since: None,
            cancelling: false,
            esc_armed_at: None,
            last_error: None,
            toast: None,
            spinner_tick: 0,
            visualizer: VisualizerEngine::new(),
            selection: None,
            screen_cells: Vec::new(),
            main_pane_rect: Rect::default(),
            sidebar_rect: None,
            composer_rect: Rect::default(),
            last_copied_text: None,
            is_demo: false,
            ui_tx: None,
            sidebar_tab: SidebarTab::Thinking,
            show_inspector: true,
            show_activity: true,
            thinking_scroll: 0,
            thinking_follow_tail: true,
            sidebar_tab_rects: Vec::new(),
            image_remove_rects: Vec::new(),
            image_preview_rects: Vec::new(),
            image_preview_idx: 0,
            usage_data: None,
            usage_loading: false,
            usage_error: None,
            agy_settings: AgySettings::load(
                agy_settings_path().as_deref(),
                schema_cache_path().as_deref(),
            ),
            settings_schema_path: schema_cache_path(),
            job: None,
            confirm: None,
            question: None,
            waiting_requests: std::collections::VecDeque::new(),
            btw: None,
            finished_btw: None,
            queued: Vec::new(),
            last_sent: None,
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
            extra_dirs: Vec::new(),
            start_mode: None,
            agent_lost: None,
            focused: None,
            notify: None,
            settings_selected: 0,
            help_scroll: 0,
            popup_rows_rect: None,
            clicked_key: None,
            info_modal_title: String::new(),
            info_modal_lines: Vec::new(),
            info_modal_scroll: 0,
            info_modal_rows: 0,
            kitty_graphics: false,
            kitty_placements: Vec::new(),
            conv_image_slots: Vec::new(),
            last_model_path: xagy_last_model_path(),
            usage_fetched_at: None,
            preview_modal_rect: None,
            preview_remove_rect: None,
            preview_close_rect: None,
            config_save_path: Some(Config::config_path()),
            config_before_flags: None,
            theme_watcher_dirty: false,
            theme_picker_pane: ThemePickerPane::Left,
            theme_picker_category: 0,
            theme_picker_item: 0,
            theme_picker_backup: None,
            theme_modal_rect: None,
            theme_left_rects: Vec::new(),
            theme_right_rects: Vec::new(),
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(Toast {
            message: msg.into(),
            expires_at: Instant::now() + std::time::Duration::from_secs(3),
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
        self.git_branch = super::status::git_branch(std::path::Path::new(&self.cwd));
    }

    /// A `!command` has ended.
    pub fn shell_done(&mut self, done_id: u64, done: ShellResult) {
        let mut text = done.output;
        if self.shells.iter().any(|t| t.id == done_id && t.stopped) {
            text = format!("{text}\n(stopped)").trim_start().to_string();
        }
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
                // Unless another command has moved on since
                if let Some(now) = done.cwd.filter(|n| n != cwd && *cwd == self.shell_cwd) {
                    self.shell_previous_cwd = Some(cwd.clone());
                    self.shell_cwd.clone_from(&now);
                    *moved_to = Some(now);
                }
                *output = Some(text);
                *ok = done.ok;
                break;
            }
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
    pub fn index_files(&self) {
        if let Some(tx) = self.ui_tx.clone() {
            let cwd = self.cwd.clone();
            tokio::task::spawn_blocking(move || {
                let files = index_workspace_files(std::path::Path::new(&cwd), 8000);
                let _ = tx.send(UiAsyncEvent::FilesIndexed { cwd, files });
            });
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
        let id = Some(req.session_id());
        let known = self.session_id.as_deref() == id
            || self.btw.as_ref().map(|b| b.session_id.as_str()) == id
            || self.session_id.is_none();
        if !known {
            self.stale_requests.push(req);
            return;
        }
        if self.needs_answer() {
            self.waiting_requests.push_back(req);
            return;
        }
        if self.modal == ActiveModal::ThemePicker {
            self.cancel_theme_picker();
        }
        self.key_capture = None;
        self.modal_behind = self.modal;
        self.show_request(req);
        self.notify_user("agy needs an answer");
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
        self.modal = self.modal_behind;
        if let Some(next) = self.waiting_requests.pop_front() {
            self.show_request(next);
        } else {
            self.modal_behind = ActiveModal::None;
        }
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
        dropped
    }

    fn notify_user(&mut self, message: &str) {
        if self.agy_settings.is_on("notifications") && self.focused != Some(true) {
            self.notify = Some(message.to_string());
        }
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
        self.save_config();
        self.render_dirty = true;
        self.set_toast(if expand {
            "Thinking is shown in the chat"
        } else {
            "Thinking is collapsed"
        });
    }

    pub fn reload_theme(&mut self) {
        self.palette = ThemePalette::from_config(&self.config.theme);
        self.render_dirty = true;
    }

    pub fn selection_clamp_rect(&self, sel: &TextSelection) -> Option<Rect> {
        let in_rect = |r: Rect| {
            r.width > 0
                && r.height > 0
                && sel.anchor_x >= r.x
                && sel.anchor_x < r.x + r.width
                && sel.anchor_y >= r.y
                && sel.anchor_y < r.y + r.height
        };
        if in_rect(self.main_pane_rect) {
            Some(self.main_pane_rect)
        } else if let Some(sr) = self.sidebar_rect {
            if in_rect(sr) {
                Some(sr)
            } else if in_rect(self.composer_rect) {
                Some(self.composer_rect)
            } else {
                None
            }
        } else if in_rect(self.composer_rect) {
            Some(self.composer_rect)
        } else {
            None
        }
    }

    pub fn extract_selected_text(&self, sel: &TextSelection) -> String {
        if self.screen_cells.is_empty() {
            return String::new();
        }
        let clamp = self.selection_clamp_rect(sel);
        let ((sx, sy), (ex, ey)) = sel.ordered();
        let mut raw_lines: Vec<String> = Vec::new();
        let max_y = self.screen_cells.len().saturating_sub(1) as u16;
        let y_start = sy.min(max_y);
        let y_end = ey.min(max_y);
        for y in y_start..=y_end {
            let row = &self.screen_cells[y as usize];
            if row.is_empty() {
                continue;
            }
            let max_x = row.len().saturating_sub(1) as u16;
            let mut x_start = if y == sy { sx } else { 0 };
            let mut x_end = if y == ey { ex } else { max_x };
            if let Some(r) = clamp {
                if y < r.y || y >= r.y + r.height {
                    continue;
                }
                let r_end_x = r.x + r.width.saturating_sub(1);
                x_start = x_start.max(r.x);
                x_end = x_end.min(r_end_x);
            }
            x_end = x_end.min(max_x);
            if x_start > x_end {
                continue;
            }
            let mut line = String::new();
            for x in x_start..=x_end {
                line.push_str(&row[x as usize]);
            }
            raw_lines.push(line.trim_end().to_string());
        }
        while raw_lines.first().is_some_and(|l| l.trim().is_empty()) {
            raw_lines.remove(0);
        }
        while raw_lines.last().is_some_and(|l| l.trim().is_empty()) {
            raw_lines.pop();
        }

        let mut merged: Vec<(bool, String)> = Vec::new();
        for raw in raw_lines {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                if merged.last().is_some_and(|(_, s)| !s.is_empty()) {
                    merged.push((false, String::new()));
                }
                continue;
            }
            if is_code_or_table_line(trimmed) {
                merged.push((false, raw.trim_start().to_string()));
                continue;
            }
            let clean = collapse_prose_spaces(trimmed);
            if !starts_new_block(&clean)
                && let Some((true, prev)) = merged.last_mut()
                && !prev.is_empty()
            {
                if !prev.ends_with('-') {
                    prev.push(' ');
                }
                prev.push_str(&clean);
            } else {
                merged.push((true, clean));
            }
        }
        merged
            .into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn save_config(&self) {
        if let Some(ref p) = self.config_save_path {
            let _ = self.config_to_save().save_to(p);
        }
    }

    /// The config without command line flags: those apply to one run only. Saving them could,
    /// for example, skip permission prompts forever.
    fn config_to_save(&self) -> Config {
        let mut out = self.config.clone();
        if let Some((file, launched)) = &self.config_before_flags {
            out.backend = file.backend.clone();
            out.ui.sidebar_open = file.ui.sidebar_open;
            out.ui.visualizer = file.ui.visualizer;
            if out.theme == launched.theme {
                out.theme = file.theme.clone();
            }
        }
        out
    }

    pub fn cycle_theme_mode(&mut self) {
        self.config.theme.mode = self.config.theme.mode.next();
        self.reload_theme();
        self.set_toast(format!("Theme: {}", self.config.theme.mode.label()));
    }

    pub fn toggle_glass(&mut self) {
        self.config.theme.glass = !self.config.theme.glass;
        self.reload_theme();
        self.save_config();
        let label = if self.palette.glass {
            "Glass transparency ON"
        } else {
            "Solid deep-space void"
        };
        self.set_toast(label);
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
        self.sync_theme_picker_item_for_category();
        self.theme_picker_pane = ThemePickerPane::Left;
        self.modal = ActiveModal::ThemePicker;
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
        }
        self.reload_theme();
    }

    pub fn commit_theme_picker(&mut self) {
        self.preview_theme_picker_selection();
        self.theme_picker_backup = None;
        self.theme_watcher_dirty = true;
        self.save_config();
        self.modal = ActiveModal::None;
        self.set_toast(format!("Theme: {}", self.config.theme.display_label()));
    }

    pub fn cancel_theme_picker(&mut self) {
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
            self.model_back = None;
        }
        self.opened_sessions.insert(init.session_id.clone());
        self.session_id = Some(init.session_id);
        self.stop_working();
        self.diff_inspector_open = false;
        self.conv_follow_tail = true;
        if clear_turns {
            self.turns.clear();
            self.tool_calls.clear();
            self.tool_index.clear();
            self.changed_files.clear();
            self.prompt_count = 0;
            self.conv_scroll = 0;
            self.context_used = 0;
            self.context_size = 0;
            self.total_input_tokens = 0;
            self.total_output_tokens = 0;
            self.diff_selected_file = 0;
            self.visualizer.reset();
        }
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
        self.streaming || has_running_tool || self.usage_loading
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
        self.push_user_turn_with_images(text, Vec::new());
    }

    pub fn push_user_turn_with_images(&mut self, text: String, images: Vec<ImageAttachment>) {
        self.prompt_count += 1;
        self.turns.push(Turn::User {
            prompt_index: self.prompt_count,
            text,
            images,
        });
        self.conv_follow_tail = true;
        self.thinking_follow_tail = true;
        self.render_dirty = true;
    }

    pub fn handle_ui_async_event(&mut self, ev: UiAsyncEvent) {
        match ev {
            UiAsyncEvent::UsageLoaded(res) => {
                self.usage_loading = false;
                match res {
                    Ok(data) => {
                        self.usage_data = Some(data);
                        self.usage_error = None;
                        self.usage_fetched_at = Some(Instant::now());
                    }
                    Err(e) => {
                        self.usage_error = Some(e);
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
            UiAsyncEvent::SettingsListRefreshed(res) => match res {
                Ok(()) => {
                    self.reload_agy_settings();
                    self.set_toast(format!(
                        "{} agy settings, up to date",
                        self.agy_settings.specs.len()
                    ));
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
        self.turns.push(Turn::Assistant {
            thinking: String::new(),
            thinking_expanded: expand,
            thinking_started_at: None,
            thinking_duration_ms: 0,
            text: String::new(),
            tool_call_ids: Vec::new(),
            // Replayed history is not live work
            streaming: self.streaming,
        });
        self.turns.len() - 1
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar_open = !self.sidebar_open;
        if self.sidebar_open && !self.show_inspector && !self.show_activity {
            self.show_inspector = true;
            self.show_activity = true;
        }
        self.leave_hidden_sidebar();
    }

    pub fn show_thinking(&mut self) {
        self.sidebar_open = true;
        self.show_inspector = true;
        self.sidebar_tab = SidebarTab::Thinking;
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
    }

    fn leave_hidden_sidebar(&mut self) {
        if self.focus == Focus::Sidebar && !(self.sidebar_open && self.show_inspector) {
            self.focus = Focus::Conversation;
        }
    }

    pub fn begin_prompt(&mut self) {
        self.prompts_in_flight += 1;
        self.streaming = true;
        self.cancelling = false;
        self.working_since.get_or_insert_with(Instant::now);
    }

    /// One prompt was answered, interrupted or failed.
    pub fn end_prompt(&mut self) {
        self.prompts_in_flight = self.prompts_in_flight.saturating_sub(1);
        self.cancelling = false;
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
    }

    /// Tools cut off by an interrupt never report back, so their spinners must be stopped here.
    fn fail_running_tools(&mut self) {
        for t in &mut self.tool_calls {
            if matches!(t.status, ToolStatus::Pending | ToolStatus::InProgress) {
                t.status = ToolStatus::Failed;
            }
        }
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
                    if let SessionUpdate::AgentMessageChunk { content } = update {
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
                self.end_prompt();
                for turn in &mut self.turns {
                    if let Turn::Assistant {
                        streaming,
                        thinking_started_at,
                        thinking_duration_ms,
                        ..
                    } = turn
                    {
                        *streaming = false;
                        if let Some(started) = thinking_started_at.take() {
                            *thinking_duration_ms = started.elapsed().as_millis() as u64;
                        }
                    }
                }
                if interrupted {
                    self.fail_running_tools();
                    self.drop_requests(Some(&session_id));
                    self.turns.push(Turn::Interrupted);
                } else if self.prompts_in_flight == 0 {
                    self.notify_user(if failed {
                        "agy stopped with an error"
                    } else {
                        "agy is done"
                    });
                }
                let last = self.last_sent.take();
                if interrupted || stopped || failed {
                    // Held messages go back to the editor instead of starting agy again
                    let mut back = std::mem::take(&mut self.queued);
                    if result.as_ref().is_err_and(|e| is_sign_in_error(e)) {
                        back.splice(0..0, last);
                    }
                    self.give_back(back);
                }
                match result {
                    Err(_) if interrupted => {}
                    Ok(res) => {
                        if let Some(u) = res.usage {
                            self.total_input_tokens = self.total_input_tokens.max(u.input_tokens);
                            self.total_output_tokens += u.output_tokens;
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
                if !self.usage_loading
                    && self
                        .usage_fetched_at
                        .is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(20))
                    && let Some(tx) = self.ui_tx.clone()
                {
                    let is_demo = self.is_demo;
                    tokio::spawn(async move {
                        let res = fetch_agy_usage(is_demo).await;
                        let _ = tx.send(UiAsyncEvent::UsageLoaded(res));
                    });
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
                let held = std::mem::take(&mut self.queued);
                self.give_back(held);
                self.finished_btw = self.btw.take().map(|b| b.session_id);
                let mut text = format!("{msg}. Press Enter to restart it, or type /doctor.");
                if let Some(e) = self.last_error.take() {
                    text.push_str(&format!("\n{e}"));
                }
                self.turns.push(Turn::Notice(text));
                self.agent_lost = Some(msg);
                self.conv_follow_tail = true;
                self.render_dirty = true;
            }
        }
    }

    fn apply_session_update(&mut self, update: SessionUpdate) {
        match update {
            SessionUpdate::UserMessageChunk { content } => {
                if let Some(Turn::User { text, .. }) = self.turns.last_mut() {
                    text.push_str(&content.text);
                } else {
                    self.push_user_turn(content.text);
                }
                self.render_dirty = true;
            }
            SessionUpdate::AgentThoughtChunk { content } => {
                self.visualizer
                    .push_chunk(&content.text, StreamKind::Thinking);
                let idx = self.ensure_assistant_turn();
                if let Turn::Assistant {
                    thinking,
                    thinking_started_at,
                    thinking_duration_ms,
                    ..
                } = &mut self.turns[idx]
                {
                    if thinking_started_at.is_none() {
                        *thinking_started_at = Some(Instant::now());
                    }
                    if let Some(st) = thinking_started_at {
                        *thinking_duration_ms = st.elapsed().as_millis() as u64;
                    }
                    thinking.push_str(&content.text);
                }
                self.render_dirty = true;
            }
            SessionUpdate::AgentMessageChunk { content } => {
                let kind = if content.text.contains("```") || content.text.contains("fn ") {
                    StreamKind::Code
                } else {
                    StreamKind::Prose
                };
                self.visualizer.push_chunk(&content.text, kind);
                let idx = self.ensure_assistant_turn();
                if let Turn::Assistant {
                    text,
                    thinking_started_at,
                    thinking_duration_ms,
                    ..
                } = &mut self.turns[idx]
                {
                    if let Some(st) = thinking_started_at.take() {
                        *thinking_duration_ms = st.elapsed().as_millis() as u64;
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
            }
            SessionUpdate::ConfigOptionUpdate { config_options } => {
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
        let is_err = status == ToolStatus::Failed;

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

        let cmd_extracted = extract_command_line(&tc);
        let out_snippet = extract_output_snippet(&tc);
        let locations: Vec<String> = tc.locations.iter().map(|l| l.path.clone()).collect();
        let target_hint = cmd_extracted
            .clone()
            .or_else(|| locations.first().cloned())
            .or_else(|| tc.title.clone())
            .or_else(|| tc.name.clone());
        self.visualizer
            .push_tool_event(target_hint.as_deref(), is_err);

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
                if !rec.output_preview.is_empty() && !rec.output_preview.ends_with('\n') {
                    rec.output_preview.push('\n');
                }
                rec.output_preview.push_str(&out_snippet);
                rec.output_preview = truncate_tail(&rec.output_preview, 2000);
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
                started_at: Instant::now(),
                duration_ms,
            });
            self.tool_index.insert(id.clone(), rec_idx);

            let turn_idx = self.ensure_assistant_turn();
            if let Turn::Assistant { tool_call_ids, .. } = &mut self.turns[turn_idx] {
                tool_call_ids.push(id);
            }
        }
        self.render_dirty = true;
    }

    fn upsert_changed_file(&mut self, doc: DiffDocument, tool_call_id: &str) {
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
        // agy sends its own list shortly after the start
        let agy = [
            "goal", "plan", "compact", "learn", "boost", "grill-me", "teamwork", "schedule",
            "browser", "swarm",
        ];
        let aliases = COMMANDS.iter().flat_map(|c| c.aliases);
        for extra in aliases.copied().chain(agy) {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(extra)) {
                names.push(extra.to_string());
            }
        }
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

    /// The open autocomplete popup and its number of entries.
    pub fn active_popup(&mut self) -> Option<(&mut PopupState, usize)> {
        if self.composer.file_popup.active {
            let total = self.filtered_popup_files().len();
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
        self.save_config();
        self.set_toast(if self.config.ui.vim_mode {
            "Vim mode on · Esc for NORMAL"
        } else {
            "Vim mode off"
        });
    }

    pub fn filtered_sessions(&self) -> Vec<&SessionSummary> {
        let q = self.session_query.as_str();
        let mut scored: Vec<(i32, &SessionSummary)> = self
            .session_list
            .iter()
            .filter(|s| !self.deleted_sessions.contains(&s.session_id))
            .filter_map(|s| fuzzy_score(q, s.display_title()).map(|sc| (sc, s)))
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

    pub fn rebuild_conversation_cache(&mut self, width: usize) {
        if !self.render_dirty && self.last_render_width == width {
            return;
        }
        self.last_render_width = width;
        self.render_dirty = false;
        self.rendered_lines.clear();
        self.prompt_line_offsets.clear();
        self.code_blocks.clear();
        self.conv_image_slots.clear();

        if self.turns.is_empty() {
            use ratatui::style::{Modifier, Style};
            use ratatui::text::Span;
            self.rendered_lines.push(Line::default());
            self.rendered_lines.push(Line::from(vec![
                Span::styled(
                    "  ◆ xagy ",
                    Style::default()
                        .fg(self.palette.accent_primary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("connected to {}", self.agent_name),
                    Style::default().fg(self.palette.fg_secondary),
                ),
            ]));
            self.rendered_lines.push(Line::from(Span::styled(
                "  Type a prompt below, use @file to attach context, / for commands, or Ctrl+P to resume a session.",
                Style::default().fg(self.palette.fg_muted),
            )));
            return;
        }

        use ratatui::style::{Modifier, Style};
        use ratatui::text::Span;

        let inner_w = width.saturating_sub(4).max(24);
        let mut next_code_idx = 1usize;
        let valid_cmds = self.known_slash_command_names();

        for turn in &self.turns {
            match turn {
                Turn::User {
                    prompt_index,
                    text,
                    images,
                } => {
                    self.prompt_line_offsets.push(self.rendered_lines.len());
                    self.rendered_lines.push(Line::from(vec![
                        Span::styled(
                            "┃ ".to_string(),
                            Style::default().fg(self.palette.accent_primary),
                        ),
                        Span::styled(
                            format!("YOU #{prompt_index}"),
                            Style::default()
                                .fg(self.palette.accent_primary)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    for img in images {
                        self.rendered_lines.push(Line::from(vec![
                            Span::styled(
                                "┃ ".to_string(),
                                Style::default().fg(self.palette.accent_primary),
                            ),
                            Span::styled(
                                format!("🖼 Img #{} ({}×{})", img.id, img.width, img.height),
                                Style::default()
                                    .fg(self.palette.accent_secondary)
                                    .add_modifier(Modifier::BOLD),
                            ),
                        ]));
                        let line_start = self.rendered_lines.len();
                        let line_height = 6usize;
                        for _ in 0..line_height {
                            self.rendered_lines.push(Line::from(Span::styled(
                                "┃ ".to_string(),
                                Style::default().fg(self.palette.accent_primary),
                            )));
                        }
                        self.conv_image_slots.push(ConvImageSlot {
                            line_start,
                            line_height,
                            image_id: img.id,
                            width: img.width,
                            height: img.height,
                            thumb_rgb: img.thumb_rgb.clone(),
                            png_base64: img.thumb_png_base64.clone(),
                        });
                    }
                    for raw_line in text.lines() {
                        for chunk in wrap_plain(raw_line, inner_w.saturating_sub(2)) {
                            let mut spans = vec![Span::styled(
                                "┃ ".to_string(),
                                Style::default().fg(self.palette.accent_primary),
                            )];
                            spans.extend(highlight_user_line_spans(
                                &chunk,
                                &valid_cmds,
                                self.palette.fg_primary,
                                self.palette.success,
                            ));
                            self.rendered_lines.push(Line::from(spans));
                        }
                    }
                    self.rendered_lines.push(Line::default());
                }
                Turn::Interrupted => {
                    // Sit right under the message that was stopped
                    if self.rendered_lines.last().is_some_and(|l| l.width() == 0) {
                        self.rendered_lines.pop();
                    }
                    self.rendered_lines.push(Line::from(Span::styled(
                        "  ⎿ Interrupted",
                        Style::default()
                            .fg(self.palette.fg_dim)
                            .add_modifier(Modifier::ITALIC | Modifier::DIM),
                    )));
                    self.rendered_lines.push(Line::default());
                }
                Turn::Notice(text) => {
                    for line in text.lines() {
                        for part in wrap_line(line, width.saturating_sub(4)) {
                            self.rendered_lines.push(Line::from(Span::styled(
                                format!("  {part}"),
                                Style::default().fg(self.palette.warning),
                            )));
                        }
                    }
                    self.rendered_lines.push(Line::default());
                }
                Turn::Shell {
                    id,
                    command,
                    cwd,
                    moved_to,
                    output,
                    ok,
                } => {
                    let accent = Style::default().fg(self.palette.accent_primary);
                    self.rendered_lines.push(Line::from(vec![
                        Span::styled("┃ ", accent),
                        Span::styled("YOU", accent.add_modifier(Modifier::BOLD)),
                        Span::styled(
                            format!("  {}", display_path(cwd, width.saturating_sub(8))),
                            Style::default().fg(self.palette.fg_muted),
                        ),
                    ]));
                    for (i, line) in command.lines().enumerate() {
                        for (j, part) in wrap_line(line, width.saturating_sub(5))
                            .into_iter()
                            .enumerate()
                        {
                            let mark = if i + j == 0 { "! " } else { "  " };
                            self.rendered_lines.push(Line::from(vec![
                                Span::styled("┃ ", accent),
                                Span::styled(
                                    mark,
                                    accent.fg(self.palette.warning).add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(part, Style::default().fg(self.palette.warning)),
                            ]));
                        }
                    }
                    let live = match self.shells.iter().find(|t| t.id == *id) {
                        Some(task) if output.is_none() => {
                            let text = task.output.text();
                            let skip = text.lines().count().saturating_sub(8);
                            let mut live: Vec<&str> = text.lines().skip(skip).collect();
                            let time = super::tools::tasks::duration(task.started.elapsed());
                            let state = format!("running for {time} · /tasks can stop it");
                            live.push(&state);
                            live.join("\n")
                        }
                        _ => String::new(),
                    };
                    let arrived = moved_to
                        .as_ref()
                        .map(|m| format!("→ {}", display_path(m, width.saturating_sub(6))));
                    let text = match output.as_deref() {
                        None => live.as_str(),
                        Some("") if arrived.is_some() => arrived.as_deref().unwrap_or(""),
                        Some("") if *ok => "(no output)",
                        Some("") => "(failed without output)",
                        Some(t) => t,
                    };
                    let color = if *ok {
                        self.palette.fg_muted
                    } else {
                        self.palette.error
                    };
                    let total = text.lines().count();
                    for line in text.lines().skip(total.saturating_sub(40)) {
                        for part in wrap_line(line, width.saturating_sub(4)) {
                            self.rendered_lines.push(Line::from(Span::styled(
                                format!("  {part}"),
                                Style::default().fg(color),
                            )));
                        }
                    }
                    self.rendered_lines.push(Line::default());
                }
                Turn::Assistant {
                    thinking,
                    thinking_expanded,
                    thinking_duration_ms,
                    text,
                    streaming,
                    ..
                } => {
                    if !thinking.trim().is_empty() {
                        let secs = *thinking_duration_ms as f32 / 1000.0;
                        let preview: String = thinking
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(inner_w.saturating_sub(32))
                            .collect();
                        let toggle_hint = if *thinking_expanded {
                            "[t] collapse"
                        } else {
                            "[t] expand"
                        };
                        self.rendered_lines.push(Line::from(vec![
                            Span::styled(
                                "◈ Thinking ".to_string(),
                                Style::default()
                                    .fg(self.palette.accent_secondary)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!("({secs:.1}s) "),
                                Style::default().fg(self.palette.fg_muted),
                            ),
                            Span::styled(
                                format!("{preview} "),
                                Style::default().fg(self.palette.thinking_fg),
                            ),
                            Span::styled(
                                toggle_hint.to_string(),
                                Style::default().fg(self.palette.fg_dim),
                            ),
                        ]));
                        if *thinking_expanded {
                            for tline in thinking.lines() {
                                for chunk in wrap_plain(tline, inner_w.saturating_sub(4)) {
                                    self.rendered_lines.push(Line::from(vec![
                                        Span::styled(
                                            "  ┊ ".to_string(),
                                            Style::default().fg(self.palette.thinking_border),
                                        ),
                                        Span::styled(
                                            chunk,
                                            Style::default().fg(self.palette.thinking_fg),
                                        ),
                                    ]));
                                }
                            }
                        }
                        self.rendered_lines.push(Line::default());
                    }

                    if !text.trim().is_empty() || *streaming {
                        let role_badge = if *streaming {
                            "◆ AGY · streaming…"
                        } else {
                            "◆ AGY"
                        };
                        self.rendered_lines.push(Line::from(Span::styled(
                            role_badge.to_string(),
                            Style::default()
                                .fg(self.palette.accent_secondary)
                                .add_modifier(Modifier::BOLD),
                        )));
                        let md = render_markdown(
                            text,
                            inner_w,
                            &self.palette,
                            self.config.ui.show_line_numbers,
                            &self.config.ui.syntax_theme,
                            next_code_idx,
                        );
                        let base_offset = self.rendered_lines.len();
                        for mut cb in md.code_blocks {
                            cb.line_offset += base_offset;
                            next_code_idx = cb.index + 1;
                            self.code_blocks.push(cb);
                        }
                        self.rendered_lines.extend(md.lines);
                        self.rendered_lines.push(Line::default());
                    }
                }
            }
        }
    }
}

fn highlight_user_line_spans(
    line: &str,
    valid_cmds: &[String],
    fg_normal: ratatui::style::Color,
    fg_valid: ratatui::style::Color,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::Span;

    let mut spans = Vec::new();
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < chars.len() {
        let (byte_pos, ch) = chars[i];
        let at_word_start = i == 0 || chars[i - 1].1.is_whitespace();
        if ch == '/' && at_word_start {
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].1.is_ascii_alphanumeric() || matches!(chars[j].1, '-' | '_'))
            {
                j += 1;
            }
            let followed_by_slash = j < chars.len() && chars[j].1 == '/';
            if j > i + 1 && !followed_by_slash {
                let end_byte = if j < chars.len() {
                    chars[j].0
                } else {
                    line.len()
                };
                let cmd_name = &line[byte_pos + 1..end_byte];
                if valid_cmds.iter().any(|c| c.eq_ignore_ascii_case(cmd_name)) {
                    if plain_start < byte_pos {
                        spans.push(Span::styled(
                            line[plain_start..byte_pos].to_string(),
                            Style::default().fg(fg_normal),
                        ));
                    }
                    spans.push(Span::styled(
                        line[byte_pos..end_byte].to_string(),
                        Style::default().fg(fg_valid).add_modifier(Modifier::BOLD),
                    ));
                    plain_start = end_byte;
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }

    if plain_start < line.len() {
        spans.push(Span::styled(
            line[plain_start..].to_string(),
            Style::default().fg(fg_normal),
        ));
    }
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), Style::default().fg(fg_normal)));
    }
    spans
}

fn is_code_or_table_line(trimmed: &str) -> bool {
    if trimmed.starts_with('│')
        || trimmed.starts_with('┌')
        || trimmed.starts_with('├')
        || trimmed.starts_with('└')
        || trimmed.starts_with("──")
    {
        return true;
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && trimmed[digits..].starts_with(" │")
}

fn starts_new_block(trimmed: &str) -> bool {
    const PREFIXES: [&str; 17] = [
        "• ", "- ", "* ", "[✓]", "[ ]", "▌ ", "▸ ", "· ", "◆ ", "◈ ", "┃ ", "▎ ", "┊ ", "✓ ", "✗ ",
        "⋯ ", "$ ",
    ];
    if PREFIXES.iter().any(|p| trimmed.starts_with(p)) {
        return true;
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && trimmed[digits..].starts_with(". ")
}

fn collapse_prose_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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

fn wrap_plain(s: &str, max_w: usize) -> Vec<String> {
    if s.is_empty() {
        return vec![String::new()];
    }
    let w = max_w.max(12);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in s.split_inclusive(char::is_whitespace) {
        let wl = unicode_width::UnicodeWidthStr::width(word);
        if cur_len > 0 && cur_len + wl > w {
            out.push(std::mem::take(&mut cur));
            cur_len = 0;
        }
        cur.push_str(word);
        cur_len += wl;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
