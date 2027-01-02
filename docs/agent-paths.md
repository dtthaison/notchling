# Agent paths

Written by `NOTCHLING_UPDATE_GOLDEN=1 cargo test -p notchling-notchlingd commands`; do not edit. Every op of the local API is a command's op, planned for a phase of the agents-first design, user-only or internal. `notchling help --json` says the same to an agent.

## Commands

| Command | Ops | Consent | Exits |
| --- | --- | --- | --- |
| `notchling status [--json] [--socket <path>]` | `daemon.status` (agent) | none | 0 1 2 3 4 |
| `notchling sessions [--json] [--socket <path>]` | `sessions.list` (agent) | none | 0 1 2 3 4 |
| `notchling providers [--json]` | none | none | 0 1 2 |
| `notchling whats-new [<version>] [--all] [--json]` | none | none | 0 1 2 |
| `notchling diagnostics [--check] [--budgets <file>] [--json] [--socket <path>]` | `diagnostics.report` (agent) | none | 0 1 2 3 4 |
| `notchling perf check [--results <file>] [--budgets <file>] [--json] [--socket <path>]` | `perf.check` (agent) | none | 0 1 2 3 4 |
| `notchling disk status [--json] [--socket <path>]` | `disk.status` (agent) | none | 0 1 2 3 4 |
| `notchling disk clean [--dry-run] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--json] [--socket <path>]` | `disk.clean` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling pages [words] [--json] [--socket <path>]` | `pages.list` (agent) | none | 0 1 2 3 4 |
| `notchling page <link|id|words> [--json] [--socket <path>]` | `pages.find` (agent) | none | 0 1 2 3 4 |
| `notchling agent [<folder>] [-p <prompt>] [--endpoint <vault entry>] [--base-url <url>] [--model --allow-http --output-format --max-turns --max-budget-tokens --timeout --fail-on-deny --tools --effort --images --context <tokens> --mode --probe --resume <id> --continue --no-instructions --isolated --no-shared-skills --mcp --no-mcp --mcp-config <file> --trust --json]` | none | none | 0 1 2 5 7 124 |
| `notchling agent skills [<folder>] [--home <folder>] [--tools full|small] [--no-shared-skills] [--trust] [--json]` | none | none | 0 1 2 |
| `notchling agent mcp list|add|remove|import [<name>] [--url <url>] [--env KEY=${vault:<entry>}] [--header Name=${vault:<entry>}] [--headers-helper <command>] [--from claude|codex|antigravity] [--replace] [--allow-http] [--home <folder>] [--json] [-- <command> [args]]` | none | none | 0 1 2 |
| `notchling delegate <codex|agy|claude> [--model --effort --folder --out --write --map --commands <a,b,c|none> --session --timeout --account <id|auto> --for <role> --urgent --waiting-since <time> --reason <text> --json --no-checks --review-rounds <0-3>] -- <prompt>` | `delegate.begin` (agent, acts), `delegate.end` (agent, acts), `delegate.quota` (agent, acts), `delegate.claude_account` (agent, acts), `delegate.claude_done` (agent, acts), `delegate.claude_started` (agent, acts), `delegate.agy_account` (agent, acts), `delegate.agy_done` (agent, acts) | none | 0 1 2 3 4 124 |
| `notchling delegate followup <session-id> [--tool <codex|agy|claude>] [--file <log>] [--machine <node>] [--model --effort --folder --write --map --timeout --account <id|auto> --json] -- <text>` | `delegate.followup` (agent, acts) | none | 0 1 2 3 4 124 |
| `notchling delegate status [--job <session>] [--needs-person] [--json]` | `delegate.status` (agent) | none | 0 1 2 3 4 |
| `notchling delegate escalate --folder <path> [--escalated-to <model>] [--rounds <n>] [--findings <text>] [--person] [--json]` | `delegate.escalate` (agent, acts) | none | 0 1 2 3 4 |
| `notchling delegate-models [codex|agy|claude] [--for <role>] [--written-by <tool>[:<model>]] [--urgent] [--waiting-since <time>] [--explain] [--json]` | `delegate.quota_status` (agent) | none | 0 1 2 3 4 |
| `notchling models [check|update] [--json] [--no-skills] [--force]` | `models.check` (agent), `models.update` (agent, acts) | none | 0 1 2 3 4 |
| `notchling cost report [--days N] [--plan api|subscription|auto] [--json]` | `cost.report` (agent) | none | 0 1 2 3 4 |
| `notchling cost setup [--apply] [--consent a,b] [--json]` | `cost.setup.plan` (agent), `cost.setup.apply` (app, acts) | none | 0 1 2 3 4 |
| `notchling cost check [--json]` | `cost.setup.check` (agent) | none | 0 1 2 3 4 |
| `notchling cost undo <claude|codex|agy> [--json]` | `cost.setup.undo` (app, acts) | none | 0 1 2 3 4 |
| `notchling secrets [words] [--json] [--socket <path>]` | `vault.find` (agent) | none | 0 1 2 3 4 |
| `notchling secret [--json] [--live] <name>[,<name>…] -- <command> [args…]` | `vault.use` (agent, acts), `vault.open` (agent, acts) | by_entry | 0 125 126 127 |
| `notchling secret-request <name> [--kind token|login --url --note --how --expires YYYY-MM-DD] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `vault.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling settings list [--find <words>] [--json]` | `settings.list` (agent) | none | 0 1 2 3 4 |
| `notchling settings get <key> [--json]` | `settings.get` (agent) | none | 0 1 2 3 4 |
| `notchling settings open <key> [--json]` | `settings.open` (agent, acts) | none | 0 1 2 3 4 |
| `notchling settings set <key> <value> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `settings.set` (agent, acts), `settings.asked` (agent, acts) | by_key_class | 0 1 2 3 4 5 6 7 124 |
| `notchling switch on <acting|bridge|accounts|vault|install|cluster|machines|bots> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `switch.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling switch off <acting|bridge|accounts|vault|install|cluster|machines|bots> [--json]` | `switch.off` (agent, acts) | none | 0 1 2 3 4 |
| `notchling consent <id> [--wait] [--timeout <seconds>] [--json]` | `consent.get` (agent) | none | 0 1 2 3 4 5 6 124 |
| `notchling consents [--json]` | `consent.mine` (agent) | none | 0 1 2 3 4 |
| `notchling watch [--topic <topic>]... [--until <state>] [--count <n>] [--timeout <seconds>] [--json]` | `events.subscribe` (agent) | none | 0 1 2 3 4 124 |
| `notchling outbox [--json]` | `outbox.mine` (agent) | none | 0 1 2 3 4 |
| `notchling outbox edit <id> <text> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `outbox.edit` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling outbox remove <id> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `outbox.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling outbox hold <id> on|off --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `outbox.hold` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling outbox resend <id> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `outbox.resend` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling outbox discard <session> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `outbox.discard` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling receipts [--json]` | none | none | 0 1 2 3 4 |
| `notchling activity [--kind <event>]... [--since <ms>] [--limit <n>] [--json]` | `activity.mine` (agent) | none | 0 1 2 3 4 |
| `notchling prompts [--json]` | `prompts.mine` (agent) | none | 0 1 2 3 4 |
| `notchling consent cancel <id> [--json]` | `consent.cancel` (agent, acts) | none | 0 1 2 3 4 |
| `notchling inbox [--json] [--socket <path>]` | `inbox.mine` (agent) | none | 0 1 2 3 4 |
| `notchling inbox open [--json] [--socket <path>]` | `inbox.open` (agent, acts) | none | 0 1 2 3 4 |
| `notchling sessions history [--limit <n>] [--before <cursor>] [--json] [--socket <path>]` | `sessions.history` (agent) | none | 0 1 2 3 4 |
| `notchling sessions message <session> <message> [--format markdown|html] [--json] [--socket <path>]` | `sessions.message` (agent) | none | 0 1 2 3 4 |
| `notchling session grants [end <id>] [--json] [--socket <path>]` | `session.grants` (agent), `session.grants.end` (agent, acts) | none | 0 1 2 3 4 |
| `notchling session commands [<id>] [--tool <tool>] [--folder <dir>] [--json] [--socket <path>]` | `session.commands` (agent) | none | 0 1 2 3 4 |
| `notchling session rename <id> <name> [--json] [--socket <path>]` | `session.rename` (agent, acts) | none | 0 1 2 3 4 |
| `notchling session continue <id> [--account <name>] [--model <name>] [--tool claude|codex|agy] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.continue` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling shells [--stuck] [--json] [--socket <path>]` | `shells.mine` (agent), `shells.stuck` (agent) | none | 0 1 2 3 4 |
| `notchling accounts [--json] [--socket <path>]` | `accounts.summary` (agent) | none | 0 1 2 3 4 |
| `notchling orgs [--json] [--socket <path>]` | `organizations.mine` (agent) | none | 0 1 2 3 4 |
| `notchling search <words> [--kind pages|sessions] [--since <30m|24h|7d|date|seconds>] [--tool claude|codex|agy] [--project <folder>] [--account <value>] [--owner <value>] [--section <name>] [--state <name>] [--when today|<n>d|YYYY-MM] [--mode text|hybrid|semantic] [--limit <n>] [--json] [--socket <path>]` | `search.query` (agent) | none | 0 1 2 3 4 |
| `notchling switches [--json] [--socket <path>]` | `settings.switches` (agent) | none | 0 1 2 3 4 |
| `notchling awake [on|off] [--json] [--socket <path>]` | `awake.state` (agent) | none | 0 1 2 3 4 |
| `notchling versions [--latest] [--workers] [--json] [--socket <path>]` | `versions.get` (agent), `versions.latest` (agent), `versions.workers` (agent) | none | 0 1 2 3 4 |
| `notchling chrome [status] [--json] [--socket <path>]` | `chrome.status` (agent) | none | 0 1 2 3 4 |
| `notchling roles [--json] [--socket <path>]` | `catalog.roles` (agent) | none | 0 1 2 3 4 |
| `notchling chat open-file <path> [--session <id>] [--json] [--socket <path>]` | `chat.open_file` (agent, acts) | none | 0 1 2 3 4 |
| `notchling shells stop <id> [--json] [--socket <path>]` | `shells.stop` (agent, acts) | none | 0 1 2 3 4 |
| `notchling session reload <id|self> [--after-turn] [--json]` | `session.reload` (agent, acts) | own_free | 0 1 2 3 4 |
| `notchling session new <folder> [--tool claude|codex|agy|agent] [--endpoint <name>] [--model <name>] [--effort <level>] [--mode plan|ask|edits] [--terminal] [--message <text>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.start` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling session reply <id> <text> [--steer] [--as-text] [--as-command] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.say` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling session stop|interrupt <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.halt` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling session remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.discard` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling session resume <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.resume` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling session answer <id> --answers <json> [--question <json>] [--ask-id <id>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.choose` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling session command <id> <command> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.run` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling session dialog <id> --pick <1-9>|--dismiss [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.pick` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling session chrome <id> on|off [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.browse` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling session options <id> <option> <value> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `session.tune` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling cluster status [--json]` | `cluster.status` (agent) | none | 0 1 2 3 4 |
| `notchling cluster join --token-stdin [--json]` | `cluster.join` (agent, acts) | none | 0 1 2 3 4 |
| `notchling cluster reach <addr> <port>` | none | none | 0 1 2 |
| `notchling ask [--choice <text>]... [--main-may-answer] [--wait] [--timeout <seconds>] [--json] -- <question>` | `ask.open` (agent, acts), `ask.wait` (agent) | none | 0 1 2 3 4 5 124 |
| `notchling asks [--wait] [--json]` | `ask.mine` (agent) | none | 0 1 2 3 4 124 |
| `notchling answer <id> (--choice <n> | -- <text>) [--json]` | `ask.answer` (agent, acts) | own_free | 0 1 2 3 4 |
| `notchling help [--json]` | none | none | 0 2 |
| `notchling capabilities [--json] [--socket <path>]` | `daemon.capabilities` (agent) | none | 0 1 2 3 4 |
| `notchling bridge status [--json] [--socket <path>]` | `bridge.status` (agent) | none | 0 1 2 3 4 |
| `notchling bridge devices [--json] [--socket <path>]` | `bridge.devices` (agent) | none | 0 1 2 3 4 |
| `notchling bridge tunnel [--json] [--socket <path>]` | `bridge.tunnel.status` (agent) | none | 0 1 2 3 4 |
| `notchling dispatch <machine> --tool <claude|codex|agy|agent|shell> [--folder <path>] [--code <send|folder>] [--model <name>] [--effort <level>] [--endpoint <name>] [--text <prompt>] [--command <line>] [--secret <name>]... [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `cluster.dispatch` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling jobs [--json] [--socket <path>]` | `jobs.mine` (agent) | none | 0 1 2 3 4 |
| `notchling job <id> [--wait] [--timeout <seconds>] [--json] [--socket <path>]` | `jobs.get` (agent) | none | 0 1 2 3 4 124 |
| `notchling job tail <id> [--from <offset>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `jobs.tail` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling job return <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `jobs.return` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling job stop <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `jobs.stop` (agent, acts) | own_free | 0 1 2 3 4 5 6 7 124 |
| `notchling cluster add <machine> | notchling cluster add --address <address> [--name <name>]; each takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `cluster.add` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling cluster add status [<machine>] [--json] [--socket <path>]` | `cluster.add.status` (agent) | none | 0 1 2 3 4 |
| `notchling cluster create <name> | notchling cluster token | notchling cluster invite --node <id> --name <name> [--role master|worker] [--acting on|off] | notchling cluster member <node> [--role master|worker] [--delegation on|off] | notchling cluster failover on|off|30m|1h | notchling cluster main <session> [on|off] | notchling cluster allow <node> <secret>... | notchling cluster remove <node> | notchling cluster move-home <node> | notchling cluster move-now; each takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `cluster.admin.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling accounts switch <account> | notchling accounts add claude|codex|agy | notchling accounts remove <account> | notchling accounts refresh <account> | notchling accounts login <account> | notchling accounts move-all <account>|main | notchling accounts move <session> <lane>|main|<account>|active | notchling lanes create <account> | notchling lanes remove <lane> | notchling lanes switch <lane> <account> | notchling lanes restart-service <lane>; each takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `accounts.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling lanes list [--json] [--socket <path>]` | `lanes.summary` (agent) | none | 0 1 2 3 4 |
| `notchling limits [--tool <claude|codex|agy> [--pool <name>] [--raw]] [--json] [--socket <path>]` | `limits.summary` (agent) | none | 0 1 2 3 4 |
| `notchling limits recheck --tool <codex|agy> [--json] [--socket <path>]` | `limits.recheck` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling facets <sessions|pages> <tool|project|account|section|owner|kind|state> [--prefix <text>] [--limit <n>] [--json] [--socket <path>]` | `search.facets` (agent) | none | 0 1 2 3 4 |
| `notchling semantic [--json] [--socket <path>]` | `embed.status` (agent) | none | 0 1 2 3 4 |
| `notchling semantic download <model> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `embed.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling semantic set [--search on|off] [--paused on|off] [--range 14d|30d|all] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `embed.request_settings` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling semantic remove <model> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `embed.request_remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling semantic cancel <model> [--reason <text>] [--dry-run] [--json]` | `embed.request_cancel` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling semantic refresh [--reason <text>] [--dry-run] [--json]` | `embed.request_refresh` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling agent endpoint add|update|remove <name> [--preset <preset>] [--url <url>] [--vault-entry <entry>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `agent.endpoint.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling agent mcp request set|remove <name> [--url <url>] [--env <KEY>=${vault:<entry>}] [--header <Name>=${vault:<entry>}] [--headers-helper <command>] [--replace] [--allow-http] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [-- <command> [args]]` | `agent.mcp.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling agent mcp servers [--json] [--socket <path>]` | `agent.mcp.list` (agent) | none | 0 1 2 3 4 |
| `notchling agent endpoint list [--json] [--socket <path>]` | `agent.endpoints` (agent) | none | 0 1 2 3 4 |
| `notchling agent endpoint test <name> [--model <model>] [--json] [--socket <path>]` | `agent.endpoint.test` (agent, acts) | none | 0 1 2 3 4 5 7 124 |
| `notchling agent acp [--home <folder>] [--endpoint <name>] [--base-url <url>] [--allow-http] [--no-sandbox] [--allow <rule>] [--deny <rule>]` | none | none | 0 1 2 |
| `notchling session unsay <id> <outbox> [--json] [--socket <path>]` | `session.unsay` (agent, acts) | none | 0 1 2 3 4 |
| `notchling agent trust [<folder>] [--home <folder>] [--json]` | none | none | 0 2 4 5 |
| `notchling mcp list [<name>] [--project <dir>] [--json] [--socket <path>]` | `claude.mcp.list` (agent) | none | 0 1 2 3 4 |
| `notchling mcp add|remove|login <name> [--url <url>] [--kind http|sse] [--header <Name>=${vault:<entry>}] [--env <KEY>=${vault:<entry>}] [--preset <notion|linear|sentry|atlassian|asana>] [--scope local|user|project] [--project <dir>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [-- <command> [args]]` | `claude.mcp.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling machines list [--json] [--socket <path>]` | `machines.list` (agent) | none | 0 1 2 3 4 |
| `notchling machines check [<machine>] [--json] [--socket <path>]` | `machines.check` (agent) | none | 0 1 2 3 4 |
| `notchling machines plan <machine> [<step>] [--json] [--socket <path>]` | `machines.plan` (agent) | none | 0 1 2 3 4 |
| `notchling machines peers [--json] [--socket <path>]` | `machines.peers` (agent) | none | 0 1 2 3 4 |
| `notchling machines remote [<folder>] [--json] [--socket <path>]` | `machines.remote` (agent) | none | 0 1 2 3 4 |
| `notchling machines update [<machine>...] [--no-wait] [--timeout <seconds>] [--json] [--socket <path>]` | `machines.update` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling machines update status [<run>] [--json] [--socket <path>]` | `machines.update.status` (agent) | none | 0 1 2 3 4 |
| `notchling network list [--json] [--socket <path>]` | `network.list` (agent) | none | 0 1 2 3 4 |
| `notchling machines add <user@host> [--name <text>] | notchling machines import <peer> --user <user> | notchling machines addresses <machine> <address>... | notchling machines remove <machine> | notchling machines fix <machine> <step> | notchling machines setup <machine> | notchling machines running <machine> on|off | notchling network switch <tailnet>; each takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `machines.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling install plan [--what <a,b>] [--json] [--socket <path>]` | `install.plan` (agent) | none | 0 1 2 3 4 |
| `notchling install request [--part <id>]... [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `install.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling cost profile status [--json] [--socket <path>]` | `cost.profile.get` (agent) | none | 0 1 2 3 4 |
| `notchling cost profile set|setup|restore <part>|undo <tool> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `cost.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling versions update <tool> [--to <version>] [--worker <machine>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `versions.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling check-updates [on|off] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | none | by_key_class | 0 1 2 3 4 5 6 7 124 |
| `notchling update status [--json]` | `update.status` (agent) | none | 0 1 2 3 4 |
| `notchling update check [--json]` | `update.check` (agent, acts) | none | 0 1 2 3 4 |
| `notchling update download [--wait] [--json]` | `update.download` (agent, acts) | none | 0 1 2 3 4 |
| `notchling update install [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `update.install` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot list [--project <project>] [--json] [--socket <path>]` | `bots.list` (agent) | none | 0 1 2 3 4 |
| `notchling bot show <bot> --project <project> [--json] [--socket <path>]` | `bots.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot triggers <bot> --project <project> [--json] [--socket <path>]` | `bots.triggers` (agent) | none | 0 1 2 3 4 |
| `notchling bot runs [<bot>] [--project <project>] [--limit <n>] [--json] [--socket <path>]` | `bots.runs` (agent) | none | 0 1 2 3 4 |
| `notchling bot reviews <project> [--limit <n>] [--json] [--socket <path>]` | `bots.reviews` (agent) | none | 0 1 2 3 4 |
| `notchling bot templates [--json] [--socket <path>]` | `bots.templates` (agent) | none | 0 1 2 3 4 |
| `notchling bot stop --project <project> [--json] | notchling bot stop <bot> [--org <organization>] [--json] | notchling bot stop all [--json] [--socket <path>]` | `bots.stop` (agent, acts), `bots.personal.stop` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot propose <template> --project <project> [--only <bot,bot>] [--schedule <cron>] [--purpose <text>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `bots.propose` (agent, acts), `bots.install` (app, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot trigger add <bot> --project <project> --recipe <name> [--cron <expr>] [--tz <zone>] [--at <ms>] [--event <name>] [--share <n>] | notchling bot trigger on|off|remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `bots.trigger.add` (agent, acts), `bots.trigger.update` (agent, acts), `bots.trigger.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot level <active|review_only|watch|off> --project <project> [--bot <bot>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `bots.level.set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot publishes [--item <id>] [--project <p>] [--limit <n>] [--before <cursor>] [--json] [--socket <path>]` | `bots.publishes` (agent) | none | 0 1 2 3 4 |
| `notchling bot pr ready <number> [--project <p>] [--json] [--socket <path>]` | `bots.pr.ready` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot verify <issue> [--project <p>] [--json] [--socket <path>]` | `bots.verify` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot verify settings [--project <p>] [--post auto|ask|off] [--reproduce-on mac|<machine>] [--auto-queue on|off] [--cap <kind>=<n>]... [--trusted <login,login>] [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.verify.settings.get` (agent), `bots.verify.settings.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot probe publish --issue <n> [--project <p>] [--live] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `bots.publish.probe` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot checks <item> [--json] [--socket <path>]` | `bots.checks` (agent) | none | 0 1 2 3 4 |
| `notchling bot marks [--json] [--socket <path>]` | `bots.marks` (agent) | none | 0 1 2 3 4 |
| `notchling bot mark <node> <kind> on|off [--at-once <n>] [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.mark.set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot where [--item <id>] [--json] [--socket <path>]` | `bots.placement` (agent) | none | 0 1 2 3 4 |
| `notchling bot probe checks --node <name> [--json] [--socket <path>]` | `bots.checks.probe` (agent, acts) | none | 0 1 2 3 4 |
| `notchling bot grant <bot> --project <p> [--publish <actions>] [--no-checks] [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.grant.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot shortcut --project <p> on|off [--wait] [--dry-run] [--json] [--socket <path>]` | `projects.set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling work proof <id> [--json] [--socket <path>]` | `work.proof` (agent) | none | 0 1 2 3 4 |
| `notchling work cost <id> [--json] [--socket <path>]` | `work.cost` (agent) | none | 0 1 2 3 4 |
| `notchling bot cost [--project <project>] [--merged] [--since <date>] [--json] [--socket <path>]` | `bots.cost` (agent) | none | 0 1 2 3 4 |
| `notchling bot replay <set> [--item <id>] [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.replay` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot issue open --title <text> --body-file <file> [--small] [--repro <file>] [--project <p>] [--json] [--socket <path>]` | `bots.issue.open` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot replays [<id>] [--json] [--socket <path>]` | `bots.replays` (agent) | none | 0 1 2 3 4 |
| `notchling work list|mine [--project <project>] [--state <state>] [--parent <id>] [--limit <n>] [--before <cursor>] [--json] [--socket <path>]` | `work.list` (agent) | none | 0 1 2 3 4 |
| `notchling work show <id> [--after <n>] [--limit <n>] [--json] [--socket <path>]` | `work.get` (agent) | none | 0 1 2 3 4 |
| `notchling work propose --project <project> --title <text> --kind bug|feature|docs|chore --key <text> [--why <text>] [--where <path,path>] [--link <type:ref>] [--subject <type:ref>] [--parent <id>] [--json] [--socket <path>]` | `work.propose` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling work task add <id> <title> [--json] | notchling work task update|set <id> <task> [--status <status>] [--title <text>] [--json] [--socket <path>]` | `work.task.add` (agent, acts), `work.task.update` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling work note <id> <text> [--json] [--socket <path>]` | `work.note` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling work report <id> pass|issues|blocked [--summary <text>] [--result <path>|-] [--question <text>] [--choices <a,b>] [--json] [--socket <path>]` | `work.report` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling work approve <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `work.approve` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling work reject <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `work.reject` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling work park <id> [--until <ms>] [--json] [--socket <path>]` | `work.park` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling work stop <id> [--json] [--socket <path>]` | `work.stop` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling work retry <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `work.retry` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling work priority <id> high|normal|low [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]` | `work.priority.set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling work steer|answer <id> <text> --key <text> [--for next|<bot>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--retry-of <id>] [--dry-run] [--json]` | `work.steer` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling project list [--json] [--socket <path>]` | `projects.list` (agent) | none | 0 1 2 3 4 |
| `notchling project show <project> [--json] [--socket <path>]` | `projects.get` (agent) | none | 0 1 2 3 4 |
| `notchling project set <project> [--priority high|normal|low] [--level <level>] [--paused true|false] [--repo owner/name] [--root <path>] [--json] [--socket <path>]` | none | request | 0 1 2 3 4 5 6 7 124 |
| `notchling outputs [--project <project>] [--bot <bot>] [--kind <kind>[,<kind>]] [--pinned true|false] [--limit <n>] [--before <id>] [--json] [--socket <path>]` | `outputs.list` (agent) | none | 0 1 2 3 4 |
| `notchling output <id> [--save <absolute path>] [--max-bytes <n>] [--json] [--socket <path>]` | `outputs.get` (agent) | none | 0 1 2 3 4 |
| `notchling output pin <id> [--json] [--socket <path>]` | `outputs.pin` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling output remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `outputs.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling work outputs <item> [--kind <kind>[,<kind>]] [--run <run>] [--limit <n>] [--before <id>] [--json] [--socket <path>]` | `work.outputs` (agent) | none | 0 1 2 3 4 |
| `notchling work output add <item> <path> --kind <kind> [--json] [--socket <path>]` | `work.output.add` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot personal [--json] [--socket <path>]` | `bots.personal.list` (agent) | none | 0 1 2 3 4 |
| `notchling bot say <bot> <text> [--no-wait] [--org <organization>] [--json] [--socket <path>]` | `bots.say` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot turns <bot> [--limit <n>] [--org <organization>] [--json] [--socket <path>]` | `bots.turns` (agent) | none | 0 1 2 3 4 |
| `notchling bot new-chat <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.chat.new` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot pause <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.personal.pause` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot soul <bot> [--version <n>] [--org <organization>] [--json] [--socket <path>]` | `bots.soul.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot soul history <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.soul.history` (agent) | none | 0 1 2 3 4 |
| `notchling bot soul propose <bot> --file <SOUL.md> [--org <organization>] [--json] [--socket <path>]` | `bots.soul.propose` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot soul revert <bot> --to <n> [--org <organization>] [--json] [--socket <path>]` | `bots.soul.revert.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot personal install [--org <organization>] [--json] [--socket <path>]` | `bots.personal.install.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot memory <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.memory.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot journal <bot> [--day <YYYY-MM-DD>] [--run <id>] [--org <organization>] [--json] [--socket <path>]` | `bots.journal` (agent) | none | 0 1 2 3 4 |
| `notchling bot memory episodes <bot> [--since <ms>] [--org <organization>] [--json] [--socket <path>]` | `bots.memory.episodes` (agent) | none | 0 1 2 3 4 |
| `notchling bot memory episode <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.memory.episode.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot memory search <bot> <query> [--since <ms>] [--run <id>] [--org <organization>] [--json] [--socket <path>]` | `bots.memory.search` (agent) | none | 0 1 2 3 4 |
| `notchling bot memory rebuild <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.memory.rebuild` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot memory notes <bot> [--chat <id>] [--org <organization>] [--json] [--socket <path>]` | `bots.memory.notes` (agent) | none | 0 1 2 3 4 |
| `notchling bot memory notes set <bot> <text> [--chat <id>] [--org <organization>] [--json] [--socket <path>]` | `bots.memory.notes.set` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot routines <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.routines` (agent) | none | 0 1 2 3 4 |
| `notchling bot digest <bot> [--day <YYYY-MM-DD>] [--org <organization>] [--json] [--socket <path>]` | `bots.digest` (agent) | none | 0 1 2 3 4 |
| `notchling bot memory forget <bot> [--about <text>] [--all] [--dry-run] [--org <organization>] [--json] [--socket <path>]` | `bots.memory.forget` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot memory forget-episode <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.memory.episode.forget` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot routine on|off <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.routine.set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot reminders <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.reminders` (agent) | none | 0 1 2 3 4 |
| `notchling bot remind <bot> <text> --at <ms> [--org <organization>] [--json] [--socket <path>]` | `bots.reminder.add` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot reminder cancel <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.reminder.cancel` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot media <bot> [--kind image|audio|video|file] [--org <organization>] [--json] [--socket <path>]` | `bots.media.list` (agent) | none | 0 1 2 3 4 |
| `notchling bot media show <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.media.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot media get <bot> <id> [--offset <n>] [--length <n>] [--org <organization>] [--json] [--socket <path>]` | `bots.media.read` (agent) | none | 0 1 2 3 4 |
| `notchling bot media thumb <bot> <id> [--size 256|1024] [--org <organization>] [--json] [--socket <path>]` | `bots.media.thumb` (agent) | none | 0 1 2 3 4 |
| `notchling bot media pin|unpin <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.media.pin` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot media remove <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.media.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot generators <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.generators` (agent) | none | 0 1 2 3 4 |
| `notchling bot actions <bot> [--pending] [--org <organization>] [--json] [--socket <path>]` | `bots.actions` (agent) | none | 0 1 2 3 4 |
| `notchling bot action propose <bot> --run <id> --tool <name> --class <class> --target <text> --payload-file <file> [--plan <text>] [--chat <id>] [--tainted] [--private] [--org <organization>] [--json] [--socket <path>]` | `bots.action.propose` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot action revoke <bot> <grant> [--org <organization>] [--json] [--socket <path>]` | `bots.action.grant.revoke` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot media add <bot> --file <path> [--caption <text>] [--org <organization>] [--json] [--socket <path>]` | `bots.media.put` (app, acts) | none | 0 1 2 3 4 |
| `notchling bot pages <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.pages` (agent) | none | 0 1 2 3 4 |
| `notchling bot page make <bot> --title <text> [--body-file <file>] [--media <id,id>] [--org <organization>] [--json] [--socket <path>]` | `bots.page.make` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot page remove <bot> <id> [--org <organization>] [--json] [--socket <path>]` | `bots.page.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot skills <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.skills` (agent) | none | 0 1 2 3 4 |
| `notchling bot skill show <bot> <name> [--file <references/x.md>] [--org <organization>] [--json] [--socket <path>]` | `bots.skill.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot skill preview <bot> --from <folder>|builtin:<name> [--org <organization>] [--json] [--socket <path>]` | `bots.skill.preview` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot skill add <bot> --from <folder>|builtin:<name> [--org <organization>] [--json] [--socket <path>]` | `bots.skill.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot skill remove <bot> <name> [--org <organization>] [--json] [--socket <path>]` | `bots.skill.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot skill off <bot> <name> [--org <organization>] [--json] [--socket <path>]` | `bots.skill.off` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot memory propose <bot> <fact> [--core user|memory] [--org <organization>] [--json] [--socket <path>]` | `bots.memory.propose` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot remove <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.personal.remove` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot secret list [<bot>] [--entry <name>] [--org <organization>] [--json] [--socket <path>]` | `bots.secret.list` (agent) | none | 0 1 2 3 4 |
| `notchling bot secret share <bot> <entry> --connector notion|gmail [--days <n>] [--machine <m>] [--org <organization>] [--json] [--socket <path>]` | `bots.secret.share.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot secret revoke <bot> [<entry>] [--machine <m>] [--org <organization>] [--json] [--socket <path>]` | `bots.secret.revoke` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot secret request <bot> <name> --connector notion|gmail [--org <organization>] [--json] [--socket <path>]` | `bots.secret.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot channel list [<bot>] [--org <organization>] [--json] [--socket <path>]` | `bots.channels` (agent) | none | 0 1 2 3 4 |
| `notchling bot channel add telegram <bot> --token-entry <entry> [--org <organization>] [--json] [--socket <path>]` | `bots.channel.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot channel pair <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.channel.pair.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot channel remove <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.channel.remove` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot gateway` | `bots.connector.tools` (agent), `bots.connector.call` (agent) | none | 0 1 2 3 4 |
| `notchling bot secret uses <entry> [--json] [--socket <path>]` | `vault.uses` (agent) | none | 0 1 2 3 4 |
| `notchling bot verdicts [--project <p>] [--limit <n>] [--json] [--socket <path>]` | `bots.verdicts` (agent) | none | 0 1 2 3 4 |
| `notchling bot posts [--project <p>] [--kind comment|status|label|review] [--limit <n>] [--json] [--socket <path>]` | `bots.posts` (agent) | none | 0 1 2 3 4 |
| `notchling bot status <issue> [--project <p>] [--json] [--socket <path>]` | `bots.issue_status.get` (agent) | none | 0 1 2 3 4 |
| `notchling bot work-status [--project <p>] on|off [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.work_status.set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot verdict send <issue> [--project <p>] [--json] [--socket <path>]` | `bots.verdict.send.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot review <pr> --project <p> [--json] [--socket <path>]` | `bots.review.run` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling bot review settings --project <p> [--every <min>] [--post on|off] [--rules-file <path>] [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.review.settings.get` (agent), `bots.review.settings.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot eval [<bot>] [--skill <skill>] [--live] [--json] [--socket <path>]` | `bots.eval.run` (agent) | none | 0 1 2 3 4 |
| `notchling bot page publish <bot> <page> [--to <folder>] [--org <organization>] [--json] [--socket <path>]` | `bots.page.publish.request` (agent, acts), `bots.page.publish` (app, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot machine <bot> [--org <organization>] [--json] [--socket <path>]` | `bots.where` (agent) | none | 0 1 2 3 4 |
| `notchling bot pin|unpin <bot> [<machine>] [--org <organization>] [--json] [--socket <path>]` | `bots.pin` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling bot renew <bot> --project <p> [--wait] [--dry-run] [--json] [--socket <path>]` | `bots.renew.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling github app [--org <organization>] [--json] [--socket <path>]` | `github.app.get` (agent) | none | 0 1 2 3 4 |
| `notchling github app check [--org <organization>] [--json] [--socket <path>]` | `github.app.check` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling github permissions [<owner/repo>] [--org <organization>] [--json] [--socket <path>]` | `github.permissions` (agent), `delivery.permission.list` (agent) | none | 0 1 2 3 4 |
| `notchling github permission <owner/repo> <issues|comment|push|pr|merge|release> on|off [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `delivery.permission.ask` (agent, acts), `delivery.permission.off` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling github repos [--org <organization>] [--limit <n>] [--cursor <n>] [--json] [--socket <path>]` | `github.repos` (agent) | none | 0 1 2 3 4 |
| `notchling github grants [--org <organization>] [--limit <n>] [--cursor <n>] [--json] [--socket <path>]` | `github.grants` (agent) | none | 0 1 2 3 4 |
| `notchling github enable <owner/repo> --bot reviewer|verifier [--off] [--wait] [--dry-run] [--json] [--socket <path>]` | `github.enable` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling github poll [--project <project>] [--json] [--socket <path>]` | `github.poll.now` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling github app request create|link|forget [--org <organization>] [--features <list>] [--vault-key keep|remove] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--json]` | `github.app.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling delivery metrics [--project <owner/repo>] [--days <n>] [--json] [--socket <path>]` | `delivery.metrics` (agent) | none | 0 1 2 3 4 |
| `notchling delivery status [--project <owner/repo>] [--json] [--socket <path>]` | `delivery.status` (agent) | none | 0 1 2 3 4 |
| `notchling delivery config get [<key>] --project <owner/repo> [--json] [--socket <path>]` | `delivery.config.get` (agent) | none | 0 1 2 3 4 |
| `notchling delivery config set <key> <value> --project <owner/repo> [--json] [--socket <path>]` | `delivery.config.set` (app, acts) | none | 0 1 2 3 4 |
| `notchling delivery config preview <key> <value> [<key> <value>]... --project <owner/repo> [--count <n>] [--json] [--socket <path>]` | `delivery.config.preview` (agent) | none | 0 1 2 3 4 |
| `notchling delivery config propose <key> <value> [<key> <value>]... --project <owner/repo> [--json] [--socket <path>]` | `delivery.config.propose` (agent, acts) | none | 0 1 2 3 4 |
| `notchling delivery budget <owner/repo> [--json] [--socket <path>]` | `delivery.budget.get` (agent) | none | 0 1 2 3 4 |
| `notchling delivery budget set <owner/repo> [--daily-tokens <n>] [--weekly-tokens <n>] [--daily-dollars <n>] [--weekly-dollars <n>] [--json] [--socket <path>]` | `delivery.config.propose` (agent, acts) | none | 0 1 2 3 4 |
| `notchling delivery quarantine list --project <owner/repo> [--json] [--socket <path>]` | `delivery.quarantine.list` (agent) | none | 0 1 2 3 4 |
| `notchling delivery quarantine remove <test> --project <owner/repo> --reason <text> [--json] [--socket <path>]` | `delivery.quarantine.propose` (agent, acts) | none | 0 1 2 3 4 |
| `notchling delivery train status [--project <owner/repo>] [--json] [--socket <path>]` | `delivery.train.status` (agent) | none | 0 1 2 3 4 |
| `notchling delivery gate status [--project <owner/repo>] [--json] [--socket <path>]` | `delivery.gate.status` (agent) | none | 0 1 2 3 4 |
| `notchling delivery shadow [--project <owner/repo>] [--json] [--socket <path>]` | `delivery.shadow` (agent) | none | 0 1 2 3 4 |
| `notchling delivery train run [--project <owner/repo>] [--off] [--json] [--socket <path>]` | `delivery.train.run` (app, acts) | none | 0 1 2 3 4 |
| `notchling delivery train hold [<pr>] --project <owner/repo> --reason <text> [--json] [--socket <path>]` | `delivery.train.hold` (agent, acts) | none | 0 1 2 3 4 |
| `notchling delivery train resume [<pr>] --project <owner/repo> [--json] [--socket <path>]` | `delivery.train.resume` (app, acts) | none | 0 1 2 3 4 |
| `notchling delivery merge status --project <owner/repo> [--json] [--socket <path>]` | `delivery.merge.status` (agent) | none | 0 1 2 3 4 |
| `notchling delivery merge ask --project <owner/repo> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `delivery.merge.ask` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling delivery merge off --project <owner/repo> [--json] [--socket <path>]` | `delivery.merge.off` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling delivery train ask --reason <text> [--project <owner/repo>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `delivery.train.ask` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling delivery train log [--project <owner/repo>] [--limit <n>] [--json] [--socket <path>]` | `delivery.train.log` (agent) | none | 0 1 2 3 4 |
| `notchling delivery autonomy revert <pr> --project <owner/repo> [--dry-run] [--json] [--socket <path>]` | `projects.autonomy.request_set` (agent, acts) | none | 0 1 2 3 4 |
| `notchling release smoke record --version <X.Y.Z> --result <pass|fail> --machine <name> [--build <beta|main>] [--beta <N>] [--job <id>] [--project <owner/repo>] [--json] [--socket <path>]` | `release.smoke.record` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling release smoke status [--version <X.Y.Z>] [--beta <N>] [--json] [--socket <path>]` | `release.smoke.status` (agent) | none | 0 1 2 3 4 |
| `notchling release smoke run --version <X.Y.Z> --project <owner/repo> [--beta <N>] [--machine <name>] [--json] [--socket <path>]` | `release.smoke.run` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling release cut --version <X.Y.Z> --project <owner/repo> [--json] [--socket <path>]` | `release.cut` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling release promote --version <X.Y.Z> --beta <N> --project <owner/repo> [--json] [--socket <path>]` | `release.promote` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling release switch on [--json] [--socket <path>]` | `release.switch.on` (app, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling release switch off [--json] [--socket <path>]` | `release.switch.off` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks nightly status [<path>] [--json] [--socket <path>]` | `checks.nightly.status` (agent) | none | 0 1 2 3 4 |
| `notchling checks nightly run-now [<path>] [--json] [--socket <path>]` | `checks.nightly.run_now` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks nightly window <HH:MM-HH:MM> [<path>] [--json] [--socket <path>]` | `checks.nightly.window` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks scan [<path>] [--json] [--socket <path>]` | `checks.scan` (agent) | none | 0 1 2 3 4 |
| `notchling checks scorecard [<path>] [--json] [--socket <path>]` | `checks.scorecard` (agent) | none | 0 1 2 3 4 |
| `notchling checks config [<path>] [--json] [--socket <path>]` | `checks.config.get` (agent) | none | 0 1 2 3 4 |
| `notchling checks ci [--path <folder>] [--json] [--socket <path>]` | `checks.ci` (agent) | none | 0 1 2 3 4 |
| `notchling checks run [<path>] [--set <name>] [--json] [--socket <path>]` | `checks.run` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks approve [<path>] --set <name> --hash <sha256> [--json] [--socket <path>]` | `checks.config.approve` (app, acts) | none | 0 1 2 3 4 |
| `notchling checks queue [--json] [--socket <path>]` | `checks.queue` (agent) | none | 0 1 2 3 4 |
| `notchling checks gate [status] [<path>] [--session <id>] [--json] [--socket <path>]` | `checks.gate.status` (agent) | none | 0 1 2 3 4 |
| `notchling checks gate on|off [<path>] [--retries <1-5>] [--on-timeout pass|block] [--feedback codex|antigravity=on|off] [--warm on|off] [--json] [--socket <path>]` | `checks.gate.set` (app, acts) | none | 0 1 2 3 4 |
| `notchling checks gate pause|resume --session <id> [--json] [--socket <path>]` | `checks.gate.pause` (app, acts) | none | 0 1 2 3 4 |
| `notchling checks lessons [<path>] [--json] [--socket <path>]` | `checks.lessons.list` (agent) | none | 0 1 2 3 4 |
| `notchling checks lesson off|on <id> [<path>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.lessons.request_set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks mistakes [list] [<path>] [--fingerprint <fp>] [--source <source>] [--json] [--socket <path>]` | `checks.mistakes.list` (agent) | none | 0 1 2 3 4 |
| `notchling checks mistakes propose <fp> [<path>] [--json] [--socket <path>]` | `checks.mistakes.propose` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks mistakes record [<path>] --source gate|ci|review|guard [--session <id>] [--tool <t> --code <c>] [--test <name>] [--job <job> [--step <step>]] [--guard-rule <id>] [--category <c> [--rule <id>]] [--line <text>] [--json] [--socket <path>]` | `checks.mistakes.record` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks mistakes write|not-now|never|ruled <fp> [<path>] [--tool <t>] [--rule <id>] [--json] [--socket <path>]` | `checks.mistakes.answer` (app, acts) | none | 0 1 2 3 4 |
| `notchling checks evals [<path>] [--json] [--socket <path>]` | `checks.evals.list` (agent) | none | 0 1 2 3 4 |
| `notchling checks upgrades [<path>] [--json] [--socket <path>]` | `checks.upgrades.list` (agent) | none | 0 1 2 3 4 |
| `notchling checks eval [run] <id> [<path>] [--trials <5-20>] [--json] [--socket <path>]` | `checks.evals.run` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks eval show <run> [--json] [--socket <path>]` | `checks.evals.show` (agent) | none | 0 1 2 3 4 |
| `notchling checks eval stop <run> [--json] [--socket <path>]` | `checks.evals.stop` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks upgrade <job> [<path>] [--json] [--socket <path>]` | `checks.upgrades.start` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks upgrade start|not-now|open <job> [<path>] [--tool codex|agy|claude] [--json] [--socket <path>]` | `checks.upgrades.answer` (app, acts) | none | 0 1 2 3 4 |
| `notchling checks upgrade pr <job> [<path>] [--json] [--socket <path>]` | `checks.upgrades.pull` (agent, acts) | none | 0 1 2 3 4 5 6 7 124 |
| `notchling checks request-approval [<path>] --set <name> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.approval.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks setup [<path>] [--file <checks.json>] [--retries <1-5>] [--warm on|off] [--parts <ids>] [--no-jobs] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.setup.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks setup undo [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.setup.undo.plan` (agent), `checks.setup.undo.request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks offers [<path>] [--json] [--socket <path>]` | `checks.offers.list` (agent) | none | 0 1 2 3 4 |
| `notchling checks gate request-off [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.gate.request_off` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks gate set [<path>] [--retries <1-5>] [--on-timeout pass|block] [--feedback codex|antigravity=on|off] [--warm on|off] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.gate.request_set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks corrections [<path>] [--json] [--socket <path>]` | `checks.corrections` (agent) | none | 0 1 2 3 4 |
| `notchling checks corrections on|off <path> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.corrections.request_set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks gate request-pause|request-resume [<path>] [--session <id>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.gate.request_pause` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling checks features [<path>] [--json] [--socket <path>]` | `checks.features` (agent) | none | 0 1 2 3 4 |
| `notchling checks features draft [<path>] [--json] [--socket <path>]` | `checks.features.draft` (agent) | none | 0 1 2 3 4 |
| `notchling checks features propose [<path>] [--file <features.json>] [--expect <sha256>|none] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `checks.features.request_set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling file edit-request <path> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `file.edit_request` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling project rules <project> [--json] [--socket <path>]` | `projects.rules` (agent) | none | 0 1 2 3 4 |
| `notchling project rules set <project> <proven|person|grader|doors|corrections|1-5> on|off [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `projects.rules.request_set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |
| `notchling project autonomy [ask|tiered|full] [--project owner/repo] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]` | `projects.autonomy` (agent), `projects.autonomy.request_set` (agent, acts) | request | 0 1 2 3 4 5 6 7 124 |

## Planned

| Op | Feature | Phase |
| --- | --- | --- |
| `inbox.list` | Read the Inbox | 2 |
| `accounts.list` | Read accounts | 2 |
| `providers.list` | Read providers | 2 |
| `providers.usage` | Read provider usage | 2 |
| `limits.status` | Read limits | 2 |
| `limits.usage` | Read limits | 2 |
| `limits.set_mode` | Change the limit mode | 2 |
| `cost.summary` | Read the cost summary | 2 |
| `organizations.list` | Read the organization | 2 |
| `settings.get_acting` | Read the switches | 2 |
| `versions.check` | Check tool versions | 2 |
| `catalog.get` | Read the model catalog | 2 |
| `log.verify` | Verify the log chain | 2 |
| `session.shell_output` | Read a session's shell output | 4 |
| `session.reload.state` | Read a reload's state | 4 |
| `session.held.discard` | Discard a held message | 4 |
| `codex.children` | Read a Codex session's children | 4 |
| `agy.sessions` | List Antigravity sessions | 4 |
| `agy.state` | Read an Antigravity session | 4 |
| `agy.conversation` | Read an Antigravity conversation | 4 |
| `agy.open` | Open an Antigravity session | 4 |

## User only

| Op | Feature | Why |
| --- | --- | --- |
| `session.permission` | Answer a permission prompt | A prompt is the user's own check on an agent. |
| `agy.permission` | Answer a permission prompt | A prompt is the user's own check on an agent. |
| `agent.permission` | Answer a permission prompt | A prompt is the user's own check on an agent. |
| `install.remove` | Remove hooks and skills | An agent would remove the check on itself. |
| `log.audit.delete` | Delete the Audit | An agent would erase its own trail. |
| `log.chain.start` | Start a new log chain | An agent would erase its own trail. |
| `bridge.pair.begin` | Pair a phone | A paired phone answers cards: an agent could approve itself. |
| `bridge.pair.answer` | Pair a phone | A paired phone answers cards: an agent could approve itself. |
| `bridge.revoke` | Revoke a phone | A paired phone answers cards: an agent could approve itself. |
| `inbox.answer` | Answer an Inbox item | The card is the user's yes. |
| `consent.answer` | Answer a consent card | The card is the user's yes. |
| `ask.dismiss` | Dismiss a question | The card is the user's yes. |
| `vault.approval.answer` | Answer a secret approval | The card is the user's yes. |
| `vault.list` | List the Vault | Values never reach an agent. |
| `vault.save` | Save a secret | Values never reach an agent. |
| `vault.admin` | Use a secret on another machine | Values never reach an agent. |
| `vault.remove` | Remove a secret | Values never reach an agent. |
| `cluster.promote` | Promote a machine | It changes which machine drives the user's sessions. |
| `cluster.take_back` | Take a machine back | It changes which machine drives the user's sessions. |
| `cluster.continue_here` | Continue a session here | It changes which machine drives the user's sessions. |
| `session.take_back` | Take a session back | It changes which machine drives the user's sessions. |
| `organizations.create` | Create an organization | It changes what an agent may see. |
| `organizations.rename` | Rename an organization | It changes what an agent may see. |
| `organizations.color.set` | Colour an organization | It changes what an agent may see. |
| `organizations.folders.set` | Set an organization's folders | It changes what an agent may see. |
| `organizations.delete` | Delete an organization | It changes what an agent may see. |
| `bots.feedback` | Rate a review's findings | The rating is the user's measure of the reviewer: an agent would mark its own work useful. |
| `bots.personal.install` | Set up a personal bot | The owner decides a bot's soul, memory and resume. |
| `bots.personal.resume` | Resume a personal bot | The owner decides a bot's soul, memory and resume. |
| `bots.soul.apply` | Change a bot's soul | The owner decides a bot's soul, memory and resume. |
| `bots.memory.apply` | Change a bot's memory | The owner decides a bot's soul, memory and resume. |
| `bots.skill.install` | Give a bot a skill | The owner decides a bot's soul, memory and resume. |
| `bots.memory.undo` | Undo a bot's memory change | The owner decides a bot's soul, memory and resume. |
| `bots.action.decide` | Answer a bot's action card | The owner decides a bot's soul, memory and resume. |
| `bots.secret.share` | Let a bot use a secret | Values never reach an agent. |
| `bots.channel.add` | Connect a bot to Telegram | Values never reach an agent. |
| `bots.channel.pair` | Pair a Telegram account | Values never reach an agent. |
| `github.app.create` | Create the organization's GitHub App | The GitHub App acts on GitHub as the user's own: the user makes, links and forgets it in the browser and the app. |
| `github.app.create.paste` | Finish creating the GitHub App | The GitHub App acts on GitHub as the user's own: the user makes, links and forgets it in the browser and the app. |
| `github.app.link` | Use an existing GitHub App | The GitHub App acts on GitHub as the user's own: the user makes, links and forgets it in the browser and the app. |
| `github.app.forget` | Forget the GitHub App | The GitHub App acts on GitHub as the user's own: the user makes, links and forgets it in the browser and the app. |
| `github.app.flow` | Open the GitHub App page after a card's yes | The GitHub App acts on GitHub as the user's own: the user makes, links and forgets it in the browser and the app. |
| `bots.verify.settings.apply` | Apply a wider Verifier settings change after a card's yes | Posting more, reproducing elsewhere or trusting more reporters widens what the Verifier does: the user says yes on a card. |
| `bots.review.settings.apply` | Apply a wider Reviewer settings change after a card's yes | Posting on GitHub, looking more often or reading another rules file widens what the Reviewer does: the user says yes on a card. |
| `github.enable.apply` | Turn a bot on or off | Turning a bot on lets it read and write on a repository: the user says yes on a card. |
| `bots.work_status.apply` | Turn Work Status on after a card's yes | Turning Work Status on lets the bot move issues on the project board: the user says yes on a card. |
| `bots.verdict.edit` | Edit what a Verifier card will post | A Verifier comment speaks as the user's App on GitHub: the user words and sends it. |

## Internal

| Op | Why |
| --- | --- |
| `hello` | protocol |
| `cluster.job.files` | node |
| `workspace.remove` | node |
| `ask.list` | app_ui |
| `ask.withdraw` | protocol |
| `update.redeem` | protocol |
| `consent.list` | app_ui |
| `consent.opened` | app_ui |
| `file.edit_done` | app_ui |
| `hook.request` | hook |
| `agent.reviewed` | hook |
| `checks.gate.request` | hook |
| `checks.setup.apply` | app_ui |
| `checks.setup.undo.apply` | app_ui |
| `checks.corrections.set` | app_ui |
| `checks.lessons.set` | app_ui |
| `checks.features.set` | app_ui |
| `projects.rules.set` | app_ui |
| `projects.autonomy.set` | app_ui |
| `session.question` | hook |
| `agy.sidecar.take` | hook |
| `agy.sidecar.report` | hook |
| `agy.sidecar.status` | hook |
| `agy.hook` | hook |
| `vault.request.cancel` | app_ui |
| `settings.set_acting` | app_ui |
| `bridge.set` | app_ui |
| `settings.set_switch` | app_ui |
| `session.new` | app_ui |
| `session.answer` | app_ui |
| `session.command` | app_ui |
| `session.dialog` | app_ui |
| `session.dialog_pick` | app_ui |
| `session.dialog_dismiss` | app_ui |
| `session.chrome` | app_ui |
| `embed.refresh` | app_ui |
| `embed.settings` | app_ui |
| `embed.remove` | app_ui |
| `embed.fetch` | app_ui |
| `embed.fetch.cancel` | app_ui |
| `agent.state` | app_ui |
| `agent.trust` | app_ui |
| `agent.set_option` | app_ui |
| `agent.endpoint.save` | app_ui |
| `agent.endpoint.remove` | app_ui |
| `agent.mcp.set` | app_ui |
| `agent.mcp.remove` | app_ui |
| `claude.mcp.add` | app_ui |
| `claude.mcp.remove` | app_ui |
| `claude.mcp.login` | app_ui |
| `agy.set_option` | app_ui |
| `folder.trust` | app_ui |
| `session.reply` | app_ui |
| `session.send` | app_ui |
| `session.interrupt` | app_ui |
| `session.stop` | app_ui |
| `session.remove` | app_ui |
| `codex.send` | app_ui |
| `codex.stop` | app_ui |
| `codex.chrome` | app_ui |
| `codex.delete` | app_ui |
| `agy.send` | app_ui |
| `agy.cancel` | app_ui |
| `vault.pending` | app_ui |
| `inbox.seen` | app_ui |
| `accounts.add.finish` | app_ui |
| `accounts.result` | app_ui |
| `providers.add.cancel` | app_ui |
| `git.status` | app_ui |
| `git.diff` | app_ui |
| `git.branch_diff_stat` | app_ui |
| `git.branch_diff_file` | app_ui |
| `git.branches` | app_ui |
| `git.worktrees` | app_ui |
| `git.branch_list` | app_ui |
| `outbox.list` | app_ui |
| `activity.list` | app_ui |
| `prompts.list` | app_ui |
| `cluster.side_copy.hide` | app_ui |
| `cluster.create` | app_ui |
| `cluster.join.token` | app_ui |
| `cluster.invite` | app_ui |
| `cluster.member.set` | app_ui |
| `cluster.remove` | app_ui |
| `cluster.main.set` | app_ui |
| `cluster.move_home` | app_ui |
| `cluster.move.now` | app_ui |
| `cluster.failover.set` | app_ui |
| `cluster.allow.set` | app_ui |
| `cluster.follow` | app_ui |
| `cluster.return` | app_ui |
| `accounts.switch` | app_ui |
| `accounts.add.begin` | app_ui |
| `accounts.remove` | app_ui |
| `accounts.login` | app_ui |
| `accounts.move_all` | app_ui |
| `lanes.list` | app_ui |
| `lanes.create` | app_ui |
| `lanes.remove` | app_ui |
| `lanes.switch` | app_ui |
| `lanes.restart_service` | app_ui |
| `providers.switch` | app_ui |
| `providers.add.begin` | app_ui |
| `providers.remove` | app_ui |
| `providers.refresh` | app_ui |
| `session.move` | app_ui |
| `shell.stop` | app_ui |
| `machines.apply` | app_ui |
| `install.apply` | app_ui |
| `delivery.merge.on` | app_ui |
| `delivery.permission.on` | app_ui |
| `cost.profile.set` | app_ui |
| `versions.update_local` | app_ui |
| `tailscale.switch` | app_ui |
| `agy.sidecar.setup` | app_ui |
| `organizations.folders.preview` | app_ui |
