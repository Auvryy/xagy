xagy now displays pasted and sent images in a compact horizontal strip with `+N` overflow badges and interactive navigation, and keeps the side `Tab` chip visible whenever the side panels are closed.

## Changed

- **Horizontal chat image strips & `+N` overflow badges:** multi-image messages now lay out thumbnails side-by-side on one compact row instead of stacking vertically, with a `+N` badge on the last fitted thumbnail (rendered as a composited PNG pill in Kitty Graphics mode and as a dimmed half-block tile with an accent pill in fallback terminals) and clickable `[‹]`/`[›]` paging controls on the message header.
- **Composer attachment strip paging & overflow badges:** pasting more images than fit in the composer now shows `+N` on the last fitted thumbnail and clickable `[‹]`/`[›]` range controls (`start–end/total`) in the attachment header.
- **Clickable & scrollable `ImagePreview` navigation:** the zoomed preview modal adds clickable `‹`/`›` side arrows, a centered `[← Prev]` / page numbers / `[Next →]` bar clear of the image rect, mouse wheel stepping, and `Home`/`End`/`1`–`9` keyboard jumps.
- **Persistent side `Tab` chip:** the right-edge `Tab` handle stays visible whenever the sidebar is closed (on the welcome screen, `/new` chats, active/scrolled conversations, and diff view).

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
