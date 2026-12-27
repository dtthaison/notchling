# Notchling Agent transcript, `notchling-agent.v1`

The file `notchling agent` writes for each session. Notchling writes it and reads it, so it never drifts under a tool update. The schema is [protocol/notchling-agent.v1.schema.json](../protocol/notchling-agent.v1.schema.json); the crate's writer and reader are `crates/agent/src/transcript.rs`; the tests check a fixture and every line the writer makes against the schema (`crates/agent/tests/all/transcript_tests.rs`). Why it is its own format: [decision 0026](decisions/0026-notchling-agent.md).

## Where

`<home>/sessions/YYYY/MM/DD/<id>.jsonl`, one JSON object per line. The file is `0600` and its folders `0700`. `<id>` is a random UUID, and the date is the session's start. `<home>` is `NOTCHLING_AGENT_HOME`, or `--home`, or the `agent` folder of Notchling's data folder (`notchling agent home` prints it).

## Lines

Every line has `v` (1), `t` (the kind) and `ts` (milliseconds since 1970). A reader skips a kind it does not know and any line that is not valid. Changes are additive only: a new optional field or a new kind, never a rename or a removal.

| `t` | Fields |
| --- | --- |
| `meta` | `id`, `cwd`, `endpoint`, `api`, `model`, `mode`, `network`, `sandbox`, `toolCalls`, `profile`, `parent?`, `agent` (version), `instructions?` (the files read into the system prompt). The first line. |
| `queued` | `id`, `text`, `delivery` (`steer`, `queue`), `source`, `outbox?`. A message that arrived while a turn ran. |
| `user` | `id`, `text`, `attachments?`, `source` (`terminal`, `notchling`, `phone`, `acp`, `oneshot`, `network`), `outbox?`. A message entering the context. |
| `dropped` | `id`, `reason` (`taken_back`, `stopped`) |
| `turn_start` | `turn`, `model` |
| `assistant` | `id`, `turn`, `blocks`, `interrupted?` (`thinking` blocks are for display only) |
| `permission` | `call`, `tool`, `state` (`waiting`, `allow`, `deny`, `session`, `always`, `ask`), `by`, `reason?`. In Auto mode a command that only looks, in the sandbox with the network off, and an edit inside the folder of a file that nothing starts by itself get `allow` `by` `mode`, and every other call that would ask gets one line `by` `reviewer`: `allow` or `deny` with the reviewer's reason, or `ask` with why the user decides (only the user may decide it, a named Ask rule, a quote of tool output, or a missing, failed or capped reviewer); an `ask` line is followed by the usual `waiting` line, or by `deny` in a `-p` run. A line `by` `reviewer`, and every line of a Bash call with `network: true`, has `detail`, the command as the user sees it; a call with the network ends in `[with the network]`. |
| `tool_result` | `call`, `content`, `error`, `ms`, `cut?`, `spill?`, `id?`, `read?` |
| `usage` | `turn`, `model`, `input`, `cached`, `output`, `reasoning`, `cost?`, `window` |
| `turn_end` | `turn`, `reason` (`done`, `interrupted`, `error`, `max_steps`, `loop`, `budget`, `ask`), `error?` |
| `compaction` | `summary`, `upTo`, `upto?`, `before?`, `after?` |
| `title` | `text` |
| `note` | `kind` (`tools_off`, `no_sandbox`, `retry`, `cut`, `repair`, `network`, `no_end_mark`, `too_long`, `busy`, `reviewer`, `auto`, `ollama_context`), `text` |
| `config` | `model?`, `mode?`, `network?`, `effort?` (a change in the middle of a session) |

Content blocks are Anthropic's: `text`, `thinking`, `tool_use` (`id`, `name`, `input`) and `image` (`path`, `hash`: pictures are files under `<home>/attachments/<id>/`, never inline). The `content` field of a `tool_result` and the `attachments` field of a `user` line hold lists of blocks.

## What is in a one-shot run

`meta`, `user`, `turn_start`, then for each model request an `assistant` line, its `usage` line, and a `tool_result` line for each call, and last a `turn_end`. A key given to the agent is replaced by `***` in every line before it is written.

## Reading the state

Working while a `turn_start` has no `turn_end`; queued messages are `queued` lines with no `user` or `dropped` line yet. A queued message keeps its `id` (`q1`, `q2`, …) in the `user` line that delivers it, so a steer shows up between a `tool_result` and the next `assistant` line, and a queued message starts the next turn. Promoting a queued message to a steer writes no line. A `config` line, written when the model, mode or effort changes, carries only the fields that changed.

A `compaction` adds a summary (the terminal's `/compact`, `session/compact` over [ACP](agent-acp.md), or the agent itself near the context limit) and identifies the last replaced message with `upTo`. The writer also includes the legacy spelling `upto`. The optional `before` and `after` fields count estimated context tokens. All original lines stay in the transcript. On resume, the agent loads the latest summary, then replays the messages after the referenced ID, including messages written before the compaction record itself. Next to the summary the model also gets the text of the user's own messages from before that ID, taken from their `user` lines (not shell runs, check feedback or the message that asks to go on after a network drop): the first one of the session, then the newest, within an eighth of the window and what is left under the summary threshold.

In Phase 1 transcripts, an assistant ID of `a<step>` is read as `a<turn>-<step>` for compaction. A tool result without an ID is read as `r<ordinal>`, counting all tool results from the beginning of the transcript, starting at one.

A successful file `Read` can include a `read` record with the resolved `path` and the SHA-256 `hash` of the full file. Resume restores read-before-write state for retained reads whose current file hash matches.

## Example

```jsonl
{"v":1,"t":"meta","ts":1796380800000,"id":"6f1c...","cwd":"/Users/me/app","endpoint":"local-qwen","api":"openai","model":"qwen3.5-9b","mode":"ask","network":false,"sandbox":"none","toolCalls":"auto","profile":"full","agent":"2.3.0"}
{"v":1,"t":"user","ts":1796380801000,"id":"u1","text":"Fix the failing test","source":"oneshot"}
{"v":1,"t":"turn_start","ts":1796380801010,"turn":1,"model":"qwen3.5-9b"}
{"v":1,"t":"assistant","ts":1796380806000,"id":"a1","turn":1,"blocks":[{"type":"text","text":"Done."}]}
{"v":1,"t":"usage","ts":1796380806001,"turn":1,"model":"qwen3.5-9b","input":5120,"cached":4096,"output":64,"reasoning":0,"window":32768}
{"v":1,"t":"turn_end","ts":1796380806002,"turn":1,"reason":"done"}
```

## Secrets

The endpoint key is never written to the transcript or the spill files: every text goes through the masker first. Known limit: while the agent runs under `notchling secret <entry> -- notchling agent`, the key is in the process environment until the agent removes it at start, so another process of the same user on macOS can read it in that window (`ps eww`). Bash calls never get it.

