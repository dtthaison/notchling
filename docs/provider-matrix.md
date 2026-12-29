# Provider matrix

Generated from crates/engine/src/contract by the provider_matrix test; NOTCHLING_UPDATE_GOLDEN=1 rewrites it.

| Tool | Native | Fallback | Not applicable | Gap | Unwired |
| --- | --- | --- | --- | --- | --- |
| Claude Code | 55 | 2 | 1 | 3 | 32 |
| Codex | 44 | 1 | 8 | 8 | 22 |
| Antigravity | 40 | 2 | 11 | 8 | 23 |
| Notchling Agent | 39 | 0 | 21 | 1 | 5 |

Preview: a tool with a Gap in `session.new`, `turn.send`, `session.remove` or `account.manage` is labelled Preview in Settings and in release notes.

| Tool | Preview | Gaps behind it |
| --- | --- | --- |
| Claude Code | no | none |
| Codex | no | none |
| Antigravity | no | none |
| Notchling Agent | no | none |

## Sessions

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `session.list` | N: jobs/ and sessions/ in every lane's config folder · unwired | N: Rollouts under CODEX_HOME/sessions · unwired | N: The summaries copy, nesting_depth 0 · unwired | N: The session folders under its home |
| `session.status` | N: Job state, transcript and screen · unwired | N: Rollout tail (turn_open) and Notchling's own runs · unwired | N: Its agy acp, else the holder's log · unwired | N: The transcript tail, the lease and its host |
| `session.new` | N: A claude job · unwired | N: First codex exec turn, shown as a draft row · unwired | N: ACP session/new, shown as a draft row · unwired | N: ACP session/new on a host the daemon starts, or a Terminal window |
| `session.stop` | N: claude stop | N: Interrupt the daemon’s running Codex process | N: Closes its agy acp | N: Closes the host; the session stays on disk |
| `session.remove` | N: claude rm | N: codex delete | N: Hidden until it is used again; Antigravity keeps the conversation | N: Closes an idle host, then moves the session to the Trash |
| `session.resume` | N: claude --bg --resume | N: Open codex resume in Chat’s terminal | N: ACP session/load for saved CLI conversations | N: ACP session/load on a host the daemon opens |
| `session.move` | N: Lanes: Move and Move All · unwired | GAP: phase 5: a lane needs its own CODEX_HOME | NA: One Antigravity login per Mac; a switch moves every session | NA: No accounts or lanes |
| `session.copy_id` | N: Copy the provider ID in Chat | N: Copy the provider ID in Chat | N: Copy the provider ID in Chat | N: Copy the provider ID in Chat |
| `session.close` | N: Hide the row in Chat until it is used again | N: Hide the row in Chat until it is used again | N: Hide the row in Chat until it is used again | N: Hide the row in Chat until it is used again |
| `session.close_all` | N: Hide this tool’s rows in Chat | N: Hide this tool’s rows in Chat | N: Hide this tool’s rows in Chat | N: Hide this tool’s rows in Chat |
| `session.reload` | N: Reload a background session or guide a terminal reload | NA: Each Codex turn already reloads the saved conversation | NA: Antigravity loads sessions through ACP | NA: The hosted session opens a fresh host on resume |
| `session.chrome` | N: Restart a background session with Chrome | N: Chrome DevTools MCP server on the session's next turn | NA: Antigravity has no Claude Code Chrome flag | NA: The hosted agent has no Claude Code Chrome flag |
| `session.open_folder` | N: Open the local workspace in Finder | N: Open the local workspace in Finder | N: Open the local workspace in Finder | N: Open the local workspace in Finder |
| `session.reveal` | N: Select the local workspace in Finder | N: Select the local workspace in Finder | N: Select the local workspace in Finder | N: Select the local workspace in Finder |
| `session.rename` | N: Claude Code /rename for a background job | N: Codex app-server thread/name/set | NA: The CLI and ACP integration expose no rename operation | NA: The hosted agent exposes no rename operation |
| `session.fork` | N: claude --bg --resume --fork-session | N: Codex app-server thread/fork | NA: The provider does not advertise ACP session/fork | NA: The hosted agent exposes no fork operation |
| `session.continue` | N: Resume on another account or model, or start from a handoff | N: A Claude Code session that starts from a handoff | NA: A handoff reads Claude Code and Codex transcripts only | NA: The hosted agent has no handoff to continue from |
| `session.mcp_add` | N: claude mcp add, with sign-in in a terminal | NA: The sheet adds servers to Claude Code only | NA: The sheet adds servers to Claude Code only | NA: The sheet adds servers to Claude Code only |
| `folder.trust` | N: Trust Folder · unwired | NA: codex exec asks no trust question; the sandbox is set per turn | N: trustedWorkspaces through agy_trust · unwired | N: Its own trusted folder list |
| `session.history` | N: Show Completed pages finished transcripts in every lane · unwired | N: Show Completed pages finished Codex rollouts · unwired | GAP: v2: #476, its sessions are in its own database, not in files that paged history can read | N: Show Completed pages finished Notchling Agent transcripts · unwired |

## Conversation

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `conversation.read` | N: The session's transcript · unwired | N: The rollout reader · unwired | N: ACP session/load, else the log · unwired | N: Its own transcript |
| `conversation.follow` | N: File watch on the transcript · unwired | N: File watch on the rollout, --json for its own runs · unwired | N: ACP updates, else the log · unwired | N: A file watch on its transcript |
| `conversation.context` | N: Transcript usage; the window comes from the catalog · unwired | N: model_context_window in the rollout · unwired | N: Tokens in the log; the window is the catalog's · unwired | N: Usage lines and the endpoint's window |
| `conversation.visualize` | N: viz reads the transcript for the phone's Visualize tab · unwired | N: viz reads the rollout's conversation for the phone's Visualize tab | N: viz reads the ACP, app or log conversation for the phone's Visualize tab | N: viz reads the session file's conversation for the phone's Visualize tab |

## Subagents

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `subagent.list` | N: subagents/agent-*.jsonl and their .meta.json | N: child rollouts whose first session_meta names the parent | N: Summaries rows whose parent_conversation_id is the session | NA: No subagents in v1 |
| `subagent.status` | N: task-notification, finished, handed back, 10 min quiet | N: the child's task_complete, error or turn_aborted | N: Summaries status and killed, send_message, the parent's [Message] | NA: No subagents in v1 |
| `subagent.glance` | N: glance::peek over the subagent's transcript tail | N: the child's token_count and newest call | N: The child log's tokens and newest step | NA: No subagents in v1 |
| `subagent.open` | N: The subagent's transcript | N: the rollout from the child's own turn | N: The child's log | NA: No subagents in v1 |
| `subagent.stop` | NA: No outside stop for one subagent; Stop interrupts the whole turn | NA: Only the model's interrupt_agent stops a Codex subagent | NA: The Agent Manager's kill is inside agy; Notchling can't reach it | NA: No subagents in v1 |

## Signals

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `signal.turn_finished` | N: Job state goes from Working to Completed · unwired | N: task_complete and turn_aborted in the rollout · unwired | N: ACP stopReason; log PLANNER_RESPONSE DONE · unwired | N: Its turn_end transcript line |
| `signal.subagent_finished` | N: task-notification in the parent transcript · unwired | GAP: phase 2: the child's task_complete | GAP: phase 2: the child goes idle after send_message | NA: No subagents in v1 |
| `signal.needs_you` | N: Hook, transcript and screen · unwired | NA: codex exec never asks | N: ACP request_permission · unwired | N: A permission waiting, or a turn that ended to ask |

## Turns

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `turn.send` | N: Typed through claude attach · unwired | N: codex exec resume · unwired | N: ACP session/prompt · unwired | N: ACP session/prompt, through the Outbox |
| `turn.hold` | F (held-queue): Claude Code's own queue is lost on restart and injected mid-turn · unwired | F (held-queue): codex exec takes one message per turn; Notchling holds the rest · unwired | F (held-queue): agy acp takes one prompt per turn; Notchling holds the rest. The sidecar doesn't hold · unwired | N: Queued lines in the agent, steer or queue |
| `turn.take_back` | F (held-queue): The held message is Notchling's, so Notchling edits it | N: Notchling holds it in its outbox until the turn starts on it | N: Held until agy starts on it; the sidecar gives it back only before it picks it up | N: A dropped line, taken back through the host |
| `turn.interrupt` | N: Esc | N: SIGINT | N: ACP session/cancel | N: ACP session/cancel on the host |
| `turn.options` | N: /model and /effort · unwired | N: Model and effort per turn · unwired | N: ACP session/set_config_option · unwired | N: ACP set_config_option: model, mode, effort |
| `prompt.question` | N: AskUserQuestion hook · unwired | NA: codex exec can't ask a question | NA: ACP carries permission requests only | N: The _notchling/ask request, as an Ask card |
| `prompt.permission` | N: PermissionRequest hook · unwired | NA: Codex turns run in a sandbox and never ask | N: ACP request_permission · unwired | N: ACP request_permission, as a permission card |
| `command.slash` | N: slash.rs lists and runs them | N: session.commands lists Codex's built-ins and prompts in Chat | N: session.commands lists available_commands_update in Chat | N: session.commands lists built-ins in Chat; session.command runs them |
| `turn.gate` | N: Holds the turn: the Stop hook runs notchling hook --gate · unwired | N: After the turn: Codex has no Stop hook, so a failure goes back as the next message · unwired | N: After the turn: agy has no Stop hook, so a failure goes back as the next message · unwired | N: Holds the turn: the agent loop asks _notchling/gate before it ends a turn · unwired |
| `turn.suggested_reply` | N: suggestedReply in the background job's state · unwired | GAP: phase 6: #476, suggested replies come from Claude Code job files only | GAP: phase 6: #476, suggested replies come from Claude Code job files only | GAP: phase 6: #476, suggested replies come from Claude Code job files only |

## Accounts and usage

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `account.switch` | N: Saved logins in the Keychain and the config folder · unwired | N: Saved logins in auth.json · unwired | N: The Keychain item and its mirror file · unwired | NA: Endpoints, not accounts |
| `account.lanes` | N: CLAUDE_CONFIG_DIR per account · unwired | GAP: phase 5: CODEX_HOME per account | NA: One Antigravity login per Mac | NA: Endpoints, not accounts |
| `usage.limits` | N: Plan limits from the provider's usage source · unwired | N: Plan limits from the provider's usage source · unwired | N: The local language server · unwired | NA: No plan to limit; a 429 is an error |
| `usage.cost` | N: Transcript usage priced from the catalog · unwired | N: Rollout token counts priced from the catalog · unwired | N: Log token counts priced from the catalog · unwired | N: Usage lines priced from the catalog |
| `catalog.models` | N: Anthropic's list in data/catalog.json · unwired | N: models_cache.json · unwired | GAP: phase 5: context windows in catalog.json | N: Each endpoint's model list over the catalog |
| `cluster.login` | N: Vault entry claude-worker, sent as CLAUDE_CODE_OAUTH_TOKEN | NA: Not sent; log in on the worker with codex login | NA: Not sent; log in on the worker with agy | NA: Not sent; the endpoint and its key stay in the worker's vault |

## Delegation

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `delegate.target` | N: notchling delegate claude runs claude -p (delegate/claude_run.rs) · unwired | N: codex exec · unwired | N: agy acp · unwired | N: notchling delegate agent runs notchling agent -p (delegate/agent_target.rs) |
| `delegate.caller` | N: notchling delegate: CLAUDE_CODE_SESSION_ID, else the process tree | N: notchling delegate: CODEX_THREAD_ID | F (process-tree): notchling delegate: NOTCHLING_SESSION, else the process tree | N: notchling delegate: NOTCHLING_AGENT_SESSION |

## Setup

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `setup.rules` | GAP: design: 0019 | GAP: design: 0019 | GAP: design: 0019 | NA: Its rules are built in |
| `setup.skills` | N: install::skills writes the notchling-* skills · unwired | N: install::skills writes the notchling-* skills · unwired | N: install::skills writes the notchling-* skills · unwired | N: It reads the skill folders itself · unwired |
| `setup.hooks` | N: install::hooks writes Notchling's six hooks · unwired | GAP: design: 0019 (planned not applicable) | N: The sidecar writes PreToolUse and PreInvocation to hooks.json; agy has no Stop hook · unwired | NA: Notchling is its host |

## Versions

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `version.detect` | GAP: design: version-sync | GAP: design: version-sync | GAP: design: version-sync | NA: It is the notchling binary |
| `version.update` | GAP: design: version-sync | GAP: design: version-sync | GAP: design: version-sync | NA: It updates with the app |

## Search

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `search.text` | N: Transcript text in Search's sessions corpus · unwired | N: Rollout text in Search's sessions corpus · unwired | GAP: phase 5: text from its logs (meanwhile title-index) | N: Text from its transcripts |

## Surfaces

| Capability | Claude Code | Codex | Antigravity | Notchling Agent |
| --- | --- | --- | --- | --- |
| `account.manage` | N: Accounts tab; notchling accounts · unwired | N: Accounts tab; notchling accounts · unwired | N: Accounts tab; notchling accounts · unwired | N: Accounts > Agent tab; notchling agent endpoint add\|test\|remove · unwired |
| `session.row_account` | N: Mac Sidebar row: the login or lane's email; the phone row has no account field · unwired | N: Mac Sidebar row: the active login's email; the phone row has no account field · unwired | N: Mac Sidebar row: the active login's email; the phone row has no account field · unwired | N: Mac Sidebar row: its endpoint and model; the phone row has no endpoint field · unwired |
| `session.new.app` | N: New Session sheet, Claude Code section · unwired | N: New Session sheet, Codex section · unwired | N: New Session sheet, Antigravity section · unwired | N: New Session sheet, Notchling Agent section |
| `session.new.agent` | N: session.start with tool claude | N: session.start with tool codex | N: session.start with tool agy | N: session.start with tool agent |
| `phone.reply` | N: The terminal channel takes phone replies | N: The exec channel takes phone replies | N: The ACP channel takes phone replies | N: The hosted channel takes phone replies |
