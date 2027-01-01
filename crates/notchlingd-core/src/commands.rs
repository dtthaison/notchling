use crate::commands_bots::verify::{REVIEW_SETTINGS, VERIFY_SETTINGS, WORK_STATUS};
use crate::commands_github::{GITHUB_APP, GITHUB_ENABLE};
pub use crate::commands_internal::{via_of, Internal, INTERNAL, INTERNAL_WHYS};
use serde_json::{json, Value};

pub struct OpUse {
    pub op: &'static str,
    pub tier: &'static str,
    pub acts: bool,
    pub switch: Option<&'static str>,
}

pub(crate) const fn read(op: &'static str) -> OpUse {
    OpUse {
        op,
        tier: "agent",
        acts: false,
        switch: None,
    }
}

pub(crate) const fn acts(op: &'static str) -> OpUse {
    OpUse {
        op,
        tier: "agent",
        acts: true,
        switch: None,
    }
}

pub(crate) const fn with_switch(op: OpUse, switch: &'static str) -> OpUse {
    OpUse {
        switch: Some(switch),
        ..op
    }
}

pub(crate) const fn app(op: &'static str) -> OpUse {
    OpUse {
        op,
        tier: "app",
        acts: true,
        switch: None,
    }
}

pub struct Row {
    pub command: &'static str,
    pub usage: &'static str,
    pub summary: &'static str,
    pub ops: &'static [OpUse],
    pub consent: &'static str,
    pub json: bool,
    pub waits: bool,
    pub idempotent: bool,
    pub exits: &'static [i32],
    pub skill: &'static str,
}

pub(crate) const READ_EXITS: &[i32] = &[0, 1, 2, 3, 4];
pub(crate) const LOCAL_EXITS: &[i32] = &[0, 1, 2];
pub const ACT_EXITS: &[i32] = &[0, 1, 2, 3, 4, 5, 6, 7, 124];

#[allow(clippy::too_many_arguments)]
pub(crate) const fn row(
    command: &'static str,
    usage: &'static str,
    summary: &'static str,
    ops: &'static [OpUse],
    consent: &'static str,
    json: bool,
    exits: &'static [i32],
    skill: &'static str,
) -> Row {
    Row {
        command,
        usage,
        summary,
        ops,
        consent,
        json,
        waits: false,
        idempotent: false,
        exits,
        skill,
    }
}

pub(crate) const fn waits(row: Row) -> Row {
    Row { waits: true, ..row }
}

pub(crate) const fn idempotent(row: Row) -> Row {
    Row {
        idempotent: true,
        ..row
    }
}

pub const BASE: &[Row] = &[
    row(
        "status",
        "notchling status [--json] [--socket <path>]",
        "the daemon's version, pid, uptime and clients",
        &[read("daemon.status")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "sessions",
        "notchling sessions [--json] [--socket <path>]",
        "the sessions the daemon sees",
        &[read("sessions.list")],
        "none",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
    row(
        "providers",
        "notchling providers [--json]",
        "what Notchling can do for each tool: native, fallback, not applicable, gap",
        &[],
        "none",
        true,
        LOCAL_EXITS,
        "notchling",
    ),
    row(
        "whats-new",
        "notchling whats-new [<version>] [--all] [--json]",
        "the release notes of this version, or of a version you name, from the changelog built into the app",
        &[],
        "none",
        true,
        LOCAL_EXITS,
        "notchling",
    ),
    row(
        "diagnostics",
        "notchling diagnostics [--check] [--budgets <file>] [--json] [--socket <path>]",
        "how heavy Notchling is now: the app's memory, peak memory, CPU and Chat redraws a second, the daemon's memory and CPU, the size of the app and daemon programs, the memory of the helper programs (embed, agy-sidecar, agent, ptyhost) and the cache sizes; --check compares them with the budgets in perf-budgets.toml (or --budgets <file>) and exits 1 when one is over",
        &[read("diagnostics.report")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "perf check",
        "notchling perf check [--results <file>] [--budgets <file>] [--json] [--socket <path>]",
        "the latest idle, soak and cold start results (tools/perf/soak.sh writes them) against the budgets in perf-budgets.toml (or --budgets <file>): exits 1 when one is over or the soak's memory kept growing",
        &[read("perf.check")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "disk status",
        "notchling disk status [--json] [--socket <path>]",
        "free and total space on the data disk, the free space a delegated --write job needs to start, the free space under which the Inbox warns and under which running --write jobs pause",
        &[read("disk.status")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    waits(row(
        "disk clean",
        "notchling disk clean [--dry-run] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--json] [--socket <path>]",
        "list the build folders Notchling made for --write jobs, with sizes and why each stays or can go; after a card, delete only the ones whose worktree is gone or whose branch is merged; --dry-run deletes nothing",
        &[acts("disk.clean")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
    row(
        "pages",
        "notchling pages [words] [--json] [--socket <path>]",
        "the saved Artifact pages of this session's organization (id, title, account), newest first",
        &[read("pages.list")],
        "none",
        true,
        READ_EXITS,
        "notchling-pages",
    ),
    row(
        "page",
        "notchling page <link|id|words> [--json] [--socket <path>]",
        "where a saved page of this session's organization is, and who can republish it",
        &[read("pages.find")],
        "none",
        true,
        READ_EXITS,
        "notchling-pages",
    ),
    row(
        "agent",
        "notchling agent [<folder>] [-p <prompt>] [--endpoint <vault entry>] [--base-url <url>] [--model --allow-http --output-format --max-turns --max-budget-tokens --timeout --fail-on-deny --tools --effort --images --context <tokens> --mode --probe --resume <id> --continue --no-instructions --isolated --no-shared-skills --mcp --no-mcp --mcp-config <file> --trust --json]",
        "run Notchling's own agent over a model endpoint you added: a terminal session, or one prompt with -p (probe checks an endpoint's tools, sessions lists this folder's, skills lists the skills it would load)",
        &[],
        "none",
        true,
        &[0, 1, 2, 5, 7, 124],
        "notchling",
    ),
    row(
        "agent skills",
        "notchling agent skills [<folder>] [--home <folder>] [--tools full|small] [--no-shared-skills] [--trust] [--json]",
        "the skills Notchling's agent would load for a folder, with where each comes from",
        &[],
        "none",
        true,
        &[0, 1, 2],
        "notchling",
    ),
    row(
        "agent mcp",
        "notchling agent mcp list|add|remove|import [<name>] [--url <url>] [--env KEY=${vault:<entry>}] [--header Name=${vault:<entry>}] [--headers-helper <command>] [--from claude|codex|antigravity] [--replace] [--allow-http] [--home <folder>] [--json] [-- <command> [args]]",
        "the MCP servers Notchling's agent can use: list them, add or remove one, or import them from Claude Code, Codex or Antigravity (secrets become Vault references, never values)",
        &[],
        "none",
        true,
        &[0, 1, 2],
        "notchling",
    ),
    row(
        "delegate",
        "notchling delegate <codex|agy|claude> [--model --effort --folder --out --write --map --commands <a,b,c|none> --session --timeout --account <id|auto> --for <role> --urgent --waiting-since <time> --reason <text> --json --no-checks --review-rounds <0-3>] -- <prompt>",
        "hand a job to another tool and retry once after a quota switch (read-only unless --write); a claude or agy --write job may run the project's check commands (its fast and full sets, git status and git diff) unless --commands names others or none, and any --write job of a Cargo project builds in its own target folder for its worktree under /tmp/nl-target-delegate; a --write job of a project with an approved full set ends on it, a failure after a reply exits 0 with code checks_failed and needsChecks (done, the checks are left to the caller), with no reply exits 1, a set that does not apply ends with code checks_skipped (exit 0), --no-checks skips it; when its review requests changes the findings go back to the same session and only the fix is reviewed again, up to --review-rounds (default 3, 0 = none), and the last findings stay in review; a worktree uses its main project's approval; claude runs on a Claude account turned on in Settings, Delegation; agy --account runs a read-only job on a saved Antigravity login",
        &[
            acts("delegate.begin"),
            acts("delegate.end"),
            acts("delegate.quota"),
            acts("delegate.claude_account"),
            acts("delegate.claude_done"),
            acts("delegate.claude_started"),
            acts("delegate.agy_account"),
            acts("delegate.agy_done"),
        ],
        "none",
        true,
        &[0, 1, 2, 3, 4, 124],
        "notchling-delegate",
    ),
    row(
        "delegate followup",
        "notchling delegate followup <session-id> [--tool <codex|agy|claude>] [--file <log>] [--machine <node>] [--model --effort --folder --write --map --timeout --account <id|auto> --json] -- <text>",
        "send a follow-up to a delegated job's session, with a trimmed error log if you give one; on another machine it needs --folder and --tool",
        &[acts("delegate.followup")],
        "none",
        true,
        &[0, 1, 2, 3, 4, 124],
        "notchling-delegate",
    ),
    row(
        "delegate status",
        "notchling delegate status [--job <session>] [--needs-person] [--json]",
        "the delegated jobs on record with each job's review: the rounds, the log of checks and review rounds, the stronger model it was handed to, and whether a person is needed",
        &[read("delegate.status")],
        "none",
        true,
        &[0, 1, 2, 3, 4],
        "notchling-delegate",
    ),
    row(
        "delegate escalate",
        "notchling delegate escalate --folder <path> [--escalated-to <model>] [--rounds <n>] [--findings <text>] [--person] [--json]",
        "note that a delegated job was handed to a stronger model or is left for a person: --person raises an Inbox card, and either way the Audit records it; the delegate command calls it itself",
        &[acts("delegate.escalate")],
        "none",
        true,
        &[0, 1, 2, 3, 4],
        "notchling-delegate",
    ),
    row(
        "delegate-models",
        "notchling delegate-models [codex|agy|claude] [--for <role>] [--written-by <tool>[:<model>]] [--urgent] [--waiting-since <time>] [--explain] [--json]",
        "the models and efforts each tool offers, and the pick for a role",
        &[read("delegate.quota_status")],
        "none",
        true,
        &[0, 1, 2, 3, 4],
        "notchling-delegate",
    ),
    row(
        "models",
        "notchling models [check|update] [--json] [--no-skills] [--force]",
        "read each tool's models and efforts; update writes Notchling's copy",
        &[read("models.check"), acts("models.update")],
        "none",
        true,
        READ_EXITS,
        "notchling-models",
    ),
    row(
        "cost report",
        "notchling cost report [--days N] [--plan api|subscription|auto] [--json]",
        "what your agents spent over the last N days and what to change",
        &[read("cost.report")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "cost setup",
        "notchling cost setup [--apply] [--consent a,b] [--json]",
        "plan the Cost Profile's files and show every diff; --apply is the app's",
        &[read("cost.setup.plan"), app("cost.setup.apply")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "cost check",
        "notchling cost check [--json]",
        "which of those files drifted since Notchling wrote them",
        &[read("cost.setup.check")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "cost undo",
        "notchling cost undo <claude|codex|agy> [--json]",
        "put one tool's files back from their backups (the app's)",
        &[app("cost.setup.undo")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "secrets",
        "notchling secrets [words] [--json] [--socket <path>]",
        "the saved secrets that fit a URL, host or words (never values)",
        &[with_switch(read("vault.find"), "vault")],
        "none",
        true,
        READ_EXITS,
        "notchling-vault",
    ),
    row(
        "secret",
        "notchling secret [--json] [--live] <name>[,<name>…] -- <command> [args…]",
        "run a command with secrets, its output hidden; --live passes your input in and shows output as it comes; exits 125 when it stops before the command, else with the command's own code (126 can't run it, 127 not found)",
        &[
            with_switch(acts("vault.use"), "vault"),
            with_switch(acts("vault.open"), "vault"),
        ],
        "by_entry",
        true,
        &[0, 125, 126, 127],
        "notchling-vault",
    ),
    idempotent(waits(row(
        "secret-request",
        "notchling secret-request <name> [--kind token|login --url --note --how --expires YYYY-MM-DD] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "ask the user to add or update a secret, named <service or host>-<env>-<what> in lowercase with dashes (emqx-dashboard-dev-admin), never a generic word like dashboards, api or login; the request is saved even with the Vault off, and waits for the user",
        &[acts("vault.request")],
        "request",
        true,
        ACT_EXITS,
        "notchling-vault",
    ))),
];

const BASE_REST: &[Row] = &[
    row(
        "shells",
        "notchling shells [--stuck] [--json] [--socket <path>]",
        "this session's background shells: id, state, how long each has run, and whether it looks stuck; --stuck lists only those that do, with the reason (no_progress: no CPU and no new output for 10 minutes)",
        &[read("shells.mine"), read("shells.stuck")],
        "none",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
    row(
        "accounts",
        "notchling accounts [--json] [--socket <path>]",
        "the accounts of this session's organization per tool, with a masked email",
        &[read("accounts.summary")],
        "none",
        true,
        READ_EXITS,
        "notchling-accounts",
    ),
    row(
        "orgs",
        "notchling orgs [--json] [--socket <path>]",
        "this session's organization and how many others exist",
        &[read("organizations.mine")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "search",
        "notchling search <words> [--kind pages|sessions] [--since <30m|24h|7d|date|seconds>] [--tool claude|codex|agy] [--project <folder>] [--account <value>] [--owner <value>] [--section <name>] [--state <name>] [--when today|<n>d|YYYY-MM] [--mode text|hybrid|semantic] [--limit <n>] [--json] [--socket <path>]",
        "pages and sessions of this session's organization that match: the last 14 days of sessions, secrets and emails masked; a flag may repeat to match any of its values, different flags all must match; each hit lists its facets; --mode hybrid or semantic also finds by meaning when Semantic Search is on, and each hit says how it matched",
        &[read("search.query")],
        "none",
        true,
        READ_EXITS,
        "notchling-pages",
    ),
    row(
        "switches",
        "notchling switches [--json] [--socket <path>]",
        "the eight daemon switches: acting, bridge, accounts, vault, install, cluster, machines, bots",
        &[read("settings.switches")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "awake",
        "notchling awake [on|off] [--json] [--socket <path>]",
        "whether the Mac is held awake; on and off change the free mode key",
        &[read("awake.state")],
        "none",
        true,
        READ_EXITS,
        "notchling-settings",
    ),
    row(
        "versions",
        "notchling versions [--latest] [--workers] [--json] [--socket <path>]",
        "the tool versions found here, the newest upstream and each worker's",
        &[read("versions.get"), read("versions.latest"), read("versions.workers")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "chrome",
        "notchling chrome [status] [--json] [--socket <path>]",
        "for each tool whether Chrome is on for new sessions and how it works",
        &[read("chrome.status")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "roles",
        "notchling roles [--json] [--socket <path>]",
        "the role table: which model each role uses",
        &[read("catalog.roles")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "chat open-file",
        "notchling chat open-file <path> [--session <id>] [--json] [--socket <path>]",
        "open a regular file on this Mac in the file panel of Notchling's Chat window (code with line numbers, JSON pretty-printed, JSONL as one row per line, images, Markdown, text); --session is accepted, but the file opens in the window's one file panel, whichever session is selected; a pipe, device or folder is refused and another machine can't ask for it",
        &[acts("chat.open_file")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "shells stop",
        "notchling shells stop <id> [--json] [--socket <path>]",
        "end the processes writing one of this session's background shells (SIGTERM, then SIGKILL after 3 s)",
        &[acts("shells.stop")],
        "none",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
    row(
        "session reload",
        "notchling session reload <id|self> [--after-turn] [--json]",
        "restart a session's process with the same conversation, to pick up new MCP servers, settings, skills and hooks",
        &[with_switch(acts("session.reload"), "acting")],
        "own_free",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
    waits(row(
        "session new",
        "notchling session new <folder> [--tool claude|codex|agy|agent] [--endpoint <name>] [--model <name>] [--effort <level>] [--mode plan|ask|edits] [--terminal] [--message <text>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "start a session of any tool in a folder: Claude Code (the default), Codex or Antigravity (both need --message), or a Notchling Agent over a saved endpoint (--endpoint, --model, --mode; never Full); the user says yes on a card, and the session becomes yours",
        &[with_switch(acts("session.start"), "acting")],
        "request",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session reply",
        "notchling session reply <id> <text> [--steer] [--as-text] [--as-command] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "send a message to a session; free to one you started (30 an hour), a card for any other; --steer hands it to a working Notchling Agent turn at once, not after the turn; a message that starts with a slash word the session's tool does not know is refused (exit 2) unless --as-text sends it as plain text or --as-command sends it as a command anyway",
        &[with_switch(acts("session.say"), "acting")],
        "own_free",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session stop",
        "notchling session stop|interrupt <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "stop a session, or interrupt its turn; free for yourself and sessions you started, a card for any other",
        &[with_switch(acts("session.halt"), "acting")],
        "own_free",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session remove",
        "notchling session remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "remove a session you started, refused until it is stopped: free if you stopped it, a card if the user did or the tool deletes for good (Codex); a card for any other",
        &[with_switch(acts("session.discard"), "acting")],
        "own_free",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session resume",
        "notchling session resume <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "resume an ended Claude Code session as a background job; free for a session you started unless the user stopped it, a card otherwise",
        &[with_switch(acts("session.resume"), "acting")],
        "own_free",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session answer",
        "notchling session answer <id> --answers <json> [--question <json>] [--ask-id <id>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "answer the question a session is asking; the user says yes on a card that shows the question and the answers",
        &[with_switch(acts("session.choose"), "acting")],
        "request",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session command",
        "notchling session command <id> <command> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "run a slash command in a session of any tool; the user says yes on a card, and a command that loosens permissions is refused",
        &[with_switch(acts("session.run"), "acting")],
        "request",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session dialog",
        "notchling session dialog <id> --pick <1-9>|--dismiss [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "pick an option in the dialog a session shows, or dismiss it; the user says yes on a card that shows the dialog",
        &[with_switch(acts("session.pick"), "acting")],
        "request",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session chrome",
        "notchling session chrome <id> on|off [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "turn Chrome on or off for a Claude Code session; the user says yes on a card",
        &[with_switch(acts("session.browse"), "acting")],
        "request",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    waits(row(
        "session options",
        "notchling session options <id> <option> <value> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "set an option of an Antigravity session, or the model, mode or effort of a Notchling Agent one (--model, --mode or --effort in place of <option> <value>); the user says yes on a card",
        &[with_switch(acts("session.tune"), "acting")],
        "request",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
    row(
        "cluster status",
        "notchling cluster status [--json]",
        "this machine's cluster and its members",
        &[read("cluster.status")],
        "none",
        true,
        READ_EXITS,
        "notchling-cluster",
    ),
    row(
        "cluster join",
        "notchling cluster join --token-stdin [--json]",
        "join the cluster whose token is on stdin",
        &[acts("cluster.join")],
        "none",
        true,
        READ_EXITS,
        "notchling-cluster",
    ),
    row(
        "cluster reach",
        "notchling cluster reach <addr> <port>",
        "check that a Tailscale address answers on a port",
        &[],
        "none",
        false,
        LOCAL_EXITS,
        "notchling-cluster",
    ),
    waits(row(
        "ask",
        "notchling ask [--choice <text>]... [--main-may-answer] [--wait] [--timeout <seconds>] [--json] -- <question>",
        "ask the person a question and wait for the answer",
        &[
            with_switch(acts("ask.open"), "acting"),
            with_switch(read("ask.wait"), "acting"),
        ],
        "none",
        true,
        &[0, 1, 2, 3, 4, 5, 124],
        "notchling-ask",
    )),
    row(
        "asks",
        "notchling asks [--wait] [--json]",
        "the open questions you may answer; --wait blocks until there is one",
        &[with_switch(read("ask.mine"), "acting")],
        "none",
        true,
        &[0, 1, 2, 3, 4, 124],
        "notchling-ask",
    ),
    row(
        "answer",
        "notchling answer <id> (--choice <n> | -- <text>) [--json]",
        "answer a question you may answer",
        &[with_switch(acts("ask.answer"), "acting")],
        "own_free",
        true,
        READ_EXITS,
        "notchling-ask",
    ),
    row(
        "help",
        "notchling help [--json]",
        "every command; --json for agents",
        &[],
        "none",
        true,
        &[0, 2],
        "notchling",
    ),
    row(
        "capabilities",
        "notchling capabilities [--json] [--socket <path>]",
        "what this caller may do now, and why not",
        &[read("daemon.capabilities")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
];

pub struct Planned {
    pub op: &'static str,
    pub feature: &'static str,
    pub phase: u8,
}

const fn planned(op: &'static str, feature: &'static str, phase: u8) -> Planned {
    Planned { op, feature, phase }
}

pub const PLANNED: &[Planned] = &[
    planned("inbox.list", "Read the Inbox", 2),
    planned("accounts.list", "Read accounts", 2),
    planned("providers.list", "Read providers", 2),
    planned("providers.usage", "Read provider usage", 2),
    planned("limits.status", "Read limits", 2),
    planned("limits.usage", "Read limits", 2),
    planned("limits.set_mode", "Change the limit mode", 2),
    planned("cost.summary", "Read the cost summary", 2),
    planned("organizations.list", "Read the organization", 2),
    planned("settings.get_acting", "Read the switches", 2),
    planned("versions.check", "Check tool versions", 2),
    planned("catalog.get", "Read the model catalog", 2),
    planned("log.verify", "Verify the log chain", 2),
    planned("session.shell_output", "Read a session's shell output", 4),
    planned("session.reload.state", "Read a reload's state", 4),
    planned("session.held.discard", "Discard a held message", 4),
    planned("codex.children", "Read a Codex session's children", 4),
    planned("agy.sessions", "List Antigravity sessions", 4),
    planned("agy.state", "Read an Antigravity session", 4),
    planned("agy.conversation", "Read an Antigravity conversation", 4),
    planned("agy.open", "Open an Antigravity session", 4),
];

pub struct UserOnly {
    pub op: &'static str,
    pub feature: &'static str,
    pub why: &'static str,
}

const fn only(op: &'static str, feature: &'static str, why: &'static str) -> UserOnly {
    UserOnly { op, feature, why }
}

const PROMPT: &str = "A prompt is the user's own check on an agent.";
const TRAIL: &str = "An agent would erase its own trail.";
const PHONE: &str = "A paired phone answers cards: an agent could approve itself.";
const VALUES: &str = "Values never reach an agent.";
const DRIVES: &str = "It changes which machine drives the user's sessions.";
const CARD: &str = "The card is the user's yes.";
const SCOPE: &str = "It changes what an agent may see.";
const VERDICT: &str =
    "The rating is the user's measure of the reviewer: an agent would mark its own work useful.";

const VERIFY_POST: &str =
    "A Verifier comment speaks as the user's App on GitHub: the user words and sends it.";
const BOT: &str = "The owner decides a bot's soul, memory and resume.";

pub const USER_ONLY: &[UserOnly] = &[
    only("session.permission", "Answer a permission prompt", PROMPT),
    only("agy.permission", "Answer a permission prompt", PROMPT),
    only("agent.permission", "Answer a permission prompt", PROMPT),
    only(
        "install.remove",
        "Remove hooks and skills",
        "An agent would remove the check on itself.",
    ),
    only("log.audit.delete", "Delete the Audit", TRAIL),
    only("log.chain.start", "Start a new log chain", TRAIL),
    only("bridge.pair.begin", "Pair a phone", PHONE),
    only("bridge.pair.answer", "Pair a phone", PHONE),
    only("bridge.revoke", "Revoke a phone", PHONE),
    only("inbox.answer", "Answer an Inbox item", CARD),
    only("consent.answer", "Answer a consent card", CARD),
    only("ask.dismiss", "Dismiss a question", CARD),
    only("vault.approval.answer", "Answer a secret approval", CARD),
    only("vault.list", "List the Vault", VALUES),
    only("vault.save", "Save a secret", VALUES),
    only("vault.admin", "Use a secret on another machine", VALUES),
    only("vault.remove", "Remove a secret", VALUES),
    only("cluster.promote", "Promote a machine", DRIVES),
    only("cluster.take_back", "Take a machine back", DRIVES),
    only("cluster.continue_here", "Continue a session here", DRIVES),
    only("session.take_back", "Take a session back", DRIVES),
    only("organizations.create", "Create an organization", SCOPE),
    only("organizations.rename", "Rename an organization", SCOPE),
    only("organizations.color.set", "Colour an organization", SCOPE),
    only(
        "organizations.folders.set",
        "Set an organization's folders",
        SCOPE,
    ),
    only("organizations.delete", "Delete an organization", SCOPE),
    only("bots.feedback", "Rate a review's findings", VERDICT),
    only("bots.personal.install", "Set up a personal bot", BOT),
    only("bots.personal.resume", "Resume a personal bot", BOT),
    only("bots.soul.apply", "Change a bot's soul", BOT),
    only("bots.memory.apply", "Change a bot's memory", BOT),
    only("bots.skill.install", "Give a bot a skill", BOT),
    only("bots.memory.undo", "Undo a bot's memory change", BOT),
    only("bots.action.decide", "Answer a bot's action card", BOT),
    only("bots.secret.share", "Let a bot use a secret", VALUES),
    only("bots.channel.add", "Connect a bot to Telegram", VALUES),
    only("bots.channel.pair", "Pair a Telegram account", VALUES),
    only(
        "github.app.create",
        "Create the organization's GitHub App",
        GITHUB_APP,
    ),
    only(
        "github.app.create.paste",
        "Finish creating the GitHub App",
        GITHUB_APP,
    ),
    only("github.app.link", "Use an existing GitHub App", GITHUB_APP),
    only("github.app.forget", "Forget the GitHub App", GITHUB_APP),
    only(
        "github.app.flow",
        "Open the GitHub App page after a card's yes",
        GITHUB_APP,
    ),
    only(
        "bots.verify.settings.apply",
        "Apply a wider Verifier settings change after a card's yes",
        VERIFY_SETTINGS,
    ),
    only(
        "bots.review.settings.apply",
        "Apply a wider Reviewer settings change after a card's yes",
        REVIEW_SETTINGS,
    ),
    only("github.enable.apply", "Turn a bot on or off", GITHUB_ENABLE),
    only(
        "bots.work_status.apply",
        "Turn Work Status on after a card's yes",
        WORK_STATUS,
    ),
    only(
        "bots.verdict.edit",
        "Edit what a Verifier card will post",
        VERIFY_POST,
    ),
];

pub fn rows() -> impl Iterator<Item = &'static Row> {
    BASE.iter()
        .chain(crate::commands_settings::ROWS.iter())
        .chain(crate::commands_inbox::ROWS.iter())
        .chain(crate::commands_sessions::ROWS.iter())
        .chain(BASE_REST.iter())
        .chain(crate::commands_bridge::ROWS.iter())
        .chain(crate::commands_jobs::ROWS.iter())
        .chain(crate::commands_cluster::ROWS.iter())
        .chain(crate::commands_accounts::ROWS.iter())
        .chain(crate::commands_limits::ROWS.iter())
        .chain(crate::commands_search::ROWS.iter())
        .chain(crate::commands_agent::ROWS.iter())
        .chain(crate::commands_claude_mcp::ROWS.iter())
        .chain(crate::commands_machines::ROWS.iter())
        .chain(crate::commands_setup::ROWS.iter())
        .chain(crate::commands_bots::ROWS.iter())
        .chain(crate::commands_bots::secrets::ROWS.iter())
        .chain(crate::commands_bots::verify::ROWS.iter())
        .chain(crate::commands_bots::reach::ROWS.iter())
        .chain(crate::commands_bots::grants::ROWS.iter())
        .chain(crate::commands_github::ROWS.iter())
        .chain(crate::commands_delivery::ROWS.iter())
        .chain(crate::commands_release::ROWS.iter())
        .chain(crate::commands_checks::ROWS.iter())
}

pub const SHARED_OPS: &[(&str, &str)] = &[
    ("projects.autonomy.request_set", "delivery autonomy revert"),
    ("delivery.config.propose", "delivery budget set"),
];

fn owns(row: &Row, op: &str) -> bool {
    !SHARED_OPS
        .iter()
        .any(|(shared, command)| *shared == op && *command == row.command)
}

pub fn all_ops() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = rows()
        .flat_map(|r| r.ops.iter().filter(|o| owns(r, o.op)).map(|o| o.op))
        .collect();
    all.extend(PLANNED.iter().map(|p| p.op));
    all.extend(USER_ONLY.iter().map(|u| u.op));
    all.extend(INTERNAL.iter().map(|i| i.op));
    all
}

pub fn command_of(op: &str) -> Option<(&'static Row, &'static OpUse)> {
    rows().find_map(|r| {
        r.ops
            .iter()
            .find(|o| o.op == op && owns(r, op))
            .map(|o| (r, o))
    })
}

pub fn why_not(op: &str) -> Option<(String, Value)> {
    if let Some(p) = PLANNED.iter().find(|p| p.op == op) {
        return Some((
            "This has no command yet; ask the user in words.".to_string(),
            json!({
                "reason": "not_yet",
                "phase": p.phase,
                "ask": {"command": "notchling ask -- …", "kind": "ask"},
            }),
        ));
    }
    if USER_ONLY.iter().any(|u| u.op == op) {
        return Some((
            "Only you can do this, in Notchling.".to_string(),
            json!({"reason": "never", "never": true}),
        ));
    }
    match INTERNAL.iter().find(|i| i.op == op) {
        Some(i) if i.why == "app_ui" => Some((
            "only the Notchling app may do this".to_string(),
            match i.via {
                Some(via) => json!({"reason": "app_only", "via": via}),
                None => json!({"reason": "app_only"}),
            },
        )),
        Some(_) => Some((
            "Notchling's own processes use this.".to_string(),
            json!({"reason": "internal_op"}),
        )),
        None => None,
    }
}

pub fn usage_lines() -> Vec<String> {
    rows()
        .map(|r| format!("  {}\n      {}", r.usage, r.summary))
        .collect()
}

fn op_value(o: &OpUse) -> Value {
    let mut value = json!({"op": o.op, "tier": o.tier, "acts": o.acts});
    if let Some(via) = via_of(o.op) {
        value["via"] = json!(via);
    }
    value
}

fn internal_value(i: &Internal) -> Value {
    let mut value = json!({"op": i.op, "why": i.why});
    if let Some(via) = i.via {
        value["via"] = json!(via);
    }
    value
}

fn row_value(r: &Row) -> Value {
    json!({
        "command": r.command,
        "usage": r.usage,
        "summary": r.summary,
        "ops": r.ops.iter().map(op_value).collect::<Vec<_>>(),
        "consent": r.consent,
        "json": r.json,
        "waits": r.waits,
        "idempotent": r.idempotent,
        "exits": r.exits,
        "skill": if r.skill.is_empty() { Value::Null } else { json!(r.skill) },
    })
}

pub fn registry_value() -> Value {
    json!({
        "exitCodes": crate::contract::EXIT_CODES
            .iter()
            .map(|(code, name, meaning)| json!({"code": code, "name": name, "meaning": meaning}))
            .collect::<Vec<_>>(),
        "reasons": crate::contract::REASONS,
        "commands": rows().map(row_value).collect::<Vec<_>>(),
        "planned": PLANNED
            .iter()
            .map(|p| json!({"op": p.op, "feature": p.feature, "phase": p.phase}))
            .collect::<Vec<_>>(),
        "userOnly": USER_ONLY
            .iter()
            .map(|u| json!({"op": u.op, "feature": u.feature, "why": u.why}))
            .collect::<Vec<_>>(),
        "internal": INTERNAL.iter().map(internal_value).collect::<Vec<_>>(),
    })
}

pub fn help_value(version: &str) -> Value {
    let mut value = registry_value();
    if let Some(map) = value.as_object_mut() {
        map.remove("internal");
    }
    value["notchling"] = json!(version);
    value["api"] = json!(notchling_local_api::API_VERSION);
    value
}
