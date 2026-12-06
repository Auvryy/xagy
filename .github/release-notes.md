xagy now opens right away while agy starts in the background, `/usage` shows two decimal places and stays up to date across terminals, and question prompts from agy support clicks and stepping back.

## Changed

- **Faster startup:** xagy opens the terminal screen immediately instead of waiting for `agy` to boot and create a session. You can start typing right away; messages sent while connecting are queued and delivered once `agy` is ready.
- **`/usage` decimals, bars and freshness:** quota percentages now use two decimal places (matching `agy`) in both `/usage` and the `quota` status line item, so `99.64%` is no longer rounded to `100%`. The progress bars are reversed so the shaded blocks (`░`) show remaining/filled tokens and the line (`━`) shows empty space. `/usage` loads the last cached quota on startup while refreshing live from `agy`'s local server immediately when opened, after each turn, when the terminal regains focus, and periodically while open or shown in the status bar.
- **Question prompts (`/grill-me` and `ask_question`):** numbered questions (`q1`–`q10`) stay in numeric order, the `Other:` row shows its number (`o` jumps straight to it), options and `Other:` can be clicked with the mouse, `Shift+Tab` (or `Left` on choice rows) steps back to earlier questions while keeping your draft answers, and multi-select prompts require at least one option or `Other:` text before submitting.
- **New models and thinking levels:** handles new model names, the `max` thinking level, and new orchestrator models.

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
