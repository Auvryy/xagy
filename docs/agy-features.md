# agy features in xagy

xagy runs your installed `agy`, so models, tools, MCP servers, plugins, skills, hooks, rules, permissions and chat history are the same in both. This page lists what `agy` offers and where to find it in xagy. It was written for agy 1.5.23.

Some features exist only on agy's own screen. For those, xagy opens the current conversation in `agy`. Type `/exit` there to come back, and xagy shows the updated conversation.

## Commands

| agy | In xagy |
| :--- | :--- |
| `/model`, `/effort` | Same. Also `Alt+M`. |
| Agent modes (`Shift+Tab`) | Same. Also `/mode`. |
| `/clear`, `/new` | Same |
| `/resume`, `/switch` | Same. Also `Ctrl+P`. |
| `/fork`, `/branch` | Same |
| `/btw <question>` | Same. `/btw` alone shows the last answer again. |
| `/add-dir <folder>` | Same |
| `/copy [n]` | Same. `/copy btw` copies the side answer. |
| `/diff` | Same. Opens the diff view, or `git diff` if agy changed nothing. |
| `/context` | Same. Shows the total, not the parts. |
| `/usage`, `/quota` | Same. Also `Alt+U`. |
| `/config`, `/settings` | Same. Also `Alt+S`. |
| `/thinking` | Same. Also the Thinking panel. |
| `/open <file>` | Same |
| `/mcp`, `/plugin` | Shows the list. `/mcp enable <name>` or `/plugin install <name>` run that `agy` command. |
| `/agents`, `/changelog`, `/skills` | Shows the list |
| `/logout` | Same. `/login` signs in again. |
| `/help`, `/exit`, `/quit` | Same |
| `/goal`, `/compact`, `/plan`, `/schedule`, `/browser`, `/grill-me`, `/teamwork`, `/learn`, `/boost`, `/swarm` and your skills | Run by agy itself. They are in the `/` menu. |
| `/artifact`, `/codesearch`, `/credits`, `/feedback`, `/hooks`, `/keybindings`, `/permissions`, `/projects`, `/remote-control`, `/rename`, `/rewind`, `/statusline`, `/tasks`, `/title`, `/voice` | Opens the conversation in agy. Type the command there. |
| `/model <model> <prompt>` (one prompt on another model) | Not available. Use `/model`, then switch back. |

`/agy` opens the conversation in agy at any time.

## While agy works

| agy | In xagy |
| :--- | :--- |
| Permission requests | Dialog with the same options |
| Questions from agy | Dialog with the choices, and "Other" to type an answer |
| Interrupt | `Esc` or `Ctrl+C` |
| Sending more messages | Follows the setting "Messages while agy works": held until agy is done, or sent at once |
| Notifications | Follows the setting "Notifications", when the terminal window is not focused |

## Prompt

| agy | In xagy |
| :--- | :--- |
| `@file` | Same |
| `!command` | Same. `!cd` is remembered, and the output is added to your next message. |
| Paste images | `Ctrl+V` |
| Write the prompt in an editor | `Alt+E` |
| Vim keys | `/vim` |
| Voice input | Only in agy |

## Settings

`/settings` shows all 26 simple agy settings, saved in the same file that agy uses. xagy only writes the one you change.

- **Used by both:** agent mode at start, tool permission, plan review, files outside the workspace, terminal sandbox, AI credits, messages while agy works, notifications, external editor, model provider.
- **Only change agy's own screen:** rendering mode, clear scrollback on resize, color scheme, copy on select, plain slash text with `-p`, prompt keys, vim starts in INSERT, hide active tasks, prompt history size, conversation list, animation speed, feedback survey, show thinking, tips, terminal cursor, verbosity.

Press `e` there to open `settings.json` in your editor. Lists such as permission rules and trusted folders are edited that way.

## Command line

| agy | xagy |
| :--- | :--- |
| `-c`, `--continue` | Same |
| `-r`, `--resume`, `--conversation <id>` | Same |
| `--model`, `--effort`, `--mode`, `--agent`, `--add-dir` | Same |
| `--sandbox`, `--dangerously-skip-permissions` | Same |
| `-i <prompt>` | Same |
| `-p <prompt>` (print and exit) | Use `agy -p`. It has no screen. |
| `agy update` | Same command, or `/update` |
| `agy mcp`, `agy plugin`, `agy conversations` | Same commands. Both programs see the changes. `/resume` can also delete conversations. |

## When agy gets new features

| New in agy | What happens in xagy |
| :--- | :--- |
| Model, agent mode or thinking level | Appears by itself |
| Skill, or a command agy offers to other programs | Appears in the `/` menu by itself |
| Setting | Press `r` in `/settings` to load Google's current list |
| Way to sign in | Appears in `xagy login` by itself |
| Command on agy's own screen | Type it. xagy does not know it and offers to open agy. |
| New kind of message | Ignored until xagy supports it. The rest keeps working. |

A weekly job in this repository compares xagy with Google's published settings and commands, and opens an issue if something is new.
