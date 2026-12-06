use crate::commands::{acts, read, row, waits, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    waits(row(
        "agent endpoint add",
        "notchling agent endpoint add|update|remove <name> [--preset <preset>] [--url <url>] [--vault-entry <entry>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "ask to add, change or remove a model endpoint for Notchling's agent (presets: ollama, lmstudio, openrouter, deepseek, minimax, custom); the user says yes on a card, and a key is never a flag: it lives in the Vault or is added in Notchling",
        &[acts("agent.endpoint.request")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
    row(
        "agent endpoint list",
        "notchling agent endpoint list [--json] [--socket <path>]",
        "the model endpoints added for Notchling's agent, with their address, which Vault entry holds the key and the last test; never a key",
        &[read("agent.endpoints")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "agent endpoint test",
        "notchling agent endpoint test <name> [--model <model>] [--json] [--socket <path>]",
        "check that an endpoint answers, lists its models and supports tools, and keep the result",
        &[acts("agent.endpoint.test")],
        "none",
        true,
        &[0, 1, 2, 3, 4, 5, 7, 124],
        "notchling",
    ),
    row(
        "agent acp",
        "notchling agent acp [--home <folder>] [--endpoint <name>] [--base-url <url>] [--allow-http] [--no-sandbox] [--allow <rule>] [--deny <rule>]",
        "internal: serve one Notchling Agent session over the Agent Client Protocol on standard input and output, for Notchling to drive; people and agents don't run it",
        &[],
        "none",
        false,
        &[0, 1, 2],
        "notchling",
    ),
];
