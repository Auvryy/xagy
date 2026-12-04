<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.png">
    <img src="assets/logo-light.png" alt="xagy" width="440">
  </picture>
</p>

<p align="center"><b>The lighter way to use agy.</b></p>

<p align="center">
  <a href="https://github.com/Auvryy/xagy/actions/workflows/ci.yml"><img src="https://github.com/Auvryy/xagy/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0"></a>
</p>

`xagy` is a terminal client for Google's Antigravity CLI (`agy`). It runs `agy acp` in the background and shows the conversation in a clean, readable layout instead of a wall of text. Your `agy` login, models, MCP servers, skills and chat history keep working as they are.

## Features

- **Readable chat.** Prompts, thinking, answers and code are clearly separated. Code blocks have syntax highlighting and one-key copy.
- **See what agy is doing.** A pulsing line shows `Thinking`, `Running tool` or `Writing` while it works, and disappears when it is done. `Esc` interrupts it.
- **Side panels.** Thinking, tools, changed files and live activity sit next to the chat.
- **Diff view.** Review every file change, unified or side by side.
- **Prompt editor.** Multiple lines, an `@file` picker, a `/` command menu and pasted images with a preview.
- **Vim mode.** Optional and off by default. Type `/vim` to turn it on.
- **Mouse support.** Scroll and click menus, or drag to copy text.
- **Themes.** Built-in presets, your terminal's own colours, or live sync with Caelestia, Matugen or pywal.

## Install

You need [Rust](https://rustup.rs) and a working, signed-in `agy`.

```bash
cargo install --git https://github.com/Auvryy/xagy
```

## Start

```bash
xagy          # open in the current folder
xagy --demo   # try it without agy
xagy --help   # all options
```

## Essential keys

| Key | Action |
| :--- | :--- |
| `Enter` / `Shift+Enter` | Send / new line |
| `Ctrl+Backspace` | Delete the previous word |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo typing |
| `↑` / `↓` | Previous / next sent prompt |
| `/` and `@` | Command menu / file picker |
| `Esc` while agy works | Interrupt (press twice in vim mode) |
| `Tab` | Show or hide the side panels |
| `Alt+1` / `Alt+2` | Show or hide Thinking / Live Activity |
| `Ctrl+P` | Resume a past conversation |
| `Alt+M` | Choose the model |
| `Ctrl+V` | Attach an image from the clipboard |
| `Ctrl+Y` | Copy the latest code block |
| `Ctrl+C` | Interrupt, or quit when idle |

Type `/help` inside the app for the full list.

## Documentation

- [Keybindings and vim mode](docs/keybindings.md)
- [Configuration and themes](docs/configuration.md)
- [Architecture and development](docs/architecture.md)
- [How xagy talks to agy](docs/acp-protocol.md)

## Disclaimer

`xagy` is an independent, unofficial client. It is not affiliated with, endorsed by or sponsored by Google. Google and Antigravity are trademarks of Google LLC.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
