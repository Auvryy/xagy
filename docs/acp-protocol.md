# How xagy talks to agy

xagy starts `agy acp --disable-telemetry` as a child process and speaks the Agent Client Protocol (ACP) with it: JSON-RPC 2.0 over stdin and stdout, one JSON object per line.

The wire facts below were observed with **agy 1.6.5**. Other versions may differ. What xagy does with them comes from the code:

| File | Role |
| :--- | :--- |
| `src/acp/backend.rs` | The `AcpBackend` trait and the `BackendEvent` enum. The rest of the app only knows these. |
| `src/acp/protocol.rs` | Serde types for results, updates and permission requests. |
| `src/acp/stdio.rs` | Spawns the process, writes requests, reads and routes messages. |
| `src/acp/mock.rs` | Offline backend for `--demo`, `--snapshot` and tests. It does not use JSON-RPC. |

## Starting the process

The command and arguments come from `[backend]` in the config. `--dangerously-skip-permissions` and `--sandbox` are appended when those options are on and the arguments do not already contain them. The child is killed when the backend is dropped.

xagy does not change the child's working directory. The workspace is sent as `cwd` in the session requests.

Three tasks run next to the app:

- The writer sends queued lines to stdin.
- The stdout reader routes each line (see below).
- The stderr reader forwards each non-empty line as `BackendEvent::StderrLine`.

## Message routing

The stdout reader looks at two fields:

| `method` | `id` | Meaning | Handling |
| :--- | :--- | :--- | :--- |
| yes | yes | Request from agy | `session/request_permission` and `elicitation/create` are handled. Others get the error `-32601`, so agy does not wait for an answer. |
| yes | no | Notification | Only `session/update` is handled |
| no | yes | Response | Matched to the waiting request by its numeric id |

When stdout closes, all waiting requests fail and the app gets `BackendEvent::Disconnected`. New requests fail at once. The app then offers to start agy again, which makes a new backend and loads the session.

## Methods xagy sends

| Method | Params | When |
| :--- | :--- | :--- |
| `initialize` | See below | Once at startup |
| `session/new` | `cwd`, `mcpServers: []` | Startup, `/new`, `/clear`, `Ctrl+N` in the session list. Also `additionalDirectories` if folders were added. |
| `session/load` | `sessionId`, `cwd`, `mcpServers: []` | `--session`, `--continue`, picking a session in the list, reconnecting |
| `session/resume` | Same as load | `/add-dir`. Reopens the session without replaying it. |
| `session/fork` | Same as load, plus optional `_meta.jetbrains.air.fork.messageId` | `/fork` (latest or per-turn) and `/btw`. Returns a new `sessionId`. |
| `session/list` | `cwd` | Opening the session list |
| `session/prompt` | `sessionId`, `prompt` | Sending a prompt |
| `session/cancel` | `sessionId` | Interrupting. This is a notification, so it has no `id` and no response. |
| `session/set_model` | `sessionId`, `modelId` | Choosing a model, or restoring the last one in a new session |
| `session/set_mode` | `sessionId`, `modeId` | `Shift+Tab` or `/mode` |
| `session/set_config_option` | `sessionId`, `configId`, `value` | `/effort` |
| `session/close` | `sessionId` | Before opening agy on the same conversation, `/add-dir`, after `/btw`, `--smoke-test` |
| `authenticate` | `methodId` | `xagy login` |
| `logout` | none | `xagy logout` |

xagy sends an empty `mcpServers` list. MCP servers configured in agy are agy's own business.

### initialize

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "initialize",
  "params": {
    "protocolVersion": 1,
    "clientCapabilities": {
      "fs": { "readTextFile": false, "writeTextFile": false },
      "terminal": false,
      "auth": { "terminal": true },
      "elicitation": { "form": {} }
    },
    "clientInfo": { "name": "xagy", "version": "<version of xagy>" }
  }
}
```

`fs` and `terminal` are `false`: agy reads files, writes files and runs commands itself. `auth.terminal` makes agy offer its terminal login. Without `elicitation.form`, agy cannot ask questions.

xagy uses `agentInfo.name` from the result. `--smoke-test` also prints `protocolVersion`. `authMethods` fill the menu of `xagy login`. A method of type `terminal` is run as `agy acp` plus its `args`, which is `--login`. The others use `authenticate`.

When agy is signed out, `session/new` fails with code `-32000` and "Authentication required".

### Session results

`session/new` and `session/load` return the session state. The parts xagy reads:

```json
{
  "sessionId": "...",
  "models": {
    "currentModelId": "...",
    "availableModels": [{ "modelId": "...", "name": "..." }]
  },
  "modes": {
    "currentModeId": "default",
    "availableModes": [{ "id": "default", "name": "Default", "description": "..." }]
  },
  "configOptions": [
    { "id": "thought_level", "name": "...", "currentValue": "high",
      "options": [{ "value": "low", "name": "Low" }] }
  ]
}
```

The mode ids seen were `default`, `accept-edits`, `auto` and `plan`. The config options seen were `model`, `thought_level` and `mode`.

`session/load` replays the old conversation as `session/update` notifications, including tool calls and their diffs. xagy builds the chat from them in the same way as live output.

`session/list` returns `{ "sessions": [{ "sessionId", "cwd", "title", "updatedAt" }] }`.

## Prompts

```json
{
  "jsonrpc": "2.0",
  "id": 6,
  "method": "session/prompt",
  "params": {
    "sessionId": "...",
    "prompt": [
      { "type": "image", "data": "<base64>", "mimeType": "image/png" },
      { "type": "audio", "data": "<base64>", "mimeType": "audio/wav" },
      { "type": "resource", "resource": { "uri": "file:///...", "mimeType": "application/pdf", "blob": "<base64>" } },
      { "type": "text", "text": "..." }
    ]
  }
}
```

Images (including `.heic`/`.heif` sent verbatim without PNG transcoding), audio, and embedded media resources (`audio/*`, `video/*`, `application/pdf`) come before the text. The text block is left out when there is only an attachment. `@file` references are sent as plain text. Commands from agy, such as `/compact`, are also sent as ordinary prompt text.

The response arrives only when the whole turn is over (and may also include `_meta.antigravity.turnUsage`):

```json
{
  "stopReason": "end_turn",
  "usage": {
    "inputTokens": 14463,
    "outputTokens": 84,
    "cachedReadTokens": 10191,
    "cachedWriteTokens": 0,
    "thoughtTokens": 36,
    "totalTokens": 24738
  }
}
```

`start_prompt` does not wait for it. It writes the request and returns. A separate task waits for the response and sends `BackendEvent::PromptFinished`. The app uses `stopReason`, `inputTokens` and `outputTokens`.

## Updates xagy handles

While a turn runs, agy sends `session/update` notifications. `params.update.sessionUpdate` names the kind:

| Kind | Content | Effect in xagy |
| :--- | :--- | :--- |
| `user_message_chunk` | `content: { type, text }` | Adds to the user turn (seen when a session is replayed) |
| `agent_thought_chunk` | `content: { type, text }`, optional `messageId` | Adds to the thinking text and records the turn's fork ID |
| `agent_message_chunk` | `content: { type, text }`, optional `messageId` | Adds to the answer and records the turn's fork ID |
| `tool_call`, `tool_call_update` | See below | Creates or updates the tool with that `toolCallId` |
| `available_commands_update` | `availableCommands: [{ name, description }]` | Fills the `/` menu |
| `config_option_update` | `configOptions` | Updates the current model and mode |
| `session_info_update` | `title` | Stores the session title |
| `usage_update` | `used`, `size` | Context usage. The observed size was 1048576. |
| `current_mode_update` | `currentModeId` | Updates the mode. xagy accepts it, but it was not in the observed traffic. |

In `config_option_update`, the model value may lack the thinking level. If it matches no known model id, xagy tries `<model>-<thought_level>`.

The commands agy offered were `goal`, `compact`, `schedule`, `browser`, `plan`, `grill-me`, `teamwork`, `learn` and `boost`, plus installed skills.

### Tool calls

Both tool updates carry `toolCallId`, `name`, `args`, `status`, `kind`, `title`, `locations`, `rawInput`, `rawOutput`, `content`, and optional `_meta.antigravity.autoReview`. Only `toolCallId` is required by xagy.

- **Status:** `completed`, `failed` (or `error`) and `pending` are recognized. Anything else counts as in progress. An update without a status keeps the old one.
- **Diffs:** file edits include `{ "type": "diff", "path", "oldText", "newText" }` in `content`. xagy builds its diff view from this and does not read the file from disk.
- **Output:** text is taken from `text` and `content` blocks and from `rawOutput`. Only the last 2000 characters are kept.
- **Command line:** taken from well-known keys in `args` or `rawInput`, such as `CommandLine`, `command` or `Path`.
- **Auto-review:** `_meta.antigravity.autoReview` reports whether a tool call was auto-approved or escalated in `auto` / `accept-edits` modes.

## Permissions

agy asks with a request of its own, `session/request_permission`. Its params hold `sessionId`, `toolCall`, `options` (where each option has `optionId`, `name` and `kind`), and optional `_meta.antigravity.autoReview`.

When per-turn forking is requested, `session/fork` accepts `_meta`:

```json
{ "_meta": { "jetbrains": { "air": { "fork": { "messageId": "step-5" } } } } }
```

```text
agy   -> request  session/request_permission (id 12)
xagy     shows the permission dialog
xagy  -> response (id 12)
```

Choosing an option sends its `optionId`:

```json
{ "jsonrpc": "2.0", "id": 12, "result": { "outcome": { "outcome": "selected", "optionId": "..." } } }
```

`Esc` or `n` sends `cancelled`, not one of the reject options:

```json
{ "jsonrpc": "2.0", "id": 12, "result": { "outcome": { "outcome": "cancelled" } } }
```

The response reuses the `id` from agy exactly as it came. The options are shown in the order and with the names agy sends. xagy never answers by itself. If agy offers no "always" option, xagy can add one for simple commands: it saves a permission rule in agy and allows the request. `--dangerously-skip-permissions` is passed on to agy.

## Questions

agy asks the user with the request `elicitation/create`:

```json
{
  "sessionId": "...",
  "mode": "form",
  "message": "The agent has a question.",
  "requestedSchema": {
    "type": "object",
    "properties": {
      "q1": { "type": "string", "title": "Tea or coffee?",
              "oneOf": [{ "const": "1", "title": "Tea" }, { "const": "2", "title": "Coffee" }] },
      "q1_other": { "type": "string" }
    }
  }
}
```

The answer is `{ "action": "accept", "content": { "q1": "2" } }`, or `{ "action": "cancel" }`. A field named `<key>_other` becomes the "Other" row of that question.

Permission requests and questions that arrive while one is open wait in line.

## Interrupting

```text
xagy  -> session/prompt   (request, id 6)
agy   -> session/update   ...
xagy  -> session/cancel   (notification)
agy   -> response (id 6)  { "stopReason": "cancelled" }
```

`session/cancel` has no reply of its own. The turn is over only when the prompt request finishes. Until then the app shows "Stopping".

When the response says `cancelled`, the app marks unfinished tools as failed, because they get no further updates, and adds an "Interrupted" line to the chat. An error response that arrives while an interrupt is pending is treated the same way.

## What xagy ignores

- Lines on stdout that are not JSON.
- Notifications other than `session/update`.
- Unknown `sessionUpdate` kinds, and unknown block types in tool `content`.
- Updates and permission requests that do not match the types in `src/acp/protocol.rs`. They are dropped without a message.
- Unknown fields, such as `_meta`.
- Updates for sessions other than the open one and the current `/btw` question.

Keep fields in `src/acp/protocol.rs` optional with `#[serde(default)]` where possible. One missing required field drops the whole message.

## Offered by agy, not used by xagy

Observed in the `initialize` result of agy 1.6.5:

- **Prompt capabilities:** `image`, `audio`, and `embeddedContext` (`xagy` sends `image`, `audio`, and embedded `resource` blocks for audio, video, and PDF).
- **MCP capabilities:** `mcpCapabilities.http: true` (xagy sends `mcpServers: []` and lets agy load its configured servers).
- **`_meta.antigravity`:** `tier` and `systemPrompt.append` are unused by xagy; `autoReview` and `turnUsage` are supported. The session result also includes `_meta.antigravity.tier`.

## Not part of ACP

Some features bypass the protocol (`src/app/agy_data.rs`, `src/app/models.rs`):

- `/usage` calls `RetrieveUserQuotaSummary` on agy's local server (showing the last cached quota at startup until the live call finishes). If that fails, it runs `agy usage --json`, which takes seconds. Quota buckets may include `remaining_fraction`, `remaining_amount` (counted buckets), or omit both when unavailable. It refreshes immediately when `/usage` opens, after each turn (plus a short follow-up), when the terminal window regains focus, and periodically while open or shown in the status bar.
- `/rename`, `/rewind`, `/artifact`, `/projects`, the background commands in `/tasks` and voice input also use agy's local server (`src/acp/agy_api.rs`). It listens on `127.0.0.1` and only accepts requests with a token that xagy makes at each start. Google does not document it.
- `/mcp`, `/plugins`, `/agents` and `/changelog` run the `agy` command with that name.
- `xagy login` (`--status`, `--no-browser`), `xagy logout`, and `xagy doctor` use `agy login` / `agy logout` when available and fall back to ACP `authenticate` / `logout`.
- `/agy` runs `agy --conversation <id>` in the terminal.
- Deleting in the session list runs `agy conversations clean`. If one ID is unknown, agy deletes none, so xagy leaves that one out and tries again. A running `agy acp` keeps listing deleted sessions it had open, so xagy hides them.
- agy saves a session as soon as it is opened. xagy deletes the ones it opened but never sent a message to, when it leaves them and when it ends, also if the terminal window is closed.
- After `/btw`, `agy conversations clean --yes <id>` removes the copy that was made for it.
- `/settings` and the model picker read and write `~/.gemini/antigravity-cli/settings.json` (including `usageIndicators`: `context`, `quota`, `reset`).

The commands and the settings file are those of `agy`, even if `[backend] command` names another agent. xagy then does not delete unused sessions by itself.

## Checking a new agy version

```bash
xagy --smoke-test
```

This runs `initialize`, `session/list`, `session/new` and `session/close` against the real backend and prints one `SMOKE_TEST_OK` line. It does not send a prompt, so check streaming, permissions and interrupting by hand.
