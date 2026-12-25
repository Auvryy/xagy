xagy v0.1.12 adds clean clickable Markdown hyperlinks with OSC 8 terminal links, hover highlighting & URL preview, configurable file/folder link openers, and smart default editor auto-detection.

## Added & Changed

- **Clean clickable Markdown links:** renders `[label](file:///...)`, `[label](https://...)`, inline-code links, bare URLs, and table links cleanly without dumping raw `(file://...)` or `(https://...)` addresses inline.
- **Native OSC 8 terminal hyperlinks:** emits OSC 8 hyperlinks inside synchronized output (clearing stale cells on scroll/modals) so terminals like Kitty, Ghostty, WezTerm, Alacritty, and iTerm2 also provide native link handling.
- **Link hover highlight & target preview:** hovering a link highlights it with a contrast-safe tinted pill + bold underline and shows a browser-style `↗ <target> · click open · right-click copy` preview bar without extra redraws on blank-space mouse moves.
- **Left-click open, right-click copy, drag select:** left-click opens files, folders, web URLs, and `conversation://` links (preserving click-drag text selection); right-click copies the decoded file path (with `:line` anchor) or URL to the clipboard.
- **Configurable `link_opener` & `folder_opener`:** defaults to `"system"` (OS default app via `xdg-open` / `open` / Windows default handler, with headless SSH fallback to an editor), and can be changed in `~/.config/xagy/config.toml` or `/settings` (`Alt+S`) to `"editor"` or any custom command (`nvim`, `code`, `zed`, `yazi`, `ranger`, `kitty nvim`, etc.).
- **Smart default editor detection:** auto-detects installed editors (`antigravity`, `code`, `cursor`, `zed`, `hx`, `nvim`, `vim`, `nano`, etc.) and respects `$VISUAL`, `$EDITOR`, `$GIT_EDITOR`, and `git core.editor` instead of failing when `vi` is absent, launching GUI editors detached without flickering the terminal.
- **CI & cross-platform polish:** fixed Rust 1.101 clippy lints and Windows shell test path handling.

## Install or update

The same command does both.

You need [agy](https://antigravity.google/docs/cli/install).

Linux and macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/Auvryy/xagy/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/Auvryy/xagy/main/install.ps1 | iex
```

Then type `xagy` in your project folder. If something does not work, run `xagy doctor`.

## Good to know

- Tested with agy 1.6.4 on Linux (`--smoke-test`, `doctor`, live ACP handshake, and 220 automated unit + TUI tests).
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- It is used on Linux. On macOS and Windows, the automated tests pass, but a real conversation with agy has not been tested yet. Reports are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
