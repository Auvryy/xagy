The start screen shows an activity graph, the side panels start closed, and `/usage` is faster.

## New

- The start screen shows on which days you used agy in the last year, and how much. xagy counts the messages in the conversations agy has saved on your computer. Small windows show only the totals.
- A "Tab" chip at the right edge of an empty chat opens the side panels. You can also click it.
- "Side panels at the start" in `/settings`.

## Changed

- The side panels start closed. `Tab` shows or hides them. If your config file has `sidebar_open = true`, they still start open.
- `/usage` asks the agy that is already running. In a test, that took about 0.25 seconds instead of 4.
- In a window that is too narrow for the side panels, `Tab` says so.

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

- It was tested with agy 1.5.23.
- Some commands, such as `/rewind` and `/rename`, use a local server of agy that Google does not document. A new agy can change it.
- Voice input, changing the credits setting and turning on remote control were tested less than the rest.
- Most of the use so far was on Linux. Reports from macOS and Windows are welcome.
- The programs are not signed. If you download an archive in a browser, macOS or Windows may warn you. The commands above avoid that in most cases.
- `xagy` is independent and not affiliated with Google.

[Documentation](https://github.com/Auvryy/xagy#documentation) · [agy features in xagy](https://github.com/Auvryy/xagy/blob/main/docs/agy-features.md) · [Troubleshooting](https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md)
