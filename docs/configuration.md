# Configuration

This page covers the config file, themes, command-line flags, and the files xagy reads and writes.

- [Config file](#config-file)
- [Full example](#full-example)
- [Reference](#reference)
- [Themes](#themes)
- [Using another ACP agent](#using-another-acp-agent)
- [Command-line flags](#command-line-flags)
- [Settings changed inside the app](#settings-changed-inside-the-app)
- [Files xagy reads and writes](#files-xagy-reads-and-writes)
- [Activity graph](#activity-graph)
- [Terminal notes](#terminal-notes)

## Config file

| System | Path |
| :--- | :--- |
| Linux | `~/.config/xagy/config.toml`, or `$XDG_CONFIG_HOME/xagy/config.toml` if that variable is set |
| macOS | `~/Library/Application Support/xagy/config.toml` |
| Windows | `%APPDATA%\xagy\config.toml` |

The file is optional. Without it, xagy uses the defaults below.

To create it with the defaults:

```bash
xagy --init-config
```

This prints the path it used. It never overwrites an existing file.

How the file is read:

- It is read once, at startup. Restart xagy after editing it.
- Any key or section you leave out uses its default.
- Unknown keys are ignored, so check your spelling if a setting does nothing.
- Invalid TOML, or a value that is not allowed, stops xagy at startup with an error.

Some actions inside the app [change this file](#settings-changed-inside-the-app). They only write the value you changed and keep your comments.

## Full example

Every value here is the default.

```toml
[backend]
command = "agy"
args = ["acp", "--disable-telemetry"]
dangerously_skip_permissions = false
sandbox = false

[theme]
mode = "dark"                 # "dark", "ansi" or "watcher"
preset = "ocean-blue"         # see "Built-in presets"
glass = true                  # false = solid background
background = "auto"           # solid background: "auto", preset name, or "#rrggbb"
watcher_source = "caelestia"  # "caelestia", "matugen" or "pywal"
# watcher_path = "/path/to/colors.json"

[ui]
sidebar_open = false          # remembered across restarts
show_inspector = true
show_activity = true
sidebar_tab = "thinking"      # "thinking", "tools", or "files"
activity_tab = "activity"     # "activity" or "agents"
sidebar_width_percent = 32    # 24 to 40
expand_thinking_by_default = false
diff_style = "unified"        # "unified" or "split"
show_line_numbers = true
syntax_theme = "base16-ocean.dark"
vim_mode = false
status_line = ["model", "mode", "context", "speed"]
window_title = ["conversation", "app"]
status_command = ""
title_command = ""
link_opener = "system"           # "system", "editor", or a command (e.g. "nvim", "code", "zed")
folder_opener = "system"         # "system" or a command (e.g. "yazi", "ranger", "thunar")

[keys]                        # only the shortcuts you change
# model = "f3"
```

## Reference

### `[backend]`

The program xagy starts and talks to.

| Key | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `command` | string | `"agy"` | Program to run. A name on your `PATH` or a full path. Put arguments in `args`, not here. |
| `args` | list of strings | `["acp", "--disable-telemetry"]` | Arguments for `command`. Your list replaces the default list. |
| `dangerously_skip_permissions` | boolean | `false` | Adds `--dangerously-skip-permissions` to the arguments. The agent then decides what to skip. |
| `sandbox` | boolean | `false` | Adds `--sandbox` to the arguments. |

The last two only pass a flag to the agent. xagy does not approve tools or create a sandbox itself. A flag already in `args` is not added twice.

### `[theme]`

| Key | Type | Default | Allowed values | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `mode` | string | `"dark"` | `"dark"`, `"ansi"`, `"watcher"` | Where colors come from: a built-in preset, your terminal palette, or a live color file. |
| `preset` | string | `"ocean-blue"` | See [Built-in presets](#built-in-presets) | Preset for `dark` mode. Also the fallback for `watcher` mode. |
| `glass` | boolean | `true` | `true`, `false` | `true` uses the terminal background. `false` paints a solid background. No effect in `ansi` mode. |
| `background` | string | `"auto"` | `"auto"`, preset slug, or `"#rrggbb"` | Background color when `glass = false`. `"auto"` matches the active theme (or sync file); presets include `pitch-black`, `midnight`, `obsidian`, `slate`, `tokyo-indigo`, `catppuccin-mocha`, `rose-plum`, `deep-forest`, `gruvbox-warm`, `nord-polar`, `warm-espresso`, `soft-paper`. |
| `watcher_source` | string | `"caelestia"` | `"caelestia"`, `"matugen"`, `"pywal"` | Which tool wrote the color file. Used in `watcher` mode. |
| `watcher_path` | string | not set | A file path | Color file to use instead of the detected one. Use a full path: `~` is not expanded. |

### `[ui]`

| Key | Type | Default | Allowed values | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `sidebar_open` | boolean | `false` | `true`, `false` | Show the side panels at startup (remembered across restarts when toggled with `Tab`, `Alt+1`/`Alt+2`, or `/settings`). They need [96 columns](#terminal-width). |
| `show_inspector` | boolean | `true` | `true`, `false` | Show the top inspector panel (Thinking / Tools / Files) inside the sidebar. |
| `show_activity` | boolean | `true` | `true`, `false` | Show the bottom Live Activity / Agents panel inside the sidebar. |
| `sidebar_tab` | string | `"thinking"` | `"thinking"`, `"tools"`, `"files"` | Active inspector tab in the sidebar (remembered across restarts). |
| `activity_tab` | string | `"activity"` | `"activity"`, `"agents"` | Active bottom sidebar tab (remembered across restarts). |
| `sidebar_width_percent` | integer | `32` | `24` to `40` | Width of the side panels. Values outside the range are moved to the nearest limit. |
| `expand_thinking_by_default` | boolean | `false` | `true`, `false` | Show thinking blocks in the chat expanded. |
| `diff_style` | string | `"unified"` | `"unified"`, `"split"` | Diff layout at startup. |
| `show_line_numbers` | boolean | `true` | `true`, `false` | Line numbers in chat code blocks. Diffs always show them. |
| `syntax_theme` | string | `"base16-ocean.dark"` | See below | Colors for code blocks in the chat. |
| `vim_mode` | boolean | `false` | `true`, `false` | Vim keys in the prompt and chat. |
| `status_line` | list of strings | `["model", "mode", "context", "speed"]` | `model`, `mode`, `context`, `speed`, `folder`, `branch`, `conversation`, `quota`, `reset`, `tasks`, `script` | Parts of the top line. `/statusline` changes it. |
| `window_title` | list of strings | `["conversation", "app"]` | `state`, `conversation`, `folder`, `branch`, `model`, `app`, `script` | Parts of the window title. `/title` changes it. An empty list leaves the title alone. |
| `status_command` | string | `""` | A shell command | Prints the `script` part of the top line. See [below](#your-own-command). |
| `title_command` | string | `""` | A shell command | Prints the `script` part of the window title. |
| `link_opener` | string | `"system"` | `"system"`, `"editor"`, or a command (e.g. `"nvim"`, `"code"`, `"kitty nvim"`) | How clicked file links open (`Alt+S` / `/settings` also changes it). `"system"` uses the OS default app; `"editor"` uses your `agy` / `$EDITOR` setting. |
| `folder_opener` | string | `"system"` | `"system"` or a command (e.g. `"yazi"`, `"ranger"`, `"thunar"`) | How clicked folder links open (`Alt+S` / `/settings` also changes it). `"system"` uses the OS default file manager. |

Values for `syntax_theme`:

- `base16-ocean.dark`
- `base16-eighties.dark`
- `base16-mocha.dark`
- `base16-ocean.light`
- `InspiredGitHub`
- `Solarized (dark)`
- `Solarized (light)`

Names are case-sensitive. An unknown name falls back to `base16-ocean.dark`. xagy lightens colors that would be hard to read on a dark background, so the light themes look different here. In `ansi` mode, code colors are mapped to the nearest terminal color.

### `[keys]`

Shortcuts that differ from the built-in ones. `/keybindings` lists the names and changes them for you.

```toml
[keys]
model = "f3"
background = "none"   # no shortcut
```

A shortcut is `ctrl` or `alt` with a letter, or an F key. Keys that edit text, such as `ctrl+w`, cannot be used.

### Your own command

`/statusline` and `/title` can show the first line that a command of yours prints. Press `c` there and type it.

xagy runs it with `sh -c` (`cmd /C` on Windows) when something changes, at most every 0.3 seconds. It is stopped after 5 seconds. After 30 failures in a row it is not run again until you change it or restart xagy.

The command gets JSON on stdin. The names are those of [agy's status line](https://antigravity.google/docs/cli/statusline): `cwd`, `workspace`, `conversation_id`, `session_id`, `conversation_title`, `model` (including `effort` and `quota_bucket` when matched to an enabled bucket), `context_window` (`used_percentage` and `remaining_percentage` respect `AGY_CLI_AUTO_COMPACT_OVERRIDE` while `context_window_size` keeps raw capacity), `exceeds_200k_tokens`, `artifact_count` (omitted when 0), `agent_state` (`initializing`, `reviewing`, `tool_use`, `working`, `error`, or `idle`), `cycle_mode`, `pending_input_count`, `tool_confirmation_pending`, `task_count`, `terminal_width`, `sandbox`, `vcs`, `subagents`, `quota` (including `reset_in_seconds` and `disabled` when applicable), `vim`, `version` and `product`. xagy does not send the others.

```bash
#!/bin/sh
jq -r '"\(.agent_state) in \(.cwd)"'
```

If you set no command here, `script` uses the one from `statusLine` or `title` in agy's `settings.json`. Colors are removed.

## Themes

### The picker

Press `Alt+T` or type `/theme`.

| Key | Action |
| :--- | :--- |
| `Up` / `Down` | Move. The theme is previewed as you move. |
| `Left` / `Right` or `Tab` | Switch between categories and options |
| `g` | Switch glass and solid |
| `b` | Cycle solid background presets (switches to solid) |
| `Enter` | Apply and save to `config.toml` (or edit `#rrggbb` on `Custom hex…`) |
| `Esc` | Cancel and go back to the previous theme |

### Built-in presets

Set `mode = "dark"` and choose a `preset`. Presets change the accent colors and, in solid mode with `background = "auto"`, the matching solid background. Text and surface contrast adapt automatically.

| Config name | Name in the picker | Accent colors |
| :--- | :--- | :--- |
| `ocean-blue` (default) | Ocean Blue | Blue and light blue |
| `tokyo-night` | Tokyo Night | Indigo and lavender |
| `catppuccin` | Catppuccin Mocha | Sapphire and mauve |
| `nord` | Nord Frost | Frost and slate blue |
| `glacial-mint` | Glacial Mint | Mint and pale blue |
| `rose-pine` | Rose Pine | Iris and rose |
| `gruvbox` | Gruvbox Warm | Aqua and amber |
| `emerald` | Emerald Slate | Green and sky blue |

All presets are made for dark backgrounds. On a light terminal, use `glass = false` or `mode = "ansi"`.

### Terminal ANSI

```toml
[theme]
mode = "ansi"
```

xagy uses your terminal's own 16 colors, default text color and background.

### Live sync

```toml
[theme]
mode = "watcher"
watcher_source = "matugen"
```

xagy takes two accent colors from a file written by caelestia, matugen or pywal. When the file changes, the colors update without a restart. Everything else comes from the built-in dark theme. Accents that are too dark to read are lightened.

| Source | Default file | Format | Colors used |
| :--- | :--- | :--- | :--- |
| `caelestia` | `~/.local/state/caelestia/scheme.json` | JSON | `colours.primary`, and `colours.tertiary` or `colours.secondary` |
| `pywal` | `~/.cache/wal/colors.json` | JSON | `colors.color4` and `colors.color6` |
| `matugen` | Detected, see below | JSON, CSS or SCSS | `primary` and `secondary` in JSON. Common names such as `primary`, `tertiary`, `accent` and `blue` in CSS and SCSS. |

Colors must be six-digit hex values. The `#` is optional.

Without `watcher_path`, the matugen file is the first match in this order:

1. `matugen/colors.json` in `~/.config`, then `~/.cache`, then `~/.local/state`.
2. An existing `output_path` from the templates in `~/.config/matugen/config.toml`. JSON is preferred, then `colors.css`, then other CSS files, then SCSS.
3. `~/.config/colors/colors.css`, `~/.config/waybar/colors.css`, then `~/.config/gtk-3.0/colors.css`.

On Linux, the pywal and matugen paths follow `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` and `XDG_STATE_HOME` if you set them. On macOS, the config and cache folders are `~/Library/Application Support` and `~/Library/Caches`. Set `watcher_path` if your tool writes somewhere else.

If the file is missing or has no usable colors, xagy uses the accents from `preset`. The picker shows which file it found.

The folder that holds the file must exist when xagy starts. If it is created later, restart xagy or apply the theme again in the picker.

Selecting another sync source in the picker clears `watcher_path`. This becomes permanent if you press `Enter`. `Esc` restores it.

### Glass and solid

With `glass = true`, xagy does not paint a background, so terminal transparency and blur show through. With `glass = false`, it paints a solid background (matched to your theme by default, or any preset / `#rrggbb` hex color you choose) and adds surface contrast to code blocks, panels, and diffs.

Press `Ctrl+G` or type `/glass` to toggle glass/solid. To pick a custom non-glass background color, open the **Background** section in `/theme` (`Alt+T`), press `b` inside `/theme`, adjust **Solid background** in `/settings` (`Alt+S`), or run `/background <preset|#rrggbb>` (alias `/bg`). Both dark and light surfaces (such as `soft-paper` or `#f6f4ef`) automatically adjust text and accent contrast.

## Using another ACP agent

xagy can start another agent that speaks the Agent Client Protocol (ACP) over stdin and stdout:

```toml
[backend]
command = "my-agent"
args = ["--acp"]
```

Set `args` as well as `command`. Otherwise your agent receives agy's default arguments, `acp --disable-telemetry`. Use `args = []` if it needs none. The `--backend-cmd` flag changes only the command, so it also keeps the configured `args`.

Leave `dangerously_skip_permissions` and `sandbox` off unless your agent accepts those flags.

To test the connection:

```bash
xagy --smoke-test
```

The test needs the agent to support listing, creating and closing sessions.

Some features are specific to agy:

- `/mcp` and `/plugins` always run `agy` from your `PATH`, and so does `/usage` with another agent. xagy also runs `agy usage --json` at startup and after prompts. Without `agy`, these features show an error. Chat still works.
- The agy rows in Settings edit agy's settings file, not your agent's.
- `/rename`, `/rewind`, `/artifact`, `/projects` and voice input need agy's local server.
- Choosing a model also writes its name to agy's settings file.

## Command-line flags

Flags take priority over the config file.

| Flag | What it does |
| :--- | :--- |
| `--demo` | Open a scripted demo. Does not start an agent. |
| `-c`, `--continue` | Continue the most recent conversation in this folder. |
| `-r`, `--resume`, `--session <ID>` | Resume a conversation. Ignored with `--demo` and `--snapshot`. |
| `-i`, `--prompt <TEXT>` | Send this prompt at the start. |
| `--model <MODEL>` | Model name or ID for this run. |
| `--effort <LEVEL>` | Thinking level for this run. |
| `--mode <MODE>` | Agent mode for this run. |
| `--agent <NAME>` | Custom agent. |
| `--add-dir <DIR>` | Add a folder to the workspace. Can be repeated. |
| `--cwd <DIR>` | Working folder for the session. Defaults to the current folder. |
| `--theme <MODE>` | Set the theme mode: `dark`, `ansi` or `watcher`. Does not accept preset names. |
| `--solid` | Use the solid background. Same as `glass = false`. |
| `--background <COLOR>` | Set a solid background color for this run (preset name or `#rrggbb`) and turn `glass` off. |
| `--no-sidebar` | Start with the side panels closed. |
| `--backend-cmd <CMD>` | Replace `backend.command`. Keeps `backend.args`. |
| `--dangerously-skip-permissions` | Pass `--dangerously-skip-permissions` to the agent. |
| `--sandbox` | Pass `--sandbox` to the agent. |
| `--init-config` | Create the default config file and exit. |
| `--smoke-test` | Start the agent, list sessions, open and close a new one, print the result and exit. |
| `--snapshot` | Print one frame of the interface as plain text and exit. Uses the demo agent. |
| `--width <N>` | Width for `--snapshot`. Default `130`. |
| `--height <N>` | Height for `--snapshot`. Default `36`. |
| `-h`, `--help` | Print help. |
| `-V`, `--version` | Print the version. |

`xagy doctor`, `xagy login` (`--status`, `--no-browser`) and `xagy logout` check the setup, sign in and sign out. See [troubleshooting](troubleshooting.md).

There are no flags to turn a setting back on or off the other way. For example, if the config has `sandbox = true`, edit the file to turn it off.

Flags apply to one run and are not written to `config.toml`. The exception is the theme: if you change the theme or background in a run started with `--theme` or `--solid`, what you see is saved.

## Settings changed inside the app

Press `Alt+S` or type `/settings`. Use `Up` and `Down` to select, and `Left`, `Right` or `Enter` to change.

| Setting | Saved? | Where |
| :--- | :--- | :--- |
| Theme | Yes | `config.toml` |
| Glass or solid | Yes | `config.toml` |
| Solid background | Yes | `config.toml` |
| Vim mode, also `/vim` | Yes | `config.toml` |
| Diff style in Settings | Yes | `config.toml` |
| Side panels at the start | Yes | `config.toml` |
| Code line numbers | Yes | `config.toml` |
| Diff style with `s` in the diff view | No | This run only |
| Side panels (`Tab`, `Alt+1`, `Alt+2`) | No | This run only |
| Agent mode (`Shift+Tab`, `/mode`) | Not by xagy | Sent to the agent for the current session |
| Status line, window title and shortcuts | Yes | `config.toml` |
| Model (`Alt+M`, `/model`) | Yes | `last_model.json` and agy's `settings.json` |
| Orchestrator planner and executor | Yes | agy's `settings.json` |
| All other agy settings | Yes | agy's `settings.json` |

The rows come from a list in xagy. `r` replaces it with the current list published by Google, so settings of a newer agy appear too. Settings that only change agy's own screen are not shown.

Each save writes only the values you changed. Comments, other edits and changes from another xagy window stay. If the file has a mistake, xagy does not touch it and says so.

The saved model is used for new sessions at startup and with `/new`. It is not applied to sessions you resume.

"Agent mode at start" is applied to new sessions if you have set it. "Prompt keys" is for agy's own prompt and does not change vim mode in xagy.

## Files xagy reads and writes

Paths are for Linux. Files in `~/.config/xagy` are in `~/Library/Application Support/xagy` on macOS and `%APPDATA%\xagy` on Windows. Files in `~/.cache/xagy` are in `~/Library/Caches/xagy` and `%LOCALAPPDATA%\xagy`.

| File | Read | Written | Purpose |
| :--- | :--- | :--- | :--- |
| `~/.config/xagy/config.toml` | At startup | By `--init-config`, and when you change an xagy setting | xagy settings |
| `~/.config/xagy/last_model.json` | When a new session starts | When you choose a model | ID and name of the last model |
| `~/.config/xagy/favorites.json` | When opening the session list | When you add or remove a favorite | Favorite conversations |
| `~/.gemini/antigravity-cli/settings.json` | At startup, in Settings, in the model picker, and when restoring the model | When you choose a model or change an agy setting | agy's own settings |
| `~/.cache/xagy/agy-settings-schema.json` | In Settings | By `r` in Settings | List of agy settings from Google |
| `~/.gemini/antigravity-cli/brain/` | On the start screen | When a conversation is deleted, its folder here is removed too | Times of your messages, for the [activity graph](#activity-graph) |
| `~/.gemini/antigravity-cli/log/` | When xagy needs agy's local server | Never by xagy | The port of the server |
| `~/.cache/xagy/activity.json` | On the start screen | When there are new messages | The same times, so they are not read again |
| caelestia, matugen or pywal color file | In `watcher` mode and in the theme picker | Never | Accent colors |
| `~/.config/matugen/config.toml` | When looking for the matugen file | Never | Finds template output paths |
| `~/.gemini/config/config.json` | By `/permissions` and "Always allow" | When you change a rule | Permission rules for all projects |
| `~/.gemini/config/hooks.json`, `.agents/hooks.json` | By `/hooks` | When you turn a hook on or off, or create the file there | Hooks |
| Files in the working folder | File names for `@`, contents for `/codesearch` | Never | The `@` file picker and the search |

In agy's `settings.json`, xagy changes only the setting you change and keeps the rest. If the file is not valid JSON, xagy leaves it alone and says so.

`--demo` reads and writes none of agy's files, and saves no settings.

The `@` picker skips hidden files and files ignored by Git. It looks up to 8 levels deep and lists up to 8000 files. The agent reads and edits files itself, and stores the conversations. Deleting one in `/resume` runs `agy conversations clean`.

Prompts you write with `Alt+E` are in a temporary file while the editor is open.

## Activity graph

The start screen shows a square for each day of the last year. Brighter squares are days with more messages. xagy counts the messages you sent in the conversations agy has saved on this computer, also those you had in `agy` itself. Deleted conversations do not count. A small window shows only the totals.

The times of the messages are kept in `xagy/activity.json` in your cache folder, so the next start is fast. The file holds no text from your chats, and you can delete it at any time.

## Terminal notes

### Images

xagy shows full images through the Kitty graphics protocol. It turns this on in Kitty, Ghostty and WezTerm, based on the `KITTY_WINDOW_ID`, `TERM` and `TERM_PROGRAM` variables. Other terminals show a low-resolution preview made of colored blocks. The agent receives the original image either way.

### New lines in the prompt

`Enter` sends the prompt. `Shift+Enter` adds a new line, but only if the terminal supports the Kitty keyboard protocol. In other terminals, `Shift+Enter` usually looks the same as `Enter` and sends the prompt.

Use `Alt+Enter` or `Ctrl+J` instead. xagy turns the protocol on by itself if the terminal supports it.

### Clipboard

| Action | What it needs |
| :--- | :--- |
| Copy text | A terminal that allows OSC 52, or `wl-copy`, `xclip` or `xsel` |
| Paste text with the terminal's own shortcut | Nothing extra |
| Paste text with `Ctrl+Shift+V`, when the terminal passes the key to xagy | `wl-paste`, `xclip` or `xsel` |
| Attach an image with `Ctrl+V` | `wl-paste` (Wayland) or `xclip` (X11) |

`Ctrl+V` also works if the clipboard holds the path or `file://` URI of a PNG, JPEG, WebP, GIF, BMP, audio, video, or PDF file. `xsel` is enough for that, but not for raw clipboard image data. You can also attach any supported file directly with `/attach <file>`.

### Progress bar (OSC 9;4)

In supported terminals (such as Windows Terminal, Kitty, Ghostty, WezTerm, and iTerm2, including inside `tmux`, and outside GNU `screen`), xagy emits OSC 9;4 progress indicators while `agy` is working or waiting for an approval. Set `AGY_CLI_OSC94=on` or `AGY_CLI_OSC94=off` to override detection.

On Wayland, `wl-copy` and `wl-paste` are usually in the `wl-clipboard` package. macOS and Windows need no extra tools.

Over SSH, OSC 52 copies to your local clipboard. `Ctrl+V` reads the clipboard of the remote machine.

### Terminal width

The side panels need at least 96 columns. In a narrower terminal, xagy shows only the chat. The panels come back when you widen the window, if they were open.
