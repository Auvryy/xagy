xagy v0.1.11 brings major parity with `agy` 1.6.4: multi-mode `/diff` with inline comments, `Tab` amend-on-reject for approvals, `@conversation:` mentions, `Ctrl+B` shell backgrounding, per-category `/context` breakdown, interactive `/mcp` and `/plugins` panels (with hook review), Mermaid diagrams in `/artifact`, and new startup CLI flags.

## Added & Changed

- **Multi-mode `/diff` & inline comments:** switch between **All Changes (`1`)**, **Per Turn (`2`)**, and **Commit Tree (`3`)** (cycle with `m`, step turns/commits with `[` / `]`), load uncommitted git diffs directly in the inspector, add inline comments with `c`, and send formatted diff reviews with `S`.
- **Permission approval `Tab` amend-on-reject:** press `Tab` on any permission/file-edit approval dialog to open a multi-line feedback box (`Shift+Enter` for newline, `Enter` to reject and send feedback to `agy`).
- **`@conversation:` mentions & headless filter:** type `@conversation:` (or select `conversation:` from `@`) to autocomplete past conversations into the prompt; honors `showHeadlessSessions` in `/resume` while keeping exact session ID lookups and excluding unresumed headless runs from `@conversation:`.
- **`Ctrl+B` background shell:** press `Ctrl+B` while a `!command` is running to move it to the background (`/tasks` shows a `bg` badge and live output) without breaking `Ctrl+B` cursor movement when idle.
- **Per-category `/context` breakdown:** displays estimated token usage and percentages across System/tools/skills, User prompts & media, Assistant replies, Tool calls & shell output, and Free space, plus auto-compact ceiling and touched files.
- **Interactive `/mcp` & `/plugins` panels:** toggle, refresh, remove, and edit MCP servers in `/mcp`; toggle, install, validate, and uninstall plugins in `/plugins`, with an explicit `y`-only hook-review confirmation screen before enabling plugins with hooks (matching `agy 1.6.4`).
- **Mermaid diagrams in `/artifact`:** renders fenced `mermaid` flowcharts and sequence diagrams natively as Unicode box diagrams (toggle raw source with `m`).
- **Startup CLI flags:** added `--project <ID|NAME>`, `--new-project <NAME>`, `--settings <JSON_OR_PATH>` (session-only, never saved), and `--remote-control`.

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

- Tested with agy 1.6.4 on Linux (`--smoke-test`, `doctor`, live ACP handshake, and 213 automated unit + TUI tests).
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- It is used on Linux. On macOS and Windows, the automated tests pass, but a real conversation with agy has not been tested yet. Reports are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
