xagy is now synced with `agy` 1.5.30–1.6.1, adding per-turn `/fork`, `autoReview` escalation details, multimodal audio/video/PDF attachments, live `usageIndicators`, `/diff` path and content filters, inline `<agent-embed>` HTML rendering, OSC 9;4 terminal progress, and native `agy login` / `agy logout` delegation.

## Changed

- **`agy` 1.5.30–1.6.1 sync & ACP upgrades:** per-turn `/fork` (`/fork pick` and `/fork <n>` using `messageId`), `autoReview` escalation details in permission dialogs and sidebar, child-agent `Waiting` status routing, `PromptResult` `_meta.antigravity.turnUsage`, `Scope::Terminal` permission notes, and `/credentials` (`/creds`) upstream sync (Closes #2).
- **Multimodal attachments:** attach audio, video, and PDF files (up to 20 MB) alongside images via `/attach <file>` or `Ctrl+V` file paths, with composer media chips, transcript badges, and `"(attached media)"` labels in `/rewind` and `/fork`.
- **Quota edge cases & live `usageIndicators`:** handle counted, missing, and informational 0-bucket quota groups in `/usage`, add multi-select `Usage indicators` (`context`, `quota`, `reset`) in `/settings` with live preview and `ctx %` divider badge, honor `AGY_CLI_AUTO_COMPACT_OVERRIDE`, and enrich statusline script JSON (`model.effort`, `sandbox`, `vcs`, `subagents`, `quota`).
- **`/diff` filters & inline `<agent-embed>` artifacts:** filter changed files in `/diff` with `/` (`f:<glob>`, `-f:<glob>`, and highlighted content search terms), and render local `<agent-embed>` HTML artifacts inline as Markdown (or an `"Interactive widget"` notice with a `file://` link).
- **OSC 9;4 progress & native auth delegation:** emit OSC 9;4 terminal progress indicators (`AGY_CLI_OSC94=on|off`, auto-enabled in `tmux` per `agy 1.6.1`), and delegate `xagy login` (`--status`, `--no-browser`), `xagy logout`, and `xagy doctor` account checks to native `agy` commands with ACP fallback.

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

- Tested with agy 1.6.1 on Linux (connection, `/usage`, `login --status`, and startup).
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- It is used on Linux. On macOS and Windows, the automated tests pass, but a real conversation with agy has not been tested yet. Reports are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
