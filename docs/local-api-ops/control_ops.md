## `control_ops.rs`

Session control (E11) as daemon ops: `engine::control`'s planners, run through the daemon's
[`notchling_engine::control::Launcher`]. App tier and behind the acting switch like every acting
op ([`crate::acting_ops`] checks both before these run).

| Op | Args | Reply |
| --- | --- | --- |
| `session.stop` | `{id}` | `{"stopped": true}`; a Notchling Agent row closes its host (`bad_request` reason `usage` when it isn't hosted); an id with a prefix no tool owns (`zz:1`) or an empty one is `bad_request` reason `unknown_tool`, never run as Claude Code |
| `session.remove` | `{id}` | `{"removed": true}`; a Notchling Agent row first closes its idle host, and a working one is refused (`usage`, "That session is still running."); an id no tool owns is `unknown_tool`, as for `session.stop` |
| `session.resume` | `{id}` | for a Notchling Agent row `{"resumed": true, "id"}`: the daemon opens a host that loads the session's transcript |
| `session.continue` | `{id, account?, model?, tool?}` | the same conversation on another account or model: `{jobId}` from `session.resume` with `config_dir` and `model`; from another tool, a new Claude Code session in the same folder that gets a handoff (first prompt, last reply, check `git status` and `git diff`), `{jobId, continuedFrom, handoff: true, messageQueued}`. Needs one of the three; `account` is `main` or a lane's name, account id or email |
| `session.new` | `{folder, config_dir?, flags?: ["--model", <an allowed model>], text?}` | `{"jobId": "6ce4c19c" or null}`; from a node (a cluster dispatch) `text` is the session's first message, queued on the new job like `session.send` (the outbox finds the job from its own files when the session list hasn't caught up, for up to 5 s), and the reply adds `messageQueued: bool` and, when it is false, `warning`; the home keeps the warning as the job's detail. Any other caller's `text` is ignored |
| `folder.trust` | `{folder, config_dir?}` | `{"trusted": true}` |
| `session.move` | `{id, to_config_dir}` | `{"jobId": ...}`; refused with reason `moving` while Claude Code is starting the job (a Resume or a queued message has just asked), as is `session.resume` with a `config_dir` or a `model` |
| `session.command` | `{id, command, force?}` | `{"sent": true}`; for `/chrome` and `/chrome off` nothing is typed: `{"sent": false, "chrome": <the `session.chrome` reply>}` and the work runs in the daemon (`force: true` restarts past running background tasks, and past work it can't count); a command that sets an option replies `agent.set_option`'s reply with `"sent": false` |

A Notchling Agent session is hosted by the daemon: `session.new` with `tool: "notchling"` (and `endpoint`, `model`, `mode`) starts `notchling agent acp` in the folder as a host the daemon keeps, and replies `{started: true, tool, folder, session: "notchling:<id>", endpoint, model, mode}`. `terminal: true` keeps the old path, a `.command` file opened in the user's terminal, and replies `{started: true}` with no session id. `session.stop`, `session.interrupt`, `session.remove` and `session.resume` act on a hosted row as above, and `session.changed` events carry its rows (chunks at most every 250 ms). With acting off no host starts and every host is closed. A host is closed after `agentIdleMinutes` with no turn, and all hosts are closed when the daemon stops. At a host's start the daemon releases the endpoint's Vault key to the host's environment (`NOTCHLING_AGENT_HOST_KEY`, `NOTCHLING_AGENT_HOST_KEY_ENTRY`, taken out of the environment by the host at once) without an approval card, even for an `ask` entry: picking the agent in New Session, or allowing an agent's start card, is the consent. The release needs the Vault switch on and is audited as a `vault.secret_used` event, `result` `given`, naming the entry, the folder and the command `notchling agent acp --endpoint <name>`; the key is in no event, log line or argument.

`config_dir` and `to_config_dir` name a lane by its folder (a `lanes.json` entry), or the main
login by `~/.claude` (or `null`, or left out); any other folder is refused. `session.new`
refused by Claude Code for an untrusted folder fails with Claude Code's words ("Workspace not
trusted"); `folder.trust` then a second `session.new` is the way on. `session.command` runs a
slash command by the route its tool gives it (`session.commands`, `session_asks.md`): a message is
typed like a reply (Claude Code) or sent as a prompt (`agy.send`), an option is set, `/compact`
asks the Notchling Agent's host (`not_available` while the host does not announce it, `busy` while a turn or a compaction runs, and an error with the agent's words when it compacted nothing or could not), and one that opens in a terminal (`/plugin`, `/mcp`…) or that the
app does itself is refused here. A word the tool's list does not have is refused
(`unknown_command`), except for Claude Code, where it is typed as before. `/chrome` and `/chrome off` (alone, with no words after) are caught first: any other text starting with `/chrome` is an ordinary message. A second `/chrome` with the other direction while one waits cancels the first. Only the app calls it (agents and the command line are refused). The daemon turns Chrome on or off for the job (it edits the job's `respawnFlags`, runs `claude respawn`, and checks `/chrome`'s own screen through an attach that types nothing over the box), so it never reaches the terminal as a reply.

What a caller may change is narrow, since whoever holds the app tier for a moment shouldn't be
able to widen what a session may do:

- `flags` is nothing, or exactly `--model <id>` with a model the catalog allows: the built-in
  ones plus what the tool lists live (`Catalog::is_allowed`, which sees through a `[1m]` or a
  date suffix), or the family name of a current one (`opus`, `sonnet`, `haiku`, `fable`;
  `CatalogService::starts`), which goes to Claude Code as it is. The user's `catalog.json`
  renames and prices models but never adds one, by id or by family. Anything else is refused,
  naming the families and the current ids.
- `folder.trust` takes an absolute path to a folder that exists, isn't `/` or the home folder,
  and that `session.new` was refused as untrusted within the last [`TRUST_WINDOW`] (compared
  canonical). It trusts only what the user just tried to start a session in.
