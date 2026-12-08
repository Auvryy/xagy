xagy now lets non-glass users customize the solid background color with theme-matched surfaces, 13 curated presets (including OLED black and light Soft Paper), or any `#rrggbb` hex color with automatic contrast adaptation, and syncs upstream `agy` color-scheme settings.

## Changed

- **Customizable solid background colors:** non-glass users (`glass = false`) can pick from 13 background presets (`auto`, `pitch-black`, `midnight`, `obsidian`, `slate`, `tokyo-indigo`, `catppuccin-mocha`, `rose-plum`, `deep-forest`, `gruvbox-warm`, `nord-polar`, `warm-espresso`, `soft-paper`) or any `#rrggbb` custom hex via the new `Background` category or `[b]` cycle in `/theme` (`Alt+T`), `Solid background` in `/settings`, `/background` (alias `/bg`), `--background <COLOR>`, or `[theme] background` in `config.toml`.
- **Theme-matched surfaces & automatic WCAG contrast:** `background = "auto"` adapts the solid backdrop to match the active built-in theme (and synced Matugen/Caelestia/Pywal background colors), while dark, mid-gray, and light surfaces (including `Soft Paper`) automatically compute panel elevation, muted tones, activity graph cells, and WCAG-compliant foreground and syntax contrast.
- **Upstream `agy` settings sync:** added `darkColorScheme` and `lightColorScheme` to `assets/agy-settings.json` and documented them in `docs/agy-features.md` (fixes #1).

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
