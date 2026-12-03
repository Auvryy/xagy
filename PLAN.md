# `xagy` — Initial Architecture & Implementation Plan

> A structured, ultra-readable Terminal TUI client in Rust (`ratatui` + `crossterm`) for Google Antigravity CLI (`agy`), designed to feel crisp in Kitty and any modern terminal while solving the "wall-of-text" readability problem of the default `agy` TUI.

---

## 1. Overview & Design Goals

- **Zero-compromise `agy` compatibility:** Spawns `agy acp` (Agent Client Protocol JSON-RPC 2.0 over stdio) as a child process so users keep their existing `agy` authentication, models, MCP servers, skills, rules, and conversation history.
- **Backend-decoupled:** All ACP communication sits behind an `AcpBackend` trait so other ACP-compatible agent binaries can be plugged in via `~/.config/xagy/config.toml`.
- **Structured, scannable layout:** Clear visual separation between User Prompts, collapsible Thinking blocks, Markdown prose, syntax-highlighted Code blocks (`syntect`), a toggleable Right Sidebar for tool calls & changed files, and an inline unified/side-by-side Diff Inspector.
- **Readability-first 3-tier theming:** Works out of the box with a high-contrast dark theme (Tier 1), optionally inherits Kitty/terminal ANSI colors (Tier 2), or watches `caelestia` / `matugen` / `pywal` for 1–2 WCAG contrast-clamped accent colors (Tier 3).
- **Low-CPU idle:** Event-driven async loop that sleeps when idle and the visualizer is off.

---

## 2. Phase 0 Verification Results (`agy acp` 1.5.22 — Verified Live)

Before writing any UI code, we probed `agy acp --disable-telemetry` over stdio and verified the exact JSON-RPC 2.0 wire protocol:

### 2.1 Handshake (`initialize`)
- **Request:**
  ```json
  {
    "jsonrpc": "2.0",
    "id": 1,
    "method": "initialize",
    "params": {
      "protocolVersion": 1,
      "clientCapabilities": {
        "fs": { "readTextFile": false, "writeTextFile": false },
        "terminal": false
      },
      "clientInfo": { "name": "xagy", "version": "0.1.0" }
    }
  }
  ```
- **Observed Response Capabilities:**
  - `protocolVersion`: `1`
  - `agentInfo`: `{ "name": "Antigravity ACP Server", "version": "1.5.22" }`
  - `agentCapabilities`:
    - `loadSession`: `true`
    - `promptCapabilities`: `{ "image": true, "audio": false, "embeddedContext": true }`
    - `sessionCapabilities`: `resume`, `close`, `load`, `list`, `additionalDirectories`
    - `auth.logout`
    - `_meta.antigravity`: `{ "tier": true, "systemPrompt": { "append": true } }`
  - `authMethods`: `oauth-personal`, `oauth-business`, `gemini-api-key`, `agent-platform`

### 2.2 Session Management
- **`session/list`:** `{ "cwd": "..." }` → `{ "sessions": [{ "sessionId", "cwd", "title", "updatedAt" }] }`
- **`session/new`:** `{ "cwd": "...", "mcpServers": [] }` → returns:
  - `sessionId`
  - `models`: `{ "currentModelId", "availableModels": [{ "modelId", "name" }] }`
  - `modes`: `{ "currentModeId", "availableModes": ["default", "accept-edits", "auto", "plan"] }`
  - `configOptions`: `model`, `thought_level`, `mode`
  - `_meta.antigravity.tier`
- **`session/load`:** `{ "sessionId", "cwd", "mcpServers": [] }` → replays full conversation history via `session/update` notifications (`user_message_chunk`, `agent_thought_chunk`, `agent_message_chunk`, `tool_call` with inline diffs) and returns `models`, `modes`, `configOptions`.
- **`session/close`:** `{ "sessionId" }` → `{}`
- **`session/set_mode`:** `{ "sessionId", "modeId" }` → `{}`
- **`session/set_model`:** `{ "sessionId", "modelId" }` → `{}` (emits `config_option_update`)
- **`session/set_config_option` / `session/cancel`:** Supported for thinking-level switching and in-flight turn cancellation.

### 2.3 Prompting & Streaming Notifications (`session/prompt` & `session/update`)
- **Prompt Request:**
  ```json
  {
    "jsonrpc": "2.0",
    "id": 6,
    "method": "session/prompt",
    "params": {
      "sessionId": "...",
      "prompt": [{ "type": "text", "text": "..." }]
    }
  }
  ```
- **Prompt Response:**
  ```json
  {
    "stopReason": "end_turn",
    "usage": {
      "inputTokens": 14463,
      "outputTokens": 84,
      "cachedReadTokens": 10191,
      "cachedWriteTokens": 0,
      "thoughtTokens": 36,
      "totalTokens": 24738
    }
  }
  ```
- **Observed `session/update` variants (`params.update.sessionUpdate`):**
  - `user_message_chunk` — `{ content: { type: "text", text } }`
  - `agent_thought_chunk` — `{ content: { type: "text", text } }`
  - `agent_message_chunk` — `{ content: { type: "text", text } }`
  - `tool_call` / `tool_call_update` — `{ toolCallId, name, args, status, kind, title, locations, rawInput, rawOutput, content }`
    - For file edits (`edit_file`, `write_file`), `content` includes `{ type: "diff", path, oldText, newText }`, enabling instant native diff rendering without re-reading disk.
  - `available_commands_update` — live slash commands (`goal`, `compact`, `schedule`, `browser`, `plan`, `grill-me`, `teamwork`, `learn`, `boost`, plus installed skills)
  - `config_option_update` — updated `model` / `thought_level` / `mode`
  - `session_info_update` — live session `title` updates
  - `usage_update` — `{ used, size }` (context window usage vs `1048576` max)

### 2.4 Permission Prompts (`session/request_permission`)
- Server-to-client JSON-RPC request (contains both `id` and `method: "session/request_permission"`).
- Client responds with `{ "jsonrpc": "2.0", "id": <req_id>, "result": { "outcome": { "outcome": "selected", "optionId": "..." } } }` or `{ "outcome": { "outcome": "cancelled" } }`.

---

## 3. Planned Crate & Module Architecture

```text
xagy/
├── Cargo.toml
├── LICENSE-MIT
├── LICENSE-APACHE
├── PLAN.md
├── README.md
├── packaging/
│   └── arch/
│       └── PKGBUILD
└── src/
    ├── main.rs                 # CLI args (clap), terminal setup/teardown, async event loop
    ├── config/
    │   └── mod.rs              # ~/.config/xagy/config.toml (backend, theme, ui, keybindings)
    ├── acp/
    │   ├── mod.rs
    │   ├── r#trait.rs          # Decoupled AcpBackend trait + BackendEvent stream
    │   ├── protocol.rs         # Serde types for ACP JSON-RPC 2.0 requests/responses/updates
    │   ├── stdio.rs            # Child process spawner (agy acp) + async stdin/stdout JSON-RPC
    │   └── mock.rs             # Deterministic mock backend for unit & TUI snapshot tests
    ├── theme/
    │   ├── mod.rs              # 3-tier theme resolution & live hot-reload
    │   ├── palette.rs          # Semantic tokens (bg, scrim, surface, fg, accent, diff, syntax)
    │   ├── contrast.rs         # WCAG relative luminance & contrast clamping
    │   └── watcher.rs          # Opt-in notify watcher for caelestia / matugen / pywal
    ├── app/
    │   ├── mod.rs
    │   ├── state.rs            # Conversation turns, thoughts, tool calls, diffs, scroll, focus
    │   ├── events.rs           # Unified AppEvent (Input, Tick, Acp, ThemeReload)
    │   ├── actions.rs          # Pure state transitions & keybinding dispatch
    │   └── sessions.rs         # Session list cache & fuzzy search
    ├── markdown/
    │   ├── mod.rs
    │   ├── parser.rs           # Streaming-friendly Markdown block parser (pulldown-cmark)
    │   └── highlight.rs        # syntect code block highlighting + theme mapping
    ├── diff/
    │   └── mod.rs              # Unified & side-by-side diff builder (similar)
    ├── visualizer/
    │   ├── mod.rs
    │   ├── engine.rs           # Token velocity, spectral shares, Gargantua physics (from agy-pulse)
    │   └── gargantua.rs        # Braille gravitational-lensing & accretion shader (mini / full)
    └── ui/
        ├── mod.rs
        ├── layout.rs           # Responsive panes (Main, Right Sidebar, Composer, Modals)
        ├── header.rs           # Top HUD: session title, model/mode pills, context & tok/s
        ├── conversation.rs     # User/Assistant blocks, collapsible thinking, code blocks
        ├── sidebar.rs          # Tool-call & changed-files tree + compact visualizer slot
        ├── diff_inspector.rs   # Inline unified / side-by-side diff viewer
        ├── composer.rs         # Multi-line editor, Kitty Shift+Enter, @file & /command popups
        ├── modals.rs           # Ctrl+P session switcher, permission approval, help overlay
        └── clipboard.rs        # OSC 52 + system clipboard integration
```

---

## 4. UI Layout, Keybindings & Readability Spec

### 4.1 Screen Layout
```text
┌─ xagy · Rust Ratatui TUI For Agy ──── [Gemini 4 Neon · High] [Default] 12k/1.0M · 84 t/s ─┐
│                                                      │ ▾ Tool Calls & Files [Tab]        │
│  ▎ YOU                                               │   ✓ run_command  echo xagy_ok     │
│  Explain how ACP streaming works.                    │   ✓ edit_file    src/acp/stdio.rs │
│                                                      │   ⠋ cargo test   running...       │
│  ◈ Thinking (3.2s · 412 tok) [t] expand              │                                   │
│                                                      │ ▾ Changed Files                   │
│  ◆ AGY                                               │   M src/acp/stdio.rs (+24 -6)     │
│  ACP streams updates via `session/update`:           │   A src/theme/contrast.rs (+88)   │
│                                                      │                                   │
│  ┌─ rust ────────────────────────── [Ctrl+Y] copy ─┐ │ ── Gargantua [v] ──────────────── │
│  │ 1 │ pub enum SessionUpdate {                    │ │      ·. ⠔⠊⠉⠁⠢ .               │
│  │ 2 │     AgentThoughtChunk(TextContent),         │ │     ⠁ ⢀⣴⣿⣿⣷⣄ ⠁             │
│  │ 3 │ }                                           │ │     ⠈ ⠸⠿⣿⣿⠿⠋ ⠂             │
│  └───┴─────────────────────────────────────────────┘ │                                   │
├──────────────────────────────────────────────────────┴───────────────────────────────────┤
│ > Refactor @src/acp/stdio.rs to handle cancel                                            │
│ [Enter] send · [Shift+Enter] newline · [@] file · [/] cmd · [Ctrl+P] sessions · [?] help │
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

### 4.2 Core Interactions & Keybindings
- **Conversation Navigation:**
  - `j`/`k` or `Up`/`Down`, `PageUp`/`PageDown`, `g`/`G`: Smooth scrolling (auto-follow tail during streaming unless user scrolls up).
  - `[` / `]`: Jump to previous / next User Prompt.
  - `t`: Toggle collapse/expand on focused/latest Thinking block (1-line live summary by default).
  - `Ctrl+Y`: Copy focused/latest code block (or selected message) via OSC 52 + clipboard.
- **Sidebar & Diff Inspector:**
  - `Tab`: Toggle Right Sidebar (tool-call & changed-files tree).
  - `Enter` / `d`: Open inline Diff Inspector for the selected tool call or changed file.
  - `s`: Toggle Unified vs. Side-by-Side diff mode inside Diff Inspector; `Esc` closes.
  - `v`: Cycle Gargantua visualizer (`off` → `mini` sidebar slot → `full-screen` overlay → `off`).
- **Composer & Pickers:**
  - `Enter`: Send prompt (when composer focused).
  - `Shift+Enter` (Kitty keyboard protocol, plus `Alt+Enter` / `Ctrl+J` fallback): Insert newline.
  - `@`: Trigger `.gitignore`-aware fuzzy `@file` picker.
  - `/`: Trigger slash-command menu (merges live `available_commands_update` from `agy` with local commands `/model`, `/mode`, `/theme`, `/clear`, `/help`).
- **Global Power Controls:**
  - `Ctrl+P`: Fuzzy session switcher (`session/list` + `session/load` / `session/new`).
  - `Ctrl+C`: Cancel active generation (`session/cancel`) if streaming, or prompt/quit when idle.
  - `Esc`: Close active modal / unfocus composer.

---

## 5. 3-Tier Readability-First Theming

Configured in `~/.config/xagy/config.toml` under `[theme]`:

1. **Tier 1 (`mode = "dark"`, Default):**
   - Built-in high-contrast dark palette (`#0B0D12` surface, `#E6EAF2` body text, `#9AA4B8` muted, `#F5B041` amber accent, `#6AD3FF` info, `#4FD69C` diff add, `#FF6B6B` diff del).
   - Optional `scrim = true` / `background = "none"` support so transparent Kitty windows keep crisp contrast.
2. **Tier 2 (`mode = "ansi"`):**
   - Uses `Color::Reset` for backgrounds and terminal palette indices `0–15` for accents/syntax/diffs so Kitty themes (`catppuccin`, `tokyo-night`, `gruvbox`, etc.) match automatically with zero configuration.
3. **Tier 3 (`mode = "watcher"`):**
   - Opt-in `notify` watcher supporting:
     - `caelestia`: `~/.local/state/caelestia/scheme.json` (uses `colours.primary` / `colours.secondary`)
     - `matugen`: configurable JSON output path
     - `pywal`: `~/.cache/wal/colors.json`
   - Pulls **only 1–2 accent colors** and runs them through a WCAG contrast-clamping function (`contrast.rs`) against the background, while keeping body prose, code blocks, and diffs strictly legible.

---

## 6. Phased Implementation Roadmap

- **Phase 0 — `agy acp` Protocol Verification** *(Complete)*
  - Verified `initialize`, `session/list`, `session/new`, `session/load`, `session/close`, `session/set_model`, `session/set_mode`, `session/prompt`, `session/update` variants, inline diffs, and `session/request_permission`.
- **Phase 1 — Foundation, Config, Theme & Decoupled ACP Client**
  - Initialize Cargo project (`tokio`, `ratatui`, `crossterm`, `serde`, `serde_json`, `toml`, `pulldown-cmark`, `syntect`, `similar`, `nucleo-matcher`, `ignore`, `notify`, `clap`, `anyhow`, `unicode-width`).
  - Implement `config::Config`, 3-tier `theme` engine with WCAG contrast clamping, `AcpBackend` trait, `StdioAcpBackend`, and `MockAcpBackend` unit tests.
- **Phase 2 — Core TUI, Markdown/Code Rendering & Composer**
  - Implement main layout, top HUD, conversation pane with User/Assistant separation, collapsible Thinking blocks, `syntect` code blocks with line numbers + `Ctrl+Y` copy, multi-line composer with Kitty keyboard protocol, `@file` fuzzy picker, `/` command menu, and low-CPU event-driven loop.
- **Phase 3 — Sidebar, Diff Inspector, Permissions & Session Switcher**
  - Implement toggleable Right Sidebar (`[Tab]`), unified & side-by-side Diff Inspector (`Enter`/`d`/`s`), `session/request_permission` interactive modal, `Ctrl+P` fuzzy session switcher, and `[` / `]` prompt jumping.
- **Phase 4 — Gargantua Visualizer & Tier 3 Accent Watcher**
  - Port and adapt the Gargantua Braille shader from `agy-pulse` into `[v]` (`off` / `mini` / `full`) driven directly by ACP token/tool events, plus live `notify` reload for `caelestia` / `matugen` / `pywal`.
- **Phase 5 — Testing, Docs & Community Packaging**
  - Add `ratatui::backend::TestBackend` UI snapshot tests, dual `MIT` / `Apache-2.0` license files, `README.md` with keybindings and config reference, GitHub Actions CI + static release binary workflow, `cargo install` metadata, and Arch Linux `PKGBUILD`.

---

## 7. Decisions to Confirm Before Starting Phase 1

1. **License:** Dual `MIT OR Apache-2.0` (standard Rust ecosystem)?
2. **Default Visualizer State:** Start with visualizer `off` (lowest CPU, press `[v]` for `mini` / `full`) or `mini` in the sidebar?
3. **Default Sidebar State:** Auto-open Right Sidebar when terminal width `>= 120` columns (toggleable anytime with `[Tab]`), or closed by default?
