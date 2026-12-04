# notchling-agent

`notchling agent` is wired in `crates/notchlingd/src/agent_cli.rs`. This crate is a library with no async runtime. Phase 2 adds the sandbox, rules, WebFetch, compaction and model and input options to the Phase 1 terminal and `-p` sessions. [Decision 0026](../../docs/decisions/0026-notchling-agent.md)

## Files

- `cli.rs` parses arguments and builds the session. `Deps` holds the environment, HTTP client, cancel flag, default home, retry delays and terminal. Put test fakes there.
- `endpoint.rs` reads an endpoint from the Vault environment or `--base-url`. It removes the endpoint variables and sends the key only to the endpoint host. `secrets.rs` masks output, transcripts, errors and tool results.
- `provider/` handles Chat Completions streaming, retries, tool-call assembly and text tool calls. `catalog.rs` probes tool support. In `auto`, `run/` retries without tools when the provider rejects the tool schema.
- `model_options.rs` maps `--effort low|medium|high|off` to each known model family's settings. `--tools auto|native|off` selects tool calling. `--tools full|small` sets the schema profile. With `--tools` unset, a one-shot run makes an extra `/models` request to choose the profile. Pass `--tools full` or `--tools small` to skip that lookup in `-p`. Terminal runs look up the context window as well. The window comes from `--context <tokens>`, else `/models`, else (when `/models` answered without one) Ollama's `/api/ps` and `/api/show` at the base URL minus `/v1`: the loaded context or Modelfile `num_ctx`, capped by the model's own maximum. `probe` reports it with `contextSource`. A gateway that doesn't forward those paths leaves the 32768 default; a model that isn't loaded yet has no `/api/ps` entry.
- `permission.rs` applies the mode table in `sandbox_permissions.rs`. Plan blocks edits and unsandboxed Bash. Ask prompts for edits and Bash. Edits allows edits inside the session folder and prompts for Bash. Full also allows sandboxed Bash and reads outside the folder or of secret-like paths, subject to the deny list. Outside edits and unsandboxed Bash need one-time approval. Outside and secret-like reads need one-time approval in Plan, Ask and Edits. Headless runs refuse calls that need a prompt.
- `sandbox.rs` builds the macOS Seatbelt profile. Writes are confined to the session folder, added folders and temp, with extra protection for Git config, hooks and shell startup files. Plan makes Bash read-only. Sandboxed Bash needs `--network` for IP access. Full needs a working sandbox or `--no-sandbox` in a terminal. `sandbox_paths.rs` denies credential paths, the data folder and the resolved agent home to file tools and Seatbelt.
- `rules.rs` loads permissions from agent settings, saved folder rules and CLI flags. Deny wins, then Ask, then Allow. Allow can satisfy ordinary prompts, subject to the mode table's boundary prompts and refusals. The terminal offers Always for eligible sandboxed commands and in-folder edits. It saves the rule for that folder in the agent home.
- `tools/` holds the registry and implementations. `Read` pages text and can return pictures. `ledger.rs` requires a fresh Read before overwriting an existing file. `walk.rs` backs Glob and Grep. `spill.rs` caps results at 2000 lines or 50 KiB and saves the full text under the session's spill folder. Spill files under a denied root are covered by the deny list.
- `tools/webfetch.rs` fetches HTTP(S) pages without sending endpoint credentials. Full allows WebFetch by default. Other modes prompt unless a rule allows it. `net_guard.rs` rejects private and local addresses and checks the addresses used to connect. Cross-domain redirects go through permissions again. Ports other than 80 and 443 require an allow rule.
- `run/` owns the turn and token budgets. `compact.rs` spills older tool results and summarizes earlier messages near the context limit or on `/compact [focus]`. It keeps the recent turns and records the summary for resume.
- `repl.rs` runs the terminal and shares one input reader with the prompter. `instructions.rs` loads the folder's instruction files, then the agent home's `AGENTS.md`. `instruction_imports.rs` follows bounded `@path` imports within each root. In prompts, `prompt_files.rs` attaches in-folder text and pictures via `@path`. `pictures.rs` keeps image bytes beside the transcript. Image support defaults by model and can be set with `--images on|off`.
- `transcript.rs` reads and writes `notchling-agent.v1`. `store.rs` lists sessions and finds them by ID, prefix or folder. `--resume` and `--continue` append to the original transcript. [Transcript format](../../docs/agent-transcript.md)

## The engine side

`crates/engine/src/providers/http_stream.rs` is the streaming HTTP client and supplies the `ScriptedStream` fake. `sse.rs` reads SSE.

## Things that bite

- Put endpoint variables in a `MapEnv` in tests. Use tempdirs and fakes for home and Keychain. Tests that open a socket use loopback and need a deadline.
- Bash gets a scrubbed environment. Keep endpoint keys out of child processes. Send CLI output through the supplied writers and keep code free of comments.
- A repaired tool call from a cut-off answer waits for the model to send it again. `Read` hashes the whole file, up to 256 MiB, before it pages.
