# agy features in xagy

xagy runs your installed `agy`, so both use the same models, tools, MCP servers, plugins, skills, hooks and chat history. This page lists what `agy` offers and where to find it in xagy. It was checked against **agy 1.6.5**.

"Same" means that the command does the same job. It can look different.

`/agy` opens the same conversation in `agy`. Type `/exit` to come back.

## What is missing or different

- **Print mode** (`agy -p`) and its options. Use `agy` for scripts.
- **`--server` and `--no-server`** inside `xagy` itself (because `agy acp` does not attach to the shared server yet), plus **`/credentials`** (`/creds`) for Remote Agents cloud secrets and **`/detach`**. Use `/remote-agent`, `/agy --remote-agent`, `/agy --hub`, or `xagy agentview` / `xagy server` / `xagy remote-control` to launch those modes directly in `agy`. `--project`, `--new-project`, `--settings`, `--remote-control` (with `--remote-control-persist` and `--remote-control-name`), `/projects`, and `/remote-control` work in xagy.
- **Spoken conversation.** Voice input only turns speech into text.
- **`/theme`** changes the colors of xagy. The color schemes of agy do not apply here.
- **Shortcuts.** xagy has its own. It does not read the ones you changed in agy.
- **New commands on agy's own screen** are missing until someone adds them to xagy.

Voice input, changing the credits setting and turning on remote control were tested less than the rest.

## Commands

| agy | In xagy |
| :--- | :--- |
| `/model`, `/effort` | Same. Also `Alt+M`. |
| Agent modes (`Shift+Tab`) | Same. Also `/mode`. |
| `/clear`, `/new` | Same |
| `/resume`, `/switch` | Same. Also `Ctrl+P`. |
| `/fork`, `/branch` | Same. Also `/fork pick` or `/fork <n>` to fork from an earlier turn. |
| `/btw <question>` | Same. `/btw` alone shows the last answer again. |
| `/add-dir <folder>` | Same |
| `/attach <file>` | Attach an image (including `.heic`/`.heif`), audio, video, or PDF file to the next prompt. |
| `/copy [n]` | Same. `/copy btw` copies the side answer. |
| `/diff` | Same. Interactive diff view with All Changes (`1`), Per Turn (`2`), Commit Tree (`3`), `/` path/content filters, `c` inline comments (`S` send review), and unified/split toggle (`s`). |
| `/context` | Shows total usage (aligned with the auto-compaction ceiling), cached/thought stats, estimated per-category breakdown, and loaded files. |
| `/usage`, `/quota` | Same. Also `Alt+U`. |
| `/config`, `/settings` | Same. Also `Alt+S`. |
| `/thinking` | Same. Also the Thinking panel. |
| `/open <file>` | Same |
| `/mcp`, `/plugin` | Interactive panels to inspect, toggle, validate, remove/uninstall, and review plugin hooks (`y` to approve); passing args delegates directly to `agy`. |
| `/agents`, `/changelog`, `/skills` | Shows the list |
| `/logout` | Same. `/login` signs in again. |
| `/help`, `/exit`, `/quit` | Same |
| `/goal`, `/compact`, `/plan`, `/schedule`, `/browser`, `/grill-me`, `/teamwork`, `/learn`, `/boost`, `/swarm` and your skills | Run by agy itself. They are in the `/` menu. |
| `/model <model> <prompt>` | Same. Sends one prompt to another model, then switches back. |
| `/artifact` | Read the plans agy wrote (with rendered Mermaid diagrams, `m` toggles raw source), comment on lines, approve |
| `/codesearch [text]` | Removed in `agy` 1.5.28, kept built-in in `xagy`. `Enter` adds the place to the prompt. |
| `/credits` | Show AI credits, and turn their use on or off |
| `/feedback` | Different: opens a GitHub issue page for xagy or agy |
| `/hooks` | Turn hooks on or off, or edit the file |
| `/keybindings` | Different: changes xagy's shortcuts, not agy's |
| `/permissions` | Choose what agy may do without asking, everywhere or in one project (`settings.json` rules apply in `agy` 1.5.30+) |
| `/projects` | Create, rename, archive or delete projects, and start conversations in them |
| `/remote-agent [args]` | Open cloud Remote Agents in `agy` (also `xagy --remote-agent`). |
| `/remote-control [sub]` | Connect this computer to Antigravity Mobile & web: live conversation handoff (`live`), login-scoped or always-on daemon (`on` / `persist` / `off`), rename (`name <host>`), QR pairing (`pair` / `unpair <n>`), and reload (`reload`). |
| `/rename [name]` | Rename the conversation |
| `/rewind` | Go back to an earlier message, with or without the files |
| `/theme` | Different: changes xagy's colors, not agy's |
| `/statusline`, `/title` | Choose what the top line and the window title show. They can also show the output of your own command. |
| `/tasks` | Running commands of you and agy, with their output. `x` stops one. |
| `/voice` | Talk instead of typing. Also `Alt+V`. agy turns it into text, which you can change before you send it. |

## While agy works

| agy | In xagy |
| :--- | :--- |
| Permission requests | Dialog with the same options, `autoReview` escalation details, `Tab` to amend/reject with feedback, and "Always allow" for that command or file |
| Questions from agy | Dialog with the choices, and "Other" to type an answer |
| Interrupt | `Esc` or `Ctrl+C` |
| Sending more messages | Follows the setting "Messages while agy works": held until agy is done, or sent at once |
| Notifications | Follows the setting "Notifications", when the terminal window is not focused, plus OSC 9;4 terminal progress (`AGY_CLI_OSC94`) and OSC 7501 program status (`AGY_CLI_OSC7501`) |
| HTML widgets (`<agent-embed>`) | Renders a sibling `.md` file (same name) when present (`agy` 1.6.2+); otherwise renders static local HTML inline as Markdown, or shows an interactive widget notice with a clickable `file://` link |

## Prompt

| agy | In xagy |
| :--- | :--- |
| `@file`, `@conversation:` | Same (`@` autocompletes workspace files and `@conversation:` past conversations) |
| `!command` | Same. `!cd` is remembered, `Ctrl+B` backgrounds a running command into `/tasks`, and finished output is added to your next message. |
| Paste images / media | `Ctrl+V` (clipboard images including `.heic`/`.heif` file paths, or image/audio/video/PDF paths), or `/attach <file>` |
| Write the prompt in an editor | `Alt+E` |
| Vim keys | `/vim` |
| Voice input | `Alt+V`. There is no spoken conversation. |

## Settings

`/settings` shows the agy settings that matter in xagy, saved in the same file that agy uses. xagy only writes the one you change.

- **Used by both:** agent mode at start, tool permission, plan review, files outside the workspace, terminal sandbox, AI credits, usage indicators (`context`, `quota`, `reset`), messages while agy works, notifications, external editor, model provider.
- **Not shown, because they only change agy's own screen:** agent view on start, shared server, rendering mode, clear scrollback on resize, color scheme (including dark/light adaptive schemes), copy on select, plain slash text with `-p`, prompt keys, vim starts in INSERT, hide active tasks, prompt history size, terminal title, conversation list, animation speed, feedback survey, show thinking, tips, terminal cursor, verbosity.

Press `e` there to open `settings.json` in your editor.

## Command line

| agy | xagy |
| :--- | :--- |
| `-c`, `--continue` | Same |
| `-r`, `--resume`, `--conversation <id>` | Same |
| `--model`, `--effort`, `--mode`, `--agent`, `--add-dir` | Same |
| `--project`, `--new-project`, `--settings`, `--remote-control` | Same (`--settings` accepts inline JSON or a file path, session-only; `--remote-control` defaults to `--session`, add `--remote-control-persist` or `--remote-control-name <NAME>` as needed; persist/name cannot be combined with `--remote-agent` or `--hub`) |
| `--remote-agent`, `--hub`, `--hub-port` | Pass through to `agy` directly |
| `--sandbox`, `--dangerously-skip-permissions` | Same |
| `-i <prompt>` | Same |
| `-p <prompt>` (print and exit) | Use `agy -p`. It has no screen. |
| `agy update` | Run `agy update`, or type `/update` in xagy |
| `agy login` / `agy logout` | `xagy login` (`--status`, `--no-browser`) and `xagy logout` delegate to `agy` when available |
| `agy mcp`, `agy plugin`, `agy conversations` | Run them with `agy`. Both programs see the changes. `/resume` can also delete conversations. |
| `agy agentview`, `agy server`, `agy remote-control` | Pass through via `xagy agentview`, `xagy server`, `xagy remote-control` (or `/agy ...`) |

## When agy gets new features

| New in agy | What happens in xagy |
| :--- | :--- |
| Model, agent mode or thinking level | Appears by itself |
| Skill, or a command agy offers to other programs | Appears in the `/` menu by itself |
| Setting | Press `r` in `/settings` to load Google's current list |
| Way to sign in | Appears in `xagy login` by itself |
| Command on agy's own screen | Not in xagy until it is added. `/agy` opens agy for it. |
| New kind of message | Ignored until xagy supports it. The rest keeps working. |

A weekly job in this repository compares xagy with Google's published settings and commands, and opens an issue if something is new.

Renaming, rewinding, plans, projects, background tasks, voice input and the quota use a local server that agy starts. Google does not document it, so a new agy can change it. If one of them stops working, update xagy. If there is no update yet, use `/agy`, and please [open an issue](https://github.com/Auvryy/xagy/issues). Chat does not depend on it.
