xagy v0.1.13 adds Antigravity Mobile & Remote Control support, CLI/slash pass-throughs, external model sync, `agy 1.6.5` quota and status-script parity, safe `.heic`/`.heif` attachments, and OSC 7501 / OSC 9;4 terminal status reporting.

## Added & Changed

- **Antigravity Mobile & Remote Control:** overhauled `/remote-control [on|persist|off|status|live|reload|name <host>|pair|unpair <n>]` with `--remote-control`, `--remote-control-persist`, and `--remote-control-name`, live handoff via `agy --remote-control`, machine naming with validation, QR pairing/unpairing, confirmation prompts, and a `remote` status bar item.
- **CLI & slash pass-throughs:** added `/remote-agent`, `/agy`, `--remote-agent`, `--hub`, `--hub-port`, `xagy remote-control`, `xagy agentview`, and `xagy server` with verbatim `-h`/`--help` delegation and fast-failing flag validation.
- **External Mobile model sync:** detects external `settings.json` model changes across both session resume and `/new` without clobbering unrelated sessions.
- **`agy 1.6.5` quota, status script & schema parity:** tracks `disabled` quota buckets, resolves Orchestrator planner buckets, exposes `model.quota_bucket`, `reset_in_seconds`, `exceeds_200k_tokens`, `artifact_count`, and richer `agent_state` in status scripts, handles `terminalTitle`, and tracks `array` + `items.enum` schema drift in `.github/agy-changes.py`.
- **Safe `.heic`/`.heif` attachments & terminal graphics:** attaches `.heic`/`.heif` files as `PromptAttachment::Image` with `HEIC`/`HEIF` badges without decode errors, adds timeout-bounded clipboard reads that handle oversized output cleanly, and honors `AGY_CLI_GRAPHICS` and `TERM_PROGRAM` for nested-terminal Kitty graphics detection.
- **Terminal status, QR & modal polish:** adds `Osc94State::Error` and OSC 7501 status reporting with clean exit resets, non-wrapping QR rendering in the pairing info modal, and newline-stripping modal paste.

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

- Tested with agy 1.6.4 on Linux for agy 1.6.5 parity (`--smoke-test`, snapshots, live help/status pass-through checks, and 239 automated unit + TUI tests).
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- It is used on Linux. On macOS and Windows, the automated tests pass, but a real conversation with agy has not been tested yet. Reports are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
