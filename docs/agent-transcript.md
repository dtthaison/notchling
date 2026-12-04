# Notchling Agent transcript, `notchling-agent.v1`

The file `notchling agent` writes for each session. Notchling writes it and reads it, so it never drifts under a tool update. The schema is [protocol/notchling-agent.v1.schema.json](../protocol/notchling-agent.v1.schema.json); the crate's writer and reader are `crates/agent/src/transcript.rs`; the tests check a fixture and every line the writer makes against the schema (`crates/agent/tests/transcript_tests.rs`). Why it is its own format: [decision 0026](decisions/0026-notchling-agent.md).

## Where

`<home>/sessions/YYYY/MM/DD/<id>.jsonl`, one JSON object per line. The file is `0600` and its folders `0700`. `<id>` is a random UUID, and the date is the session's start. `<home>` is `NOTCHLING_AGENT_HOME`, or `--home`, or the `agent` folder of Notchling's data folder (`notchling agent home` prints it).

## Lines

Every line has `v` (1), `t` (the kind) and `ts` (milliseconds since 1970). A reader skips a kind it does not know and any line that is not valid. Changes are additive only: a new optional field or a new kind, never a rename or a removal.

| `t` | Fields |
| --- | --- |
| `meta` | `id`, `cwd`, `endpoint`, `api`, `model`, `mode`, `network`, `sandbox`, `toolCalls`, `profile`, `parent?`, `agent` (version), `instructions?` (the files read into the system prompt). The first line. |
| `queued` | `id`, `text`, `delivery` (`steer`, `queue`), `source`, `outbox?`. A message that arrived while a turn ran. |
| `user` | `id`, `text`, `attachments?`, `source` (`terminal`, `notchling`, `phone`, `acp`, `oneshot`), `outbox?`. A message entering the context. |
| `dropped` | `id`, `reason` (`taken_back`, `stopped`) |
| `turn_start` | `turn`, `model` |
| `assistant` | `id`, `turn`, `blocks`, `interrupted?` (`thinking` blocks are for display only) |
| `permission` | `call`, `tool`, `state` (`waiting`, `allow`, `deny`, `session`, `always`), `by`, `reason?` |
| `tool_result` | `call`, `content`, `error`, `ms`, `cut?`, `spill?` |
| `usage` | `turn`, `model`, `input`, `cached`, `output`, `reasoning`, `cost?`, `window` |
| `turn_end` | `turn`, `reason` (`done`, `interrupted`, `error`, `max_steps`, `loop`, `budget`, `ask`), `error?` |
| `compaction` | `summary`, `upto`, `before`, `after` |
| `title` | `text` |
| `note` | `kind` (`tools_off`, `no_sandbox`, `retry`, `cut`, `repair`), `text` |
| `config` | `model?`, `mode?`, `network?`, `effort?` (a change in the middle of a session) |

Content blocks are Anthropic's: `text`, `thinking`, `tool_use` (`id`, `name`, `input`) and `image` (`path`, `hash`: pictures are files under `<home>/attachments/<id>/`, never inline). The `content` field of a `tool_result` and the `attachments` field of a `user` line hold lists of blocks.

## What is in a one-shot run

`meta`, `user`, `turn_start`, then for each model request an `assistant` line, its `usage` line, and a `tool_result` line for each call, and last a `turn_end`. A key given to the agent is replaced by `***` in every line before it is written.

## Reading the state

Working while a `turn_start` has no `turn_end`; queued messages are `queued` lines with no `user` or `dropped` line yet.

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

