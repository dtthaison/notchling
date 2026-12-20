use crate::commands::{acts, read, row, waits, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "mcp list",
        "notchling mcp list [<name>] [--project <dir>] [--json] [--socket <path>]",
        "the Claude Code MCP servers of a project with their kind, where they are kept, a state (connected, needs sign-in, failed) and the presets Notchling offers; never a secret",
        &[read("claude.mcp.list")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    waits(row(
        "mcp add",
        "notchling mcp add|remove|login <name> [--url <url>] [--kind http|sse] [--header <Name>=${vault:<entry>}] [--env <KEY>=${vault:<entry>}] [--preset <notion|linear|sentry|atlassian|asana>] [--scope local|user|project] [--project <dir>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [-- <command> [args]]",
        "ask to add, remove or sign in to an MCP server of Claude Code for a project; the user says yes on a card, a secret is never a value (it lives in the Vault and the server names it with ${vault:<entry>}), and a sign-in opens the browser and waits for it to finish",
        &[acts("claude.mcp.request")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
];
