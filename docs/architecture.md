# Architecture and development

xagy is a terminal client for Google's Antigravity CLI (`agy`), written in Rust with ratatui and crossterm. It runs `agy acp` as a child process, sends prompts to it and draws the streamed answer, thinking, tool calls and diffs. agy does the actual work; xagy is only the interface.

The protocol is described in [acp-protocol.md](acp-protocol.md).

## Overview

```text
 keys, mouse, paste                         agy acp (child process)
        |                                        ^         |
        v                                        |         v
 app/actions.rs  ---- AcpBackend trait ---->  acp/stdio.rs
        |                                                  |
        | changes                                          | BackendEvent
        v                                                  v
 app/state.rs (AppState)  <--- handle_backend_event --- main.rs loop
        |
        v
 ui::draw  -->  terminal
```

All state lives in one `AppState`. Only the event loop and the functions it calls change it. Background tasks report back through channels.

## Module map

| Path | Contents |
| :--- | :--- |
| `src/main.rs` | Command line options, startup, event loop, terminal setup and cleanup |
| `src/lib.rs` | Library root, so the tests can use the modules |
| `src/config/mod.rs` | `Config` and its enums, default values, the default TOML, load and save |
| `src/acp/backend.rs` | `AcpBackend` trait and `BackendEvent` |
| `src/acp/protocol.rs` | Types for ACP messages |
| `src/acp/stdio.rs` | Real backend: child process and JSON-RPC |
| `src/acp/mock.rs` | Scripted offline backend |
| `src/acp/agy_api.rs` | Calls to the local server that agy starts |
| `src/app/state.rs` | `AppState`, the composer buffer, backend events, slash command list |
| `src/app/transcript.rs` | The chat as rows, cached for each turn |
| `src/app/actions.rs` | Key, mouse and paste handling |
| `src/app/send.rs` | Sending and holding prompts, opening and leaving conversations |
| `src/app/requests.rs` | Permission requests and questions from agy |
| `src/app/panel.rs` | The list dialog that most commands use: selection, filter, text field, keys |
| `src/app/tools/` | One file for each command with a panel, such as `/rewind`, `/tasks` and `/settings` |
| `src/app/keymap.rs` | Shortcuts the user can change |
| `src/app/shell.rs` | Running and stopping `!command` |
| `src/app/status.rs`, `status_script.rs` | Parts of the top line and window title, and the user's own command for them |
| `src/app/speed.rs` | Tokens per second |
| `src/app/commands.rs` | List of slash commands |
| `src/app/run_command.rs` | What the slash commands do, `/btw` |
| `src/app/activity.rs` | Counts the messages of each day from agy's saved conversations |
| `src/app/session_list.rs` | Favorites and times in the session list |
| `src/app/delete_sessions.rs` | Deleting conversations from the session list |
| `src/app/question.rs` | Answering questions from agy |
| `src/app/agy_settings.rs` | List of agy settings, reading and writing `settings.json` |
| `src/setup.rs` | Connecting, `doctor`, `login` and `logout` |
| `src/app/editing.rs` | Common editing keys, such as `Ctrl+Backspace`, for the composer and the filter boxes |
| `src/app/vim.rs` | Vim editing for the composer, and the undo history for both modes |
| `src/app/models.rs` | Model grouping and filtering, last used model, orchestrator settings |
| `src/app/agy_data.rs` | Finding and running `agy`, `agy usage`, deleting conversations |
| `src/app/files.rs` | Workspace file index and fuzzy matching |
| `src/markdown/parser.rs` | Markdown to styled lines, code boxes, tables |
| `src/markdown/highlight.rs` | Syntax highlighting with syntect |
| `src/diff/mod.rs` | Unified and split diffs from old and new text |
| `src/theme/palette.rs` | `ThemePalette`, presets, reading accent colors from other tools |
| `src/theme/contrast.rs` | Color parsing, blending and contrast |
| `src/theme/watcher.rs` | File watcher for live theme sync |
| `src/ui/layout.rs` | `draw`, the entry point for every frame, and shared drawing helpers |
| `src/ui/header.rs` | Top line: status dot, toast, model, mode, context use |
| `src/ui/conversation.rs` | Chat pane and the working line |
| `src/ui/composer.rs` | Prompt input, attachments, `/` and `@` menus, bottom hints |
| `src/ui/sidebar.rs` | Thinking, Tools and Files tabs, Live Activity |
| `src/ui/diff_inspector.rs` | Diff view |
| `src/ui/panel.rs` | Drawing the panels of `src/app/tools/` |
| `src/ui/requests.rs` | Permission dialog |
| `src/ui/modals.rs` | The other dialogs |
| `src/ui/welcome.rs` | Welcome screen with the logo |
| `src/ui/activity.rs` | Activity graph on the welcome screen |
| `src/ui/clipboard.rs` | Clipboard, image decoding, Kitty graphics output |
| `tests/tui_tests.rs` | Interface tests |

## Event loop

`run_event_loop` in `src/main.rs` waits for one of these with `tokio::select!`:

| Input | Source |
| :--- | :--- |
| Keys, mouse, paste, resize | crossterm `EventStream` |
| `BackendEvent` | The backend. Everything already queued is handled before the next draw. |
| Theme file changed | `AccentWatcher` |
| `UiAsyncEvent` | Background `agy` and shell commands, and the file list for the `@` menu |
| Timer | See below |

**Redraw.** Each input that can change the screen sets `dirty`. The next pass of the loop draws one frame and clears it. Theme changes only count in watcher mode.

**Timer.** The sleep is chosen on every pass:

- 36 ms while `AppState::is_animating()` is true.
- Until the toast expires, if one is showing.
- 300 seconds otherwise.

A timer tick sets `dirty` only while animating or when a toast has expired, so an idle app does not redraw.

`is_animating()` is true while a prompt runs, a tool is unfinished or usage data is loading. It is false while the `/` or `@` menu or any dialog except `/usage` is open. Backend events still redraw then.

**Synchronized output.** Each frame is wrapped in `ESC[?2026h` and `ESC[?2026l`. Terminals that support it show the frame, the images and the cursor shape at once, without tearing.

**Kitty images.** Drawing code does not write images. It adds entries to `AppState::kitty_placements`. After the frame, the loop compares ids and positions with the last ones. If they changed, or after a resize, it clears all images and sends them again. `supports_kitty_graphics()` checks environment variables for Kitty, Ghostty and WezTerm. Other terminals get half-block characters.

**Waiting in handlers.** Key handlers are async and the loop waits for them. `start_prompt` and `cancel` return at once, but `session/list`, `session/load`, `session/new`, `session/set_model` and `session/set_mode` block the interface until agy answers. Run slow work in a task and report through `ui_tx`, as `AppState::refresh_usage` does.

**Jobs.** Work that needs the normal terminal, such as opening agy or an editor, or a new connection, is put in `AppState::job`. The loop then drops the `EventStream`, restores the terminal, runs `run_job` and sets everything up again. Do not call `Terminal::clear` after that: it asks for the cursor position, which fails right after an `EventStream` was dropped.

**Cleanup.** `restore_terminal` and the panic hook both undo the terminal setup. Change them together with `setup_terminal`.

## From prompt to answer

1. `handle_key_event` passes `Enter` to `handle_composer_key`, which calls `submit_composer`.
2. Commands in `commands.rs` go to `run_command::execute`. Unknown commands open a dialog. Everything else is a prompt, or is held if agy is working and its `queuedMessages` setting says so.
3. `send.rs` adds a `Turn::User`, calls `begin_prompt` and then `backend.start_prompt`.
4. `StdioAcpBackend` writes the request and returns. A task waits for the response.
5. agy streams `session/update` messages. The stdout reader turns them into `BackendEvent::SessionUpdate`.
6. The loop calls `AppState::handle_backend_event`, then `apply_session_update`. Text goes into the last `Turn::Assistant`, which is created when needed. Tool calls go through `upsert_tool_call`, which also updates `changed_files`.
7. The response becomes `PromptFinished`. It calls `end_prompt`, closes the open turns, adds token counts and, after an interrupt, adds `Turn::Interrupted`.

A permission request or a question opens a dialog. It comes first in `handle_key_event`, so it gets every key until it is answered.

### Order of key handling

`handle_key_event` checks in this order:

1. Vim spellings of common keys (`translate_vim_key`)
2. Permission or question dialog
3. Global `Ctrl` and `Alt` shortcuts
4. The open dialog
5. `Esc` to interrupt, then `Shift+Tab`
6. Vim scrolling, when the composer is not focused
7. Diff view
8. Composer: open menu first, then vim, then normal editing
9. Chat and side panel

## Rendering

`ui::draw` draws the header, the main pane, the side panel, the composer and the open dialog, in that order. The side panel needs at least `SIDEBAR_MIN_WIDTH` (96) columns.

Drawing takes `&mut AppState`. It clamps scroll positions and stores the rectangles that mouse handling uses later. It also copies the screen cells, which is how dragging can select and copy text.

### Conversation cache

Markdown and syntax highlighting are too slow to repeat on every frame. `AppState::update_transcript` in `src/app/transcript.rs` renders each turn into a `Part` and keeps it. The key is a hash of everything that changes how the turn looks, so while agy writes, only the last turn is rendered again. Only the visible rows are drawn. The text is at most 98 columns wide.

`Transcript` also knows where the prompts, images and code blocks are, for jumping, drawing and `Ctrl+Y`. Each row says how it joins the next one, so copied text has the line breaks of the original.

**Set `render_dirty = true` after changing anything the chat shows**, such as turns, colors or line numbers.

An unfinished code block is closed temporarily (`balance_streaming_fences`), so it is highlighted while it streams.

## Working state

These fields in `AppState` say whether agy is busy:

| Field | Meaning |
| :--- | :--- |
| `prompts_in_flight` | Prompts sent but not finished. A second prompt can be sent while the first runs. |
| `streaming` | True while at least one is in flight |
| `working_since` | Start time, for the timer and the pulse |
| `cancelling` | An interrupt was sent and is not confirmed yet |
| `esc_armed_at` | First of the two `Esc` presses in vim mode. The second must follow within 2 seconds. |

- `begin_prompt` adds one and starts the timer if it is not running.
- `end_prompt` removes one. At zero, `stop_working` resets all five fields. It also runs when the session changes or the backend exits.
- An interrupt or a lost backend marks unfinished tools as failed. Otherwise their spinners would never stop.

`activity_label` picks the word to show, in this order: `Stopping`, `Running tool`, `Thinking`, `Writing`, `Working`.

`render_working_line` draws it under the chat with the elapsed time. It shows only while `streaming` is true, so a missing line means agy is done. The pulse is computed from `working_since` with `pulse_level` and `pulse_style`. The header dot uses the same two functions.

Replayed history does not count as work, because new turns copy `streaming` from the app.

## Vim engine

`src/app/vim.rs` edits the composer only. It is off unless `ui.vim_mode` is set. Scrolling keys outside the composer are in `handle_vim_view_key` in `src/app/actions.rs`.

**Flat buffer.** The composer stores lines plus a row and column. A vim command loads them into `Buf`, one `Vec<char>` with a single cursor offset, works on that and writes the result back. Motions return a target offset and a kind (exclusive, inclusive or linewise). `operate` applies `d`, `c` or `y` between two offsets.

**Actions.** `handle_key` returns a `VimAction` for things the buffer cannot do, such as sending the prompt, recalling history or scrolling the chat. `handle_vim_composer_key` in `src/app/actions.rs` carries them out.

**Undo.** Undo and redo are stacks of snapshots (text and cursor), limited to 200 undo steps. A normal mode change is one step. Everything typed between entering and leaving insert mode is one step. Outside vim mode, `checkpoint` saves a step before each edit and groups the letters of a word.

**Repeat.** `.` replays keys. Each command is recorded from its first key, including text typed in insert mode up to `Esc`. If it changed the text, it becomes `last_change`, and `.` feeds those keys in again. Edits that keys cannot reproduce, such as a paste, a menu choice or a visual mode change, call `drop_recording`. They keep the previous `last_change`.

## Themes

`ThemePalette::from_config` builds the palette for one of three modes:

| Mode | Colors |
| :--- | :--- |
| `dark` | A built-in preset. Presets differ only in their two accent colors. |
| `ansi` | The terminal's own 16 colors |
| `watcher` | The preset, with accents from Caelestia, Matugen or pywal |

Accents from other tools are adjusted by `ensure_contrast` until they are readable. If the file is missing or cannot be parsed, the preset accents stay.

With `glass` on, backgrounds are `Color::Reset`, so a transparent terminal shows through. ANSI mode always does this. Drawing code must take colors from the palette. Where it blends RGB values, it needs a separate path for `is_ansi`.

`AccentWatcher` watches the folder of the theme file, because these tools often replace the file instead of writing to it. It is restarted when a new theme is applied in the theme picker.

## Mock backend and tests

`MockAcpBackend` implements `AcpBackend` without a process:

- `load_session` replays a short sample conversation.
- `start_prompt` streams thinking, a tool call and an answer.
- A prompt containing the word `permission` also opens the permission dialog. The mock does not wait for the answer.
- `cancel` ends the turn with `stopReason: "cancelled"`.

`tests/tui_tests.rs` uses it with ratatui's `TestBackend`. The tests send real key and mouse events to the handlers, draw a frame and check the state or the text on screen. Unit tests sit in the module they test.

`AppState::new` points at the user's real files. In tests, set `config_save_path`, `last_model_path`, `favorites_path` and `orch_settings_path` to `None` or a temporary file, as `setup_demo_app` does.

## Where to change things

| Change | Places |
| :--- | :--- |
| Slash command | `COMMANDS` in `src/app/commands.rs` (menu, highlighting and aliases); `execute` in `src/app/run_command.rs`; for a panel also a file in `src/app/tools/` and a variant of `Tool`. The help dialog lists all commands by itself. A test checks that every command does something. |
| xagy config option | The struct, its `Default` and `default_toml` in `src/config/mod.rs`; the code that reads it; optionally a flag in `Cli` in `src/main.rs` |
| xagy row in `/settings` | `panel` and `handle_key` in `src/app/tools/settings.rs` |
| Saving an xagy row | Call `save_config` after the change. It writes only the values that differ from the last save, except those set by command line flags. A new flag that overrides a config value must be handled there too. |
| agy setting | `assets/agy-settings.json`. If it only changes agy's own screen, also `AGY_SCREEN_ONLY` in `src/app/agy_settings.rs`. |
| Theme preset | `ThemePreset` (variant, `ALL` and its length, `label`, `tagline`) and the comment in `default_toml` in `src/config/mod.rs`; `preset_accents` in `src/theme/palette.rs`. A test checks the contrast. |
| Theme sync source | `WatcherSource` in `src/config/mod.rs`; `extract_accents` in `src/theme/palette.rs`; `ThemeCategory` and `open_theme_picker` in `src/app/state.rs`; the category rows and titles in `render_theme_picker` in `src/ui/modals.rs`; the category numbers in `handle_theme_picker_key` in `src/app/actions.rs` |
| Keybinding | The right step of `handle_key_event` in `src/app/actions.rs`; `ACTIONS` in `src/app/keymap.rs`, so it can be changed; `HELP` in `src/ui/modals.rs`; the bottom hints in `render_composer` in `src/ui/composer.rs` if it is important |
| Vim key | `normal_key`, `visual_key` or `motion` in `src/app/vim.rs`, and its tests; `VIM_HELP` in `src/ui/modals.rs`. |
| Editing key | `handle_key` in `src/app/editing.rs`, and its tests. The normal prompt, vim insert mode and `.` all use it. |
| Dialog | `ActiveModal` in `src/app/state.rs`; `render_modal` in `src/ui/modals.rs`; the dialog step of `handle_key_event` and the wheel and click code in `handle_mouse_event` in `src/app/actions.rs` |
| ACP update | `SessionUpdate` in `src/acp/protocol.rs`; `apply_session_update` in `src/app/state.rs` |
| ACP request | `AcpBackend` in `src/acp/backend.rs`; `src/acp/stdio.rs`; `src/acp/mock.rs` |

Also update the user documentation: `README.md` for essential keys, [keybindings.md](keybindings.md) and [configuration.md](configuration.md).

## Development

You need a recent stable Rust toolchain (edition 2024). These are the checks CI runs:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Ways to run it:

```bash
cargo run -- --demo                              # offline, with the mock backend
cargo run -- --snapshot --width 130 --height 36  # print one frame as plain text and exit
cargo run -- --smoke-test                        # handshake with the real agy, then exit
```

- `--snapshot` draws the welcome screen of an empty session, without colors.
- `--smoke-test` needs an installed, signed-in `agy`. It opens and closes a session.
- `--demo` does not start agy. It reads your xagy config but writes nothing.

### CI and releases

`.github/workflows/ci.yml` runs the three checks on Linux, macOS and Windows for pushes and pull requests to `main`. It also runs the install scripts.

`.github/workflows/agy-changes.yml` runs every Monday. It compares Google's published settings and commands with xagy and opens an issue if something is new. Run it yourself with `python3 .github/agy-changes.py`. After checking a new agy version by hand, raise `TESTED_AGY` in `src/setup.rs`.

`.github/workflows/release.yml` publishes a release when a tag starting with `v` is pushed. Changes to the file itself, or starting it by hand, only build the archives. It does not run the tests, so wait for CI first. To release:

1. Set the new version in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and set `pkgver` in `packaging/arch/PKGBUILD`. Write `.github/release-notes.md`.
2. Merge to `main` and wait for CI.
3. Push the tag, for example `git tag v0.2.0 && git push origin v0.2.0`.

The workflow builds for Linux (x86_64 and arm64, musl), macOS (Apple silicon and Intel) and Windows x86_64. When all of them are ready, one job checks them and publishes the release with an archive and a `.sha256` file for each. The install scripts use them when they are not run from a clone.

### Arch package

`packaging/arch/PKGBUILD` builds from the source archive of the tag `v$pkgver`, so the tag must exist first. Then update `sha256sums` with `updpkgsums`. It uses `cargo fetch --locked`, so keep `Cargo.lock` committed.
