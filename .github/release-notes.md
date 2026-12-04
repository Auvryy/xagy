Every agy command listed in the documentation now works inside xagy, so you do not have to open `agy` for them.

## New

- Panels for `/rewind`, `/rename`, `/artifact`, `/tasks`, `/permissions`, `/hooks`, `/projects`, `/codesearch`, `/credits`, `/remote-control` and `/feedback`.
- Voice input with `Alt+V`. The text goes into the prompt, where you can change it before you send it.
- `/resume` can delete conversations, one or several. It asks first, and favorites are protected.
- `/keybindings` changes the shortcuts. `/statusline` and `/title` choose what the top line and the window title show, also from your own command.
- `/model <model> <prompt>` sends one prompt to another model.
- "Always allow" in permission requests.
- `/settings` can be searched, and texts are typed in xagy.

## Changed

- When agy is idle, `Ctrl+C` quits the second time you press it.
- `xagy -r <id>` opens a conversation in its own folder.
- Saving a setting keeps the comments in your config file.
- The `--visualizer` option is gone.

## Fixed

- Unused conversations are no longer left behind.
- Long chats stay fast, long lines and tables are shown completely, and copied text has the original line breaks.
- Typing can no longer answer a permission request by accident.
- Messages that wait for agy stay in their conversation.
- Crashes in very small windows and with invalid theme colors.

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
