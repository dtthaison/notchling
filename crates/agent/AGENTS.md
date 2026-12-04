# notchling-agent

Notchling's own agent: `notchling agent` (wired in `crates/notchlingd/src/agent_cli.rs`). A library crate, no async runtime, no second binary. Why: [decision 0026](../../docs/decisions/0026-notchling-agent.md). Phase 1 parts A and B are built: the Chat Completions provider, the capability probe, the transcript, `-p`, the tools, the permission modes and the output caps.

## Files

- `cli.rs`: arguments, `Deps` (environment, HTTP client, cancel flag, default home, retry delays: every test fake goes in here), the exit codes, the timeout watchdog. `run` is the only entry.
- `endpoint.rs`: an endpoint is a Vault entry read from the environment (`<PREFIX>_TOKEN`, `<PREFIX>_URL`, as `notchling secret <entry> -- cmd` sets them), or `--base-url`. It removes both from the environment, and `auth_for` sends the key only to the host of the entry's URL. Plain http needs `--allow-http` and is refused for a public host, and with a key allowed only for loopback and Tailscale.
- `secrets.rs`: `Secret`, `Masker` (streaming, over the engine's Redactor). Every text that leaves the agent (output, transcript, errors, tool results) goes through the masker.
- `provider/`: the `Provider` trait and `openai.rs` (stream, assemble `tool_calls` deltas by index, usage, retry on 429 and 5xx with Retry-After, one retry of a stream cut before anything showed). A 400 or 422 that mentions tools is `ProviderError::Tools`.
- `catalog.rs`: the probe (one tiny request with a tool) and `ToolsMode`. `SERVING_FIX` is the text for vLLM's `--enable-auto-tool-choice --tool-call-parser`.
- `run/`: `Session::run` is the loop (turn budget, token budget, `guard.rs` the doom loop: the same call three times). On `ProviderError::Tools` in `auto` it turns tools off and asks again.
- `tools/`: the `Tool` trait (`class`: Read, Free, Edit, Shell or Question; `detail` and `grant` for the prompt) and `Registry::standard()`, which `cli.rs` builds: `read.rs` (pages of 2000 lines or 50 KiB), `write.rs`, `edit.rs` with `edit_match.rs` (four tiers: exact, quotes and dashes, whitespace by line, indentation by line; a miss shows the closest lines), `glob.rs` and `grep.rs` over `walk.rs` (the `ignore` walker, 100 results), `bash.rs`, `todo.rs`, `ask.rs`. `paths.rs` confines every path to the folder, the temp folder and the session's spill folder, links resolved. `ledger.rs` is read-before-write (a hash of what `Read` saw). `spill.rs` cuts output over 2000 lines or 50 KiB, keeps head and tail and saves the whole text to `<session>/spill/<call>.txt`. `echo.rs` is a test tool only.
- `permission.rs`: `Mode` (`ask`, `plan`; `edits` and `full` say not yet), `Permissions::decide` (a `permission` line per gated call: Write, Edit, Bash and Ask), the `Prompter` trait and `TerminalPrompter` (y, s, n over any reader and writer). Without a prompter the run is headless: what would ask is refused with a note, counted in `Outcome.denied` and listed in `denials`.
- `transcript.rs`: the writer and reader of `notchling-agent.v1` ([docs/agent-transcript.md](../../docs/agent-transcript.md)).
- `output.rs`: `text`, `json` and `stream-json`, tokens and cost (`self-hosted` for a local endpoint without a price).

## The engine side

`crates/engine/src/providers/http_stream.rs` is the streaming client (rustls, chunked and length bodies, a 250 ms read tick that checks the cancel flag, plain http only when asked) with `ScriptedStream`, the fake; `sse.rs` is the SSE reader.

## Seams for the next parts

- Part C needs from part B: the REPL builds a `TerminalPrompter` over stdin and its own writer and passes `Permissions::new(mode, Some(prompter))` to `Session::with_permissions` (`-p` stays headless); `Session::todos()` is the plan for a status line; a session's folder is `<transcript path without .jsonl>/`, so listing sessions must skip folders; the spill folder is inside it. Bash has no `cd` carry and no sandbox yet; the key is never in its environment (names ending in `_TOKEN`, `_URL`, `_KEY`, `_SECRET`, `_PASSWORD`, `_USERNAME` or `_CREDENTIALS` are dropped).
- Part C (terminal, resume, instructions, repair): the terminal session is the branch in `cli::run_prompt` that returns "isn't built yet"; resume reads `transcript::read` into `Session`'s messages; the text tool-call parser sits where `Assembly` ends in `provider/openai.rs` (`ToolSupport::Text` is already probed); `<think>` parsing goes in the same place.
- The context window is `DEFAULT_CONTEXT` until `/models` is read for it (`Provider::models` is ready).

## Things that bite

- The key lives in the environment of the process: children inherit the environment after the scrub, so nothing may re-add it, and a test must set the variables in a `MapEnv`, never in the real environment.
- A test that opens a socket needs a deadline; the loopback test uses `--timeout`.
- No comments in code and no `println` outside `cli.rs`'s writers: output goes through the `out` and `err` it is given.
