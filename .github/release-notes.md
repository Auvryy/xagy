xagy now remembers your sidebar and tab layout across restarts, matches `agy`'s token footprint (with full cache/thought token visibility), and removes hot-path latency during streaming and long conversations.

## Changed

- **Persistent sidebar & tab memory:** toggling side panels (`Tab`, `Alt+1`, `Alt+2`, `/settings`) or switching tabs (`Thinking`/`Tools`/`Files` and `Activity`/`Agents`) is automatically saved to `[ui]` in `config.toml` and restored on next launch. Launching with `--no-sidebar` keeps your saved preference intact.
- **Token parity & accurate usage telemetry:**
  - Oversized (`>1920px`) pasted images are downscaled to PNG when smaller before upload to avoid unnecessary image token overhead.
  - Shared `!shell` output context is capped at 16k chars with a `shell ctx` indicator in the composer legend.
  - Per-session model memory preserves each conversation's model across `/resume` (with global fallback for new sessions), fixes `settings.json` mtime races, restores one-shot `@model` overrides on send failure, and supports explicit orchestrator role clearing without clobbering untouched keys.
  - `/usage`, `/context`, and statusline script JSON now track and display cached read tokens (with hit rate), cache write tokens, thought tokens, and accurate totals.
- **Faster streaming & lower background overhead:**
  - Coalesced streaming UI redraws to 33ms, windowed Thinking sidebar rendering, cached syntax highlighting and contrast lookups, and eliminated per-frame palette debug allocations and UTF-8 wrap panics.
  - Gated background quota polling on quota UI visibility with exponential error backoff, fixed RFC3339 timezone offset parsing, moved `agy` log reads (32KiB head/tail) and image persistence off the async executor, and made `/btw` cleanup and unused-session pruning non-blocking.
- **Reliability fixes:** handled concurrent in-flight prompts cleanly (`send-immediately`), preserved cumulative multi-step thinking duration and `"Working"` status across tool calls, kept composer images/history when sending via the unknown-command confirm dialog (`s`), and preserved hyphenated non-effort model IDs in `/effort`.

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

- Tested with agy 1.5.25 on Linux (connection, `/usage`, and startup).
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- It is used on Linux. On macOS and Windows, the automated tests pass, but a real conversation with agy has not been tested yet. Reports are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
