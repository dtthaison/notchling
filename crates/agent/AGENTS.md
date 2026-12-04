# notchling-agent

Notchling's own agent: `notchling agent` (wired in `crates/notchlingd/src/agent_cli.rs`). A library crate, no async runtime, no second binary. Why: [decision 0026](../../docs/decisions/0026-notchling-agent.md). Phase 1 parts A, B and C are built: the Chat Completions provider, the capability probe, the transcript, `-p`, the tools, the permission modes, the output caps, the terminal session, resume, instructions, text tool calls and argument repair. Steer and queue (Phase 5) are not built.

## Files

- `cli.rs`: arguments, `Deps` (environment, HTTP client, cancel flag, default home, retry delays: every test fake goes in here), the exit codes, the timeout watchdog. `run` is the only entry.
- `endpoint.rs`: an endpoint is a Vault entry read from the environment (`<PREFIX>_TOKEN`, `<PREFIX>_URL`, as `notchling secret <entry> -- cmd` sets them), or `--base-url`. It removes both from the environment, and `auth_for` sends the key only to the host of the entry's URL. Plain http needs `--allow-http` and is refused for a public host, and with a key allowed only for loopback and Tailscale.
- `secrets.rs`: `Secret`, `Masker` (streaming, over the engine's Redactor). Every text that leaves the agent (output, transcript, errors, tool results) goes through the masker.
- `provider/`: the `Provider` trait and `openai.rs` (stream, assemble `tool_calls` deltas by index, usage, retry on 429 and 5xx with Retry-After, one retry of a stream cut before anything showed). A 400 or 422 that mentions tools is `ProviderError::Tools`.
- `catalog.rs`: the probe (one tiny request with a tool) and `ToolsMode`. `SERVING_FIX` is the text for vLLM's `--enable-auto-tool-choice --tool-call-parser`.
- `run/`: `Session::run` is the loop (turn budget, token budget, `guard.rs` the doom loop: the same call three times). On `ProviderError::Tools` in `auto` it turns tools off and asks again.
- `tools/`: the `Tool` trait (`class`: Read, Free, Edit, Shell or Question; `detail` and `grant` for the prompt) and `Registry::standard()`, which `cli.rs` builds: `read.rs` (pages of 2000 lines or 50 KiB), `write.rs`, `edit.rs` with `edit_match.rs` (four tiers: exact, quotes and dashes, whitespace by line, indentation by line; a miss shows the closest lines), `glob.rs` and `grep.rs` over `walk.rs` (the `ignore` walker, 100 results), `bash.rs`, `todo.rs`, `ask.rs`. `paths.rs` confines every path to the folder and the session's spill folder (not the temp folder), links resolved. `Read` refuses anything but a regular file and files over 256 MiB. `ledger.rs` is read-before-write (a hash of what `Read` saw). `spill.rs` cuts output over 2000 lines or 50 KiB, keeps head and tail and saves the whole text to `<session>/spill/<n>-<call>.txt`. `echo.rs` is a test tool only.
- `permission.rs`: `Mode` (`ask`, `plan`; `edits` and `full` say not yet), `Permissions::decide` (a `permission` line per gated call: Write, Edit, Bash and Ask), the `Prompter` trait and `TerminalPrompter` (y, s, n over any reader and writer; on a terminal `Lines::drainer` drops typed-ahead lines before each prompt). A session grant (`s`) for Write and Edit covers one folder, never a path under `.git` or a dot folder or dot file (`tools::edit_grant`); every prompt text goes through `display::plain`, which shows control characters as escapes, and `display::command` shows a Bash command whole up to 40 lines or 4 KiB. Without a prompter the run is headless: what would ask is refused with a note, counted in `Outcome.denied` and listed in `denials`.
- `transcript.rs`: the writer and reader of `notchling-agent.v1` ([docs/agent-transcript.md](../../docs/agent-transcript.md)).
- `repl.rs`: the terminal session. `Lines` reads the input on its own thread, so Ctrl-C (the cancel flag) is seen at the prompt; `Lines::share` gives the `TerminalPrompter` the same input, one line at a time. `Out` is the shared output. `/help`, `/todos`, `/exit`; a second Ctrl-C at the prompt leaves. `Deps.terminal` holds the input and output (stdin and stdout in the daemon, buffers in tests); no terminal and no `-p` is exit 2.
- `store.rs`: lists sessions (`notchling agent sessions`), `find` by id or prefix, `latest` for a folder; it skips a `<id>/` folder beside `<id>.jsonl`. `--resume` and `--continue` read the transcript with `Session::resume` (calls without a result get an "Interrupted" one) and append to the same file with `Writer::append_to`; model, folder and endpoint default from the meta line.
- `instructions.rs`: `AGENTS.md` from the git root down to the folder (`CLAUDE.md` where a folder has no `AGENTS.md`), then `AGENTS.md` in the agent home, in that order and cut at 32 KB with a note; the system prompt is the base text plus these, so the prefix stays the same for the whole session. The files are listed in the meta line (`instructions`). `@path` imports are not read yet.
- `provider/textform.rs`: `Splitter` takes `<think>` out of the shown text (kept as reasoning) and holds back `<tool_call>` and `<function=` blocks; `calls_from` turns Hermes JSON and Qwen3-Coder XML calls into tool calls when the request had tools; `repair_json` (fences, trailing commas, single quotes, raw newlines, missing closers) is what `ToolCall::arguments` uses; `schema_error` and `coerce` check and fix arguments against a tool's schema. A bad call gets the problem and the schema as its result; the third bad call in a row ends the turn.
- `output.rs`: `text`, `json` and `stream-json`, tokens and cost (`self-hosted` for a local endpoint without a price).

## The engine side

`crates/engine/src/providers/http_stream.rs` is the streaming client (rustls, chunked and length bodies, a 250 ms read tick that checks the cancel flag, plain http only when asked) with `ScriptedStream`, the fake; `sse.rs` is the SSE reader.

## Seams for the next parts

- Part C needs from part B: the REPL builds a `TerminalPrompter` over stdin and its own writer and passes `Permissions::new(mode, Some(prompter))` to `Session::with_permissions` (`-p` stays headless); `Session::todos()` is the plan for a status line; a session's folder is `<transcript path without .jsonl>/`, so listing sessions must skip folders; the spill folder is inside it. Bash has no `cd` carry and no sandbox yet; the key is never in its environment (names ending in `_TOKEN`, `_URL`, `_KEY`, `_SECRET`, `_PASSWORD`, `_USERNAME` or `_CREDENTIALS` are dropped).
- Part C (terminal, resume, instructions, repair): the terminal session is the branch in `cli::run_prompt` that returns "isn't built yet"; resume reads `transcript::read` into `Session`'s messages; the text tool-call parser sits where `Assembly` ends in `provider/openai.rs` (`ToolSupport::Text` is already probed); `<think>` parsing goes in the same place.
- The context window comes from `Provider::models` (the terminal session and `--probe`), else `DEFAULT_CONTEXT`; a catalog of known models doesn't exist yet. Not built: argument aliases (`bash` to `Bash` works by case only), `/compact`, the read-before-write ledger is not rebuilt on resume.

## Things that bite

- The key lives in the environment of the process: children inherit the environment after the scrub, so nothing may re-add it, and a test must set the variables in a `MapEnv`, never in the real environment.
- A test that opens a socket needs a deadline; the loopback test uses `--timeout`.
- No comments in code and no `println` outside `cli.rs`'s writers: output goes through the `out` and `err` it is given.

## Known limits

- The key is in the agent process's environment from `notchling secret <entry> -- agent` until the agent removes it at start; on macOS another process of the same user can read it in that window (`ps eww`). Bash never gets it, and nothing is written to disk. A key file or a descriptor handed over instead of the environment is not built.
- A call whose arguments were repaired (closed strings or brackets) is never run when the answer was cut (`finish_reason: length`, or the stream ended with neither a finish reason nor `[DONE]`): the model gets a bad-call result and sends it again.
- `Read` reads a whole file (up to 256 MiB) before it pages, because the read-before-write check hashes all of it.
