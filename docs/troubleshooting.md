# Troubleshooting

Start with this. It checks your setup and says how to fix what it finds:

```bash
xagy doctor
```

Inside xagy, type `/doctor`.

## `xagy: command not found`

The folder with xagy is not on your `PATH`.

- **Linux and macOS:** the installer uses `~/.local/bin`. Add this line to `~/.bashrc` or `~/.zshrc`, then open a new terminal:

  ```bash
  export PATH="$HOME/.local/bin:$PATH"
  ```

- **Windows:** the installer adds the folder itself. Open a new terminal.
- **`cargo install`:** the folder is `~/.cargo/bin`.

## `agy` was not found

Install it, then start xagy again:

```bash
curl -fsSL https://antigravity.google/cli/install.sh | bash
```

On Windows, in PowerShell:

```powershell
irm https://antigravity.google/cli/install.ps1 | iex
```

If agy is in an unusual place, set its full path as `command` under `[backend]` in the [config](configuration.md).

## Signing in

xagy uses agy's account. If you are signed out, xagy asks you to sign in when it starts.

| Problem | Try |
| :--- | :--- |
| Sign in, or switch account | `xagy login` |
| No browser, or connected over SSH | `xagy login`, then choose the terminal login |
| API key | Set `GEMINI_API_KEY`, then choose the API key in `xagy login` |
| Signed in, but still refused | `xagy logout`, then `xagy login` |
| Nothing works | Run `agy` by itself. If it fails too, the problem is in agy or the account. |

`xagy logout` signs out agy as well, because the account is shared.

## agy stopped

Press `Enter` or type `/reconnect`. xagy starts agy again and reopens the conversation. The text in the prompt stays.

If it happens again, run `agy update`, then look at the newest `acp-*.log` file in `~/.gemini/antigravity-cli/log/`.

## Something broke after an agy update

1. Update xagy (see the [README](../README.md#install)).
2. If that does not help, type `/agy` to keep working in agy for now, and [open an issue](https://github.com/Auvryy/xagy/issues) with the output of `xagy doctor`.

## The config cannot be read

`xagy doctor` shows the line with the mistake. It can also move the file aside, so that xagy starts with the defaults. The old file is kept next to it.

xagy never overwrites an agy `settings.json` that it cannot read. Fix that file in an editor.

## Display and keys

| Problem | Reason and fix |
| :--- | :--- |
| No side panels | The window needs at least 96 columns. `Tab` shows or hides them. |
| Images look blocky | Only Kitty, Ghostty and WezTerm show full images. |
| `Shift+Enter` sends the prompt | The terminal does not report it. Use `Alt+Enter` or `Ctrl+J`. |
| Wrong or missing colors | Try `xagy --theme ansi`, or `--solid` if the background is hard to read. |
| `Ctrl+V` attaches nothing on Linux | Install `wl-clipboard` (Wayland) or `xclip` (X11). |
| The terminal is garbled after a crash | Type `reset` and press `Enter`. |

## Voice input

agy finds and opens the microphone, so `agy` must run on the computer that has it. If nothing is heard, check the microphone in your system's sound settings.

Over SSH, set `ANTIGRAVITY_MIC` to the `host:port` of a computer that offers its microphone, as described in [agy's documentation](https://antigravity.google/docs/cli/commands/voice).

## Windows

Use Windows Terminal. The old console window lacks some keys and colors.

## Reporting a problem

[Open an issue](https://github.com/Auvryy/xagy/issues) with the output of `xagy doctor`, your terminal, and what you did. Remove anything private first. agy's log files can contain parts of your conversations.
