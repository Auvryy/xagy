# `xagy`

```text
▄██▄    ▄██▄   ▄████████▄    ▄████████▄   ███      ███
 ▀███▄▄███▀   ███▀    ▀███  ███▀    ▀███  ▀███▄  ▄███▀
   ▀████▀     ███▄▄▄▄▄▄███  ███    ▄▄▄▄▄    ▀██████▀
   ▄████▄     ███▀▀▀▀▀▀███  ███    ▀▀███      ████
 ▄███▀▀███▄   ███      ███  ███▄    ▄███      ████
▀██▀    ▀██▀  ███      ███   ▀████████▀       ████
```

[![CI](https://github.com/Auvryy/xagy/actions/workflows/ci.yml/badge.svg)](https://github.com/Auvryy/xagy/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A crisp, structured, ultra-readable Terminal TUI client in Rust (`ratatui` + `crossterm`) for **Google Antigravity CLI (`agy`)** over the **Agent Client Protocol (`agy acp`)** — designed for Kitty and modern terminals to eliminate the "wall-of-text" problem.

---

## Features

- **Native `agy acp` Backend:** Spawns `agy acp` over stdio JSON-RPC 2.0 so you keep your existing `agy` authentication, models, MCP servers, skills, rules, and conversation history. Decoupled behind an `AcpBackend` trait so other ACP-compatible agents work too.
- **Structured, Ultra-Readable Conversation Pane:**
  - Clear visual separation between User Prompts (`YOU #N` cards) and Assistant Responses.
  - Collapsible **Thinking** blocks (1-line live summary by default, `[t]` / `Ctrl+T` to expand/collapse).
  - Syntax-highlighted code blocks (`syntect`) with language header, line numbers, and one-key copy (`Ctrl+Y` via OSC 52 + `wl-copy`/`xclip`/`xsel`).
  - Jump between prompts with `[` / `]` (or `Alt+[` / `Alt+]`).
- **Toggleable Right Sidebar (`[Tab]`):**
  - Open by default on wide terminals (`>= 96` columns), showing a live **Tool Calls** (`✓`, `✗`, spinner) and **Changed Files** (`+N -M`) tree.
  - Press `Enter` or `d` to open the inline **Diff Inspector** (`s` toggles Unified vs. Side-by-Side; `n`/`p` cycles files).
  - Includes a compact **Braille Harmonic Pulse Ribbon** (`[v]` cycles `mini` → `full` → `off`) with zero opaque blocks.
- **Multi-line Composer:**
  - Kitty keyboard protocol support (`Shift+Enter` newline, `Enter` send; `Alt+Enter` / `Ctrl+J` fallback).
  - `.gitignore`-aware `@file` fuzzy picker and `/` slash-command menu (live from `agy` + local `/model`, `/mode`, `/theme`, `/new`, `/sessions`, `/help`).
- **Optional Vim Mode (off by default):** `/vim` turns on INSERT / NORMAL / VISUAL editing in the composer with motions, operators, text objects, counts, undo/redo and `.` repeat, plus `gg`/`G`/`Ctrl+D`/`Ctrl+U` in the chat.
- **Mouse Friendly:** Scroll the `/` and `@` menus and every picker with the wheel; click a menu row to choose it.
- **Live Working Pulse:** A pulsing `Thinking` / `Running tool` / `Writing` line with a timer stays under the chat while `agy` works and disappears when it is done.
- **Power & Performance:**
  - Fuzzy session switcher (`Ctrl+P`), interactive tool permission approval modal, and low-CPU event-driven idle loop.
- **3-Tier Readability-First Theming:**
  1. **Tier 1 (`dark`, default):** Minimalist Glacial Mint-Cyan + Frost Silver palette with true **glass transparency (`Color::Reset`)** by default (`[g]` / `Ctrl+G` toggles solid mode).
  2. **Tier 2 (`ansi`):** Terminal-native ANSI 0–15 + `Color::Reset` so Kitty themes (`catppuccin`, `tokyo-night`, etc.) match automatically.
  3. **Tier 3 (`watcher`):** Opt-in live watcher for `caelestia` (`~/.local/state/caelestia/scheme.json`), `matugen`, or `pywal` (`~/.cache/wal/colors.json`) that pulls only 1–2 WCAG contrast-clamped accent colors while keeping body text, code, and diffs strictly legible.

---

## Installation

### From Source (`cargo install`)
```bash
cargo install --git https://github.com/Auvryy/xagy
```

### Pre-built Binaries (GitHub Releases)
Download the latest static archive from [Releases](https://github.com/Auvryy/xagy/releases) and place `xagy` in your `$PATH`.

### Arch Linux (`PKGBUILD`)
```bash
cd packaging/arch
makepkg -si
```

---

## Quick Start

```bash
# Launch connected to your local `agy acp`
xagy

# Try the offline scripted demo (no `agy` subprocess required)
xagy --demo

# Write default config to ~/.config/xagy/config.toml
xagy --init-config

# Use terminal-native ANSI colors (inherits your Kitty theme)
xagy --theme ansi

# Verify live `agy acp` handshake
xagy --smoke-test
```

---

## Configuration (`~/.config/xagy/config.toml`)

```toml
[backend]
command = "agy"
args = ["acp", "--disable-telemetry"]
dangerously_skip_permissions = false
sandbox = false

[theme]
mode = "dark"             # "dark" | "ansi" | "watcher"
glass = true              # true = transparent terminal; false = solid deep-space void
watcher_source = "caelestia" # "caelestia" | "matugen" | "pywal"
# watcher_path = "/path/to/colors.json"

[ui]
sidebar_open = true
sidebar_width_percent = 32
visualizer = "mini"       # "mini" | "full" | "off"
expand_thinking_by_default = false
diff_style = "unified"    # "unified" | "split"
show_line_numbers = true
syntax_theme = "base16-ocean.dark"
vim_mode = false          # or toggle with /vim
```

---

## Keybindings

| Key | Action |
| :--- | :--- |
| `Enter` / `Shift+Enter` | Send prompt / insert newline (Kitty) |
| `@` / `/` | Trigger `@file` fuzzy picker / `/` command menu |
| `Tab` | Toggle Right Sidebar |
| `Alt+1` / `Alt+2` | Show or hide the Thinking / Live Activity panel (works in every mode) |
| `Enter` / `d` | Open inline Diff Inspector (`s` = unified/split, `n`/`p` = next/prev file) |
| `t` / `Ctrl+T` | Expand or collapse Thinking block |
| `Ctrl+Y` | Copy latest code block (OSC 52 + clipboard) |
| `[` / `]` or `Alt+[` / `Alt+]` | Jump to previous / next User Prompt |
| `Ctrl+P` / `/resume` | Fuzzy Session Switcher (`Enter` resume, `Ctrl+N` new) |
| `Shift+Tab` / `/mode` | Cycle agent mode (`Default` / `Accept edits` / `Auto` / `Plan`) |
| `Alt+M` / `m` / `/model` | Searchable 2D Model & quality/Orchestrator tier selector (`1-9`, `↑↓`, `←→`/`Tab`) |
| `v` / `Ctrl+V` | Cycle Braille Harmonic Pulse visualizer (`mini` / `full` / `off`) |
| `g` / `Ctrl+G` | Toggle Glass Transparency vs Solid Deep-Space Void |
| `Esc` / `i` | Switch focus between Composer and Conversation |
| `Esc` (while agy works) | Interrupt agy (press twice in vim mode) |
| `Ctrl+C` | Interrupt agy (or quit when idle) |
| `/vim` | Turn vim keybindings on or off (press `?` in NORMAL for the list) |
| `?` | Show keybindings help modal |

---

## Development & Testing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Disclaimer

`xagy` is an independent, unofficial client. It is not affiliated with, endorsed by or sponsored by Google. Google and Antigravity are trademarks of Google LLC.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
