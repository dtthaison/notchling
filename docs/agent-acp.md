# Notchling Agent over ACP

`notchling agent acp` serves one session over [ACP](https://agentclientprotocol.com) on stdin and stdout, one JSON-RPC message a line. A terminal session on macOS and Linux serves the same requests on a private socket, so Chat can join it. The server is `crates/agent/src/acp/`.

What it adds to ACP is named `_notchling/…`, apart from `session/compact`. The `initialize` answer says what this agent takes, in `agentCapabilities._meta.notchling`: `queue`, `steer`, `takeBack`, `ask` and `compact`. A client calls an addition only when its flag is `true`; an older agent leaves the flag out.

## Requests

| Request | What it does |
| --- | --- |
| `initialize`, `session/new`, `session/load` | Open the session. |
| `session/prompt` | Runs a turn. Refused while a turn or a compaction runs. |
| `session/set_config_option` | Changes `model`, `mode` or `effort`. |
| `session/cancel` (a notification) | Stops the turn or the compaction that runs. |
| `session/compact` | Summarizes the earlier messages, below. |
| `_notchling/queue`, `_notchling/steer`, `_notchling/take_back` | Leave a message for the running turn or the next one, or take it back. |

## `session/compact`

Does what `/compact [focus]` does in the terminal: it drops old tool results, asks the model for a summary of the earlier messages, keeps the recent ones and writes a `compaction` line to the [transcript](agent-transcript.md), so a session loaded again is the compacted one. `focus` is optional.

```json
{"jsonrpc":"2.0","id":7,"method":"session/compact","params":{"sessionId":"6f1c…","focus":"the parser"}}
```

Before the answer the client gets the new size of the context, as `used` out of `size` estimated tokens:

```json
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c…","update":{"sessionUpdate":"usage_update","used":5210,"size":32768}}}
{"jsonrpc":"2.0","id":7,"result":{"compacted":true}}
```

With no earlier conversation to summarize, nothing changes and no `usage_update` is sent:

```json
{"jsonrpc":"2.0","id":7,"result":{"compacted":false,"reason":"There's no earlier conversation to compact."}}
```

It is an error, and the conversation stays as it was, when:

| `code` | `message` |
| --- | --- |
| `-32602` | `A turn is running: compact once it ends.` |
| `-32602` | `The conversation is already being compacted.` |
| `-32602` | `No session is open: send session/new first.`, `That is not this session.` or `The session is closing.` |
| `-32603` | `Couldn't compact the conversation: …` (the model failed or was stopped, or its summary was empty or cut off) |
| `-32603` | `Couldn't write the conversation summary to the transcript.` |

A compaction holds the same place as a turn. While it runs, `session/prompt` is refused, and a queued or steered message runs after it. In the same way the terminal refuses `/compact` while a turn from Chat runs.

A client that didn't ask for it, such as Chat on a terminal session where the user typed `/compact`, gets `_notchling/turn_start` and `_notchling/turn_end` around it, with the `usage_update` and any `_notchling/note` in between. Both carry `"kind": "compact"`, which the notes of a turn leave out:

```json
{"jsonrpc":"2.0","method":"_notchling/turn_start","params":{"sessionId":"6f1c…","kind":"compact"}}
{"jsonrpc":"2.0","method":"_notchling/turn_end","params":{"sessionId":"6f1c…","kind":"compact","stopReason":"end_turn","compacted":true,"error":null}}
```

`compacted` says whether the conversation was compacted: it is `false` when the compaction failed, was stopped first, or found nothing earlier to summarize. `error` says why a compaction failed. `stopReason` is `cancelled` when it was stopped before it compacted anything, with no `error`; a stop that comes after the summary was saved changes nothing, so it is `end_turn`. If another turn is waiting, its `_notchling/turn_start` can come before this `_notchling/turn_end`.

The daemon counts a compaction as busy, so messages wait for it, but not as a turn: the session's row doesn't turn to working, a restart doesn't ask the session to go on, and on the local API its start is `session.changed` with `change: "working"` and `kind: "compact"`, and its end has `change: "compacted"` with `stop`, `compacted`, `error` if it failed and, when a compaction the daemon asked for found nothing, `reason`, never `turn_ended`. A compaction still running after 10 minutes closes the host. Closing the session ends one with `stop: cancelled` and no `error`. An older daemon ignores `kind` and takes it for a turn.

While it runs, `agent.state` says `compacting: true`, so Chat offers Stop and says that a waiting message waits for the compaction. The phone's `sessions.list` carries `compacting: true` too and leaves the session's state as it is, `done` when no turn runs, so the phone has no finished turn to announce, also when a waiting message is taken back or the host dies.
