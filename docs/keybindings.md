# Keybindings

The keyboard shortcuts, mouse actions and slash commands of `xagy`.
Type `/help` in the app for a short version.

- [Everywhere](#everywhere)
- [What Esc does](#what-esc-does)
- [Prompt](#prompt)
- [`/` and `@` menus](#-and--menus)
- [Chat](#chat)
- [Side panels](#side-panels)
- [Diff view](#diff-view)
- [Pickers and dialogs](#pickers-and-dialogs)
- [Mouse](#mouse)
- [Slash commands](#slash-commands)
- [Vim mode](#vim-mode)

## Everywhere

These work in the prompt, the chat, the side panels and the diff view. A permission request or a question from agy blocks them until you answer it. `Ctrl+C` declines it and interrupts agy.

| Key | Action |
| :--- | :--- |
| `Ctrl+C` | Stop agy. When it is idle, empty the prompt. On an empty prompt, press it twice to quit |
| `Shift+Tab` | Switch to the next agent mode |
| `Ctrl+P` | Resume a past conversation |
| `Alt+M` | Choose the model |
| `Alt+T` | Choose the theme |
| `Alt+U` | Show token usage and account quota |
| `Alt+S` | Open settings |
| `Alt+V` | Talk instead of typing. Press it again to stop |
| `Alt+E` | Write the prompt in your editor (agy's "External editor" setting, then `$VISUAL`, `$EDITOR`) |
| `Alt+1` | Show or hide Thinking |
| `Alt+2` | Show or hide Live Activity |
| `Ctrl+T` | Open the Thinking panel, and expand or collapse the latest thinking block in the chat |
| `Alt+[` / `Alt+]` | Jump to the previous / next prompt in the chat |
| `Ctrl+Y` | Copy the latest code block |
| `Ctrl+G` | Switch between a transparent and a solid background |
| `Ctrl+V` | Attach an image from the clipboard, or a media/PDF file path |
| `Ctrl+Shift+V` | Paste text from the clipboard |
| `Alt+P` | Enlarge the attached image |
| `Alt+X` | Remove the last attached image |
| `Alt+Shift+X` | Remove all attached images |

The side panels need a terminal at least 96 columns wide.

Most of these can be changed with `/keybindings`, or under `[keys]` in the [config file](configuration.md#keys).

## What Esc does

`Esc` closes or cancels the first of these that applies:

1. A permission request or a question from agy (this declines it), or an open dialog. In the session and model pickers, `Esc` clears the filter text first.
2. The `/` or `@` menu.
3. The diff view, if it has focus.
4. Scrolling. If the chat is scrolled up, `Esc` goes back to the bottom.
5. agy, if it is working. Press `Esc` once normally, or twice within 2 seconds in vim mode.
6. Otherwise it moves between the prompt and the chat.

In vim mode the first `Esc` also does its usual job, such as leaving INSERT. Any other key between the two presses cancels the interrupt.

## Prompt

| Key | Action |
| :--- | :--- |
| `Enter` | Send |
| `Shift+Enter`, `Alt+Enter` or `Ctrl+J` | New line |
| `/` as the first character | Open the command menu |
| `@` | Open the file picker |
| `Backspace` in an empty prompt | Remove the last attached image |
| `PageUp` / `PageDown` | Scroll the chat |
| `Tab` | Show or hide the side panels |
| `Esc` | Go to the chat |

If your terminal does not support `Shift+Enter`, use `Alt+Enter` or `Ctrl+J`.

### Move

| Key | Action |
| :--- | :--- |
| `←` `→` `↑` `↓` | Move the cursor |
| `Ctrl+←` / `Ctrl+→`, also with `Alt`, or `Alt+B` / `Alt+F` | Previous / next word |
| `Home` / `End` or `Ctrl+A` / `Ctrl+E` | Start / end of the line |
| `Ctrl+Home` / `Ctrl+End` | Start / end of the prompt |
| `Ctrl+B` / `Ctrl+F` | One character left / right |

### Delete

| Key | Action |
| :--- | :--- |
| `Backspace` / `Delete` or `Ctrl+D` | Character before / at the cursor |
| `Ctrl+Backspace` or `Alt+Backspace` | Previous word. Stops at punctuation, so it removes a path piece by piece |
| `Ctrl+W` | Previous word, up to a space |
| `Ctrl+Delete`, `Alt+Delete` or `Alt+D` | Next word |
| `Ctrl+U` / `Ctrl+K` | To the start / end of the line. At the edge of a line they join it with the one before / after |

`Ctrl+H` also deletes a word, because older terminals send it for `Ctrl+Backspace`.

`Ctrl+Backspace`, `Alt+Backspace`, `Ctrl+W` and `Ctrl+U` work in the filter of the session and model pickers too.

### Undo and history

| Key | Action |
| :--- | :--- |
| `Ctrl+Z` | Undo, about one word at a time |
| `Ctrl+Shift+Z` | Redo. Needs a terminal with the Kitty keyboard protocol |
| `↑` on the first line | Previous sent prompt |
| `↓` on the last line | Next sent prompt, then back to your unsent text |

In vim mode, use `u` and `Ctrl+R` in NORMAL instead of `Ctrl+Z`.

## `/` and `@` menus

Keep typing to filter. A space closes the menu.

| Key | Action |
| :--- | :--- |
| `↑` / `↓` | Move |
| `Enter` | Choose the selected entry |
| `Tab` | Insert the selected entry without running it |
| `Esc` | Close the menu and keep the text |

In the `/` menu, `Enter` runs `xagy` commands at once. For agy's commands it inserts the name so you can add text, then `Enter` sends it. `/compact` and `/learn` are sent at once.

The `@` picker leaves out hidden files and files ignored by git.

## Chat

Press `Esc` in the prompt to get here.

| Key | Action |
| :--- | :--- |
| `j` / `k` or `↓` / `↑` | Scroll one line |
| `PageDown` / `PageUp` | Scroll one page |
| `Home` | Go to the top |
| `G` or `End` | Go to the bottom and follow new output |
| `[` / `]` | Previous / next prompt |
| `t` | Same as `Ctrl+T` |
| `d` or `Enter` | Open the diff view, if files have changed |
| `l` or `→` | Move to the side panel |
| `m` | Choose the model |
| `u` | Show usage |
| `g` | Switch between a transparent and a solid background (not in vim mode) |
| `Tab` | Show or hide the side panels |
| `?` | Show help |
| `i` or `Esc` | Back to the prompt |

## Side panels

The top panel has three tabs: Thinking, Tools and Files. Live Activity is below it and has no keys of its own.

Press `l` or `→` in the chat to move to the top panel.

| Key | Action |
| :--- | :--- |
| `1` / `2` / `3` | Thinking / Tools / Files |
| `l` or `→` | Next tab |
| `h` or `←` | Back to the chat |
| `j` / `k` or `↓` / `↑` | Scroll Thinking, or select a tool or file |
| `d` or `Enter` | Open the diff of the selected tool or file |
| `i` or `Esc` | Back to the prompt |

The other [chat](#chat) keys work here too. `PageUp`, `PageDown`, `Home` and `End` move in the open tab.

## Diff view

| Key | Action |
| :--- | :--- |
| `j` / `k` or `↓` / `↑` | Scroll one line |
| `PageDown` / `PageUp` | Scroll one page |
| `/` | Filter files (`f:pattern`, `-f:pattern`) and diff text |
| `n` / `p` (or `N`) | Next / previous file (within the active filter) |
| `s` | Switch between unified and side by side |
| `q` or `Esc` | Clear active filter, or close |

## Pickers and dialogs

### Permission request

| Key | Action |
| :--- | :--- |
| `↑` / `↓` or `k` / `j` | Select an option |
| `Enter` | Confirm the selected option |
| `y` | Allow once |
| `PageUp` / `PageDown` | Scroll a long command |
| `1` to `9` | Choose that option at once |
| `n` or `Esc` | Decline |

### Question from agy

| Key | Action |
| :--- | :--- |
| `↑` / `↓` | Select |
| `1` to `9` | Choose that answer |
| `Space` | Check or uncheck, if several answers are allowed |
| Any text on "Other" | Type your own answer |
| `PageUp` / `PageDown` | Scroll a long question |
| `Enter` | Answer |
| `Esc` | Skip the question |

### Yes or no

| Key | Action |
| :--- | :--- |
| `Enter` or `y` | Do it |
| `s` | Send the text as a normal message, if offered |
| `Esc`, `n` or `q` | Cancel. The text stays in the prompt |

### Sessions (`Ctrl+P`)

Favorites (★) are on top, then the newest conversations.

| Key | Action |
| :--- | :--- |
| Any text | Filter by title |
| `↑` / `↓` | Select |
| `Enter` | Resume the conversation |
| `Ctrl+Space` | Add or remove a favorite |
| `Ctrl+D` or `Delete` | Delete the conversation, or all selected ones |
| `Tab` | Select several for deleting |
| `Ctrl+A` | Select all in the list, or none |
| `Ctrl+R` | Rename the conversation |
| `Ctrl+N` | Start a new conversation |
| `Esc` | Unselect, clear the filter, or close |

In vim mode the list opens with the filter, and `Ctrl+J` / `Ctrl+K` move. `Esc` switches to the list:

| Key | Action |
| :--- | :--- |
| `j` / `k`, `gg` / `G`, `Ctrl+D` / `Ctrl+U` | Move |
| `Ctrl+Space` or `Space` | Add or remove a favorite |
| `d` or `Delete` | Delete the conversation, or all selected ones |
| `r` | Rename the conversation |
| `/` or `i` | Back to the filter |
| `Enter` | Resume the conversation |
| `Esc` or `q` | Close |

If your system uses `Ctrl+Space` to switch the keyboard layout, click the star instead.

### Deleting conversations

xagy shows what will be deleted and asks first. `y` deletes. `←` / `→` and `Enter` use the buttons, and `Esc` cancels.

- It cannot be undone. The conversations are gone from agy too. Your project files stay.
- Favorites are protected. Remove the star first.
- If the open conversation is deleted, a new one starts.
- xagy cannot see whether a conversation is open in another window. Close it there first.

To delete by age, use `agy conversations clean --older-than 30d` in a terminal. Add `--dry-run` to see what it would delete. This does not protect xagy's favorites.

### Model (`Alt+M`)

| Key | Action |
| :--- | :--- |
| Type | Filter |
| `↑` / `↓` | Select a model |
| `1` to `9` | Jump to that row, if the filter is empty |
| `←` / `→` | Lower / raise the effort |
| `Tab` | Next effort level, back to the first after the last |
| `Enter` | Apply |
| `Esc` | Clear the filter, then close |

On an Orchestrator row, press `→` or `Tab` to set up the planner and executor:

| Key | Action |
| :--- | :--- |
| `Tab` / `Shift+Tab` | Next / previous field |
| `↑` / `↓` | Move between planner and executor. `↑` from the planner returns to the list |
| `←` / `→` | Change the value |
| `Enter` | Apply |
| `Esc` | Back to the list |

### Agent mode (`/mode`)

| Key | Action |
| :--- | :--- |
| `↑` / `↓` or `k` / `j` | Select |
| `Enter` | Apply |
| `Esc` | Close |

### Theme (`Alt+T`)

Themes are previewed as you move.

| Key | Action |
| :--- | :--- |
| `↑` / `↓` or `k` / `j` | Select |
| `←` / `→` or `h` / `l` | Left / right box |
| `Tab` | Switch box |
| `Space` | Go to the right box, or save if you are already there |
| `g` | Switch between a transparent and a solid background |
| `Enter` | Save |
| `q` or `Esc` | Cancel and restore the old theme |

### Settings (`Alt+S`)

| Key | Action |
| :--- | :--- |
| `↑` / `↓` or `k` / `j` | Select |
| `→`, `l`, `Enter` or `Space` | Next value. `Enter` on a text or number lets you type it |
| `←` or `h` | Previous value |
| `/` | Search |
| `e` | Open agy's `settings.json` in your editor |
| `r` | Load Google's current list of agy settings |
| `q` or `Esc` | Close |

### Panels of commands

`/tasks`, `/permissions`, `/rewind`, `/projects` and the others show their keys in the last line. Click a key there to use it.

| Key | Action |
| :--- | :--- |
| `↑` / `↓` or `k` / `j` | Select |
| `PageUp` / `PageDown`, `gg` or `Home`, `G` or `End` | Move further |
| `/` | Filter. While you type a filter, letters are text and not shortcuts |
| `Enter` | Open or choose |
| `Esc` or `q` | Close |

### Image preview (`Alt+P`)

| Key | Action |
| :--- | :--- |
| `←` / `→` or `h` / `l` | Previous / next image |
| `x`, `d`, `Delete` or `Backspace` | Remove the image |
| `q`, `Esc`, `Enter`, `Space` or `Alt+P` | Close |

### Usage, help and lists

| Dialog | Key | Action |
| :--- | :--- | :--- |
| Usage | `r` | Refresh |
| Help and lists | `↑` / `↓` or `k` / `j` | Scroll |
| Help and lists | `PageUp` / `PageDown` | Scroll 12 lines |
| Help | `?` | Close |
| All of them | `q` or `Esc` | Close |

## Mouse

| Action | Result |
| :--- | :--- |
| Wheel over the chat or diff | Scroll it |
| Wheel over the side panels | Scroll the open tab |
| Click a row in a panel | Select it. Click it again to open it |
| Wheel in a menu, picker or settings | Move the selection |
| Wheel in help or lists | Scroll |
| Click the "Tab" chip on the start screen | Show the side panels |
| Click "Jump to bottom" | Go to the end of the chat |
| Click a conversation in the session list | Select it. Click it again to resume |
| `Ctrl` and click a conversation | Select several for deleting |
| Click a hint at the bottom of the session list | Same as its key |
| Click at the start of a row in the session list | Add or remove a favorite |
| Drag over text | Copy it when you release the button |
| Click a row in the `/` or `@` menu | Choose it, like `Enter` |
| Click Thinking, Tools or Files | Open that tab |
| Click an attached image | Enlarge it |
| Click `[×]` on an attached image | Remove it |
| Click `[× Remove]` in the image preview | Remove the image |
| Click `[Esc Close]` or outside the image preview | Close it |
| Click in the theme picker | Preview that theme. Click it again in the right box to save |
| Click outside the theme picker | Cancel |

## Slash commands

These are handled by `xagy`:

| Command | Action |
| :--- | :--- |
| `/new` or `/clear` | Start a new conversation |
| `/resume [text]` | Resume a past conversation, filtered by `text` |
| `/fork [pick\|<n>]` or `/branch` | Continue in a copy of this conversation, or fork from an earlier turn |
| `/btw <question>` | Ask a side question without changing this conversation |
| `/attach <file>` | Attach an image, audio, video, or PDF file |
| `/model [text]` | Choose the model, filtered by `text` |
| `/model <name> <prompt>` | Send one prompt to another model |
| `/effort <level>` | Set the thinking level |
| `/mode [mode]` | Choose the agent mode |
| `/add-dir <folder>` | Add a folder to the workspace |
| `/copy [n]` | Copy the last answer, or the `n`th from the end |
| `/diff` | Show changed files, or `git diff` if agy changed nothing |
| `/context` | Show how full the context window is |
| `/thinking` | Expand or collapse all thinking in the chat |
| `/open <file>` | Open a file in your editor |
| `/usage` or `/quota` | Show token usage and account quota |
| `/settings` or `/config` | Edit agy and xagy settings |
| `/mcp [arguments]` | List MCP servers, or run `agy mcp` with the arguments |
| `/plugins [arguments]` | List plugins, or run `agy plugin` with the arguments |
| `/skills`, `/agents`, `/changelog` | Show the list from agy |
| `/rename [name]` | Rename this conversation |
| `/rewind` or `/undo` | Go back to an earlier message |
| `/artifact` or `/plans` | Read and answer plans agy wrote |
| `/tasks` or `/ps` | Show and stop running commands |
| `/codesearch [text]` or `/cs` | Search code in the workspace |
| `/permissions` | Choose what agy may do without asking |
| `/hooks` | Turn hooks on or off |
| `/projects` | Work in another folder or project |
| `/credits` | Show AI credits |
| `/voice` or `/record` | Talk instead of typing |
| `/remote-control` | Use agy on this computer from another device |
| `/keybindings` or `/keys` | Change shortcuts |
| `/statusline`, `/title` | Choose what the top line and the window title show |
| `/feedback` or `/bug` | Report a problem |
| `/theme`, `/glass`, `/vim` | Change how xagy looks and works |
| `/login`, `/logout` | Sign in or out |
| `/doctor` | Check for problems and how to fix them |
| `/reconnect` | Restart agy and reopen the conversation |
| `/update` | Update agy |
| `/agy` | Open this conversation in agy itself |
| `/help`, `/quit` | Show help, quit |

The menu also lists the commands that agy provides. Those are sent to agy. If both have a command with the same name, `xagy` uses its own.

If nothing knows a command, xagy asks before it sends it, so a typo does not use up a prompt. Text that starts with a path, such as `/etc/hosts`, is sent normally.

`!command` runs a shell command. The output is shown in the chat and added to your next message.

The line above the prompt shows the folder it runs in. It is hidden while you write to agy. `!cd` changes the folder:

- Before your first message, agy moves to the new folder too.
- Later, agy stays in the folder where the conversation started. `/new` starts a conversation in the new folder.

## Vim mode

Vim mode is off by default. Turn it on or off in one of these ways:

- Type `/vim`.
- Change **Vim mode** in settings (`Alt+S`).
- Set it in the [config file](configuration.md):

  ```toml
  [ui]
  vim_mode = true
  ```

`/vim` and the settings dialog save your choice.

### Modes

The current mode is shown below the prompt. You start in INSERT.

| Mode | Use | Leave |
| :--- | :--- | :--- |
| INSERT | Type text. All [prompt](#prompt) keys work, except that `Esc` goes to NORMAL and `Ctrl+Z` is not used | `Esc` to NORMAL |
| NORMAL | Move and edit | `i` to INSERT, `Esc` to the chat |
| VISUAL | Select characters | `Esc` or `v` to NORMAL |
| V-LINE | Select lines | `Esc` or `V` to NORMAL |
| VIEW | Read the chat, side panels or diff | `i` to INSERT. `Esc` to the prompt, or to close the diff |

`Ctrl+[` is the same as `Esc`.

`Enter` sends the prompt in both INSERT and NORMAL. To add a line in NORMAL, use `o` or `O`.

Pasting text in any mode switches to INSERT.

### Motions

Put a number first to repeat a motion, such as `3w`, or typed text, such as `3ix` and `Esc`. `5G` and `5gg` go to line 5.

| Key | Moves to |
| :--- | :--- |
| `h` `j` `k` `l` or arrow keys | Left, down, up, right |
| `Backspace` / `Space` | Left / right |
| `w` / `b` / `e` | Next word / previous word / end of word. `Ctrl+→` / `Ctrl+←` also work |
| `W` / `B` / `E` | The same, for words separated by spaces |
| `0` or `Home` | Start of the line |
| `^` or `_` | First character that is not a space |
| `$` or `End` | End of the line |
| `gg` / `G` | First / last line |
| `{` / `}` | Previous / next empty line |
| `%` | Matching `()`, `[]` or `{}` |
| `f` / `F` + character | Next / previous match on the line |
| `t` / `T` + character | Just before the next / just after the previous match on the line |
| `;` / `,` | Repeat the last `f`, `F`, `t` or `T` / in the other direction |

### Operators

An operator needs a motion or a text object after it.

| Key | Action |
| :--- | :--- |
| `d` | Delete |
| `c` | Change: delete, then INSERT |
| `y` | Yank (copy) |
| `dd` / `cc` / `yy` | The whole line |

Examples: `dw`, `d2w`, `2dd`, `c$`, `yG`, `dt)`, `ciw`, `da"`.

### Text objects

Use these after an operator or in VISUAL. `i` selects the inside. `a` also takes the quotes or brackets, or the space next to a word.

| Keys | Object |
| :--- | :--- |
| `iw` / `aw` | Word |
| `iW` / `aW` | Word separated by spaces |
| `i"` / `a"`, also with `'` or `` ` `` | Quoted text on the line |
| `i(` / `a(`, also with `)` or `b` | Parentheses |
| `i[` / `a[`, also with `]` | Square brackets |
| `i{` / `a{`, also with `}` or `B` | Braces |
| `i<` / `a<`, also with `>` | Angle brackets |

### Other NORMAL keys

| Key | Action |
| :--- | :--- |
| `i` / `a` | Insert before / after the cursor |
| `I` / `A` | Insert at the start / end of the line |
| `o` / `O` | New line below / above |
| `x` or `Delete` | Delete the character |
| `X` | Delete the character before the cursor |
| `s` / `S` | Change the character / line |
| `D` / `C` | Delete / change to the end of the line |
| `Y` | Yank the line |
| `p` / `P` | Put after / before the cursor |
| `r` + character | Replace the character |
| `~` | Switch upper and lower case |
| `J` | Join with the next line |
| `v` / `V` | Start VISUAL / V-LINE |

### Visual mode

Motions, counts and text objects extend or set the selection.

| Key | Action on the selection |
| :--- | :--- |
| `d` or `x` | Delete |
| `c` or `s` | Change |
| `y` | Yank |
| `p` or `P` | Replace it with the yanked text |
| `r` + character | Replace every character |
| `~` / `u` / `U` | Switch case / lower case / upper case |
| `J` | Join the lines |
| `o` | Move to the other end |
| `v` / `V` | Switch between VISUAL and V-LINE |

### Undo and repeat

| Key | Action |
| :--- | :--- |
| `u` | Undo |
| `Ctrl+R` | Redo |
| `.` | Repeat the last change |

Everything typed in one visit to INSERT is one undo step. `u` and `.` take a count, such as `3u`.

`.` does not repeat changes made in VISUAL or V-LINE, or inserts where you used `↑`, `↓`, a paste, or a `/` or `@` menu entry.

### History, menus and help

| Key | Where | Action |
| :--- | :--- | :--- |
| `k` / `j` | NORMAL, on the first / last line | Previous / next prompt from history |
| `/` or `:` | NORMAL, empty prompt | Open the command menu |
| `?` | NORMAL | Show help |
| `Ctrl+N` / `Ctrl+P` | `/` and `@` menus | Move down / up |
| `Ctrl+J` / `Ctrl+K` | `/` and `@` menus, session and model pickers | Move down / up |

`k` starts history only from an empty prompt, so it never replaces a draft.

### Keys outside the prompt

These work in the chat, the side panels and the diff view. The normal keys for each still work, except `g`. Use `Ctrl+G` to change the background.

| Key | Action |
| :--- | :--- |
| `gg` / `G` | Top / bottom |
| `Ctrl+D` / `Ctrl+U` | Half a page down / up |
| `Ctrl+F` / `Ctrl+B` | One page down / up |

`Ctrl+D` and `Ctrl+U` also scroll the chat while you are in NORMAL, VISUAL or V-LINE. In INSERT they delete, as in the [prompt](#delete).

### Not supported

- Search: `/`, `?`, `n`, `N`, `*`, `#`
- Ex commands such as `:w` or `:s`. `:` opens the command menu
- Named registers and the system clipboard. Yanked text stays inside the prompt editor
- Macros and marks
- Block selection. `Ctrl+V` attaches an image
- Replace mode (`R`)
- Indent and case operators: `>`, `<`, `=`, `gu`, `gU`, `g~`
- `g` commands other than `gg`
- Sentence, paragraph and tag text objects: `is`, `ip`, `it`
- Custom mappings for vim keys. `/keybindings` changes only the other shortcuts
