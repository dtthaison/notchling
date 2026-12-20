## `chrome_ops/status.rs`

Which tools can use Chrome and whether it is on for new sessions. Agent tier, read only, `OpSpec::AGENT_READ`, quiet (a success is not written to `audit.jsonl`). Additive: an older daemon answers it as an unknown op.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `chrome.status` | agent | `{}` | `{tools: [{tool, title, supported, on, setting, how}]}` |

`notchling chrome [status] [--json]` asks it. One row per tool, from the adapter in `engine/src/contract/<tool>/chrome.rs`: `supported` is false (and `on` and `setting` are `null`) for a tool with no adapter, and `how` then starts with `not supported`. `on` is the tool's setting (`claudeUseChrome`, `codexUseChrome`) and `false` while the key is unset.

Codex starts each turn with `-c mcp_servers.notchling_chrome.command="npx"` and `-c mcp_servers.notchling_chrome.args=["-y","chrome-devtools-mcp@1.15.0"]` (the pinned version is `engine::tools::codex::chrome::VERSION`), never by writing `~/.codex/config.toml`. `codex.send` takes an optional `chrome: bool`: a new session started with it keeps the server on for its later turns while the daemon runs.
