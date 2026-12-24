xagy v0.1.10 adds a full-screen startup loading view, word-wrapped composer input, clickable code block copy headers, and syncs with `agy` 1.6.2–1.6.4.

## Changed

- **Full-screen loading view & composer wrapping:** show a dedicated loading screen while connecting to `agy` (ignoring stray keypresses until ready), and wrap long composer lines cleanly on word boundaries with cursor scrolling.
- **Clickable code block copy headers:** click any code block's copy badge directly with the mouse to copy that block to the clipboard.
- **`agy` 1.6.2–1.6.4 sync:**
  - Prefer sibling `.md` files saved next to `<agent-embed>` HTML widgets (`agy 1.6.2+`) before falling back to static HTML or interactive widget links.
  - Display `"request review"` for empty `agentMode` in `/settings` (`agy 1.6.2+`), and fall back to `model.display_name` when `model.id` is empty in custom statusline/title script JSON (`agy 1.6.4`).
  - Sync `assets/agy-settings.json` (`agentViewOnStart`, `sharedServer`) and `/detach` command tracking, and update `xagy doctor` tested version to `agy 1.6.4`.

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

- Tested with agy 1.6.4 on Linux (connection, `/usage`, `login --status`, and startup).
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- It is used on Linux. On macOS and Windows, the automated tests pass, but a real conversation with agy has not been tested yet. Reports are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
