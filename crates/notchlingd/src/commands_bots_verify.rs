use crate::commands::{acts, read, row, with_switch, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "bot verdicts",
        "notchling bot verdicts [--project <p>] [--limit <n>] [--json] [--socket <path>]",
        "what the Verifier decided about the latest issues, newest first: class, outcome, the evidence it found (model text), the duplicate it named and the details it found missing",
        &[read("bots.verdicts")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bot posts",
        "notchling bot posts [--project <p>] [--kind comment|status|label|review] [--limit <n>] [--json] [--socket <path>]",
        "what the bots posted to GitHub, newest first: each comment, Status move, label or review with its state, link and error",
        &[read("bots.posts")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bot status",
        "notchling bot status <issue> [--project <p>] [--json] [--socket <path>]",
        "an issue's GitHub Status and whether it is open",
        &[with_switch(read("bots.issue_status.get"), "bots")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bot verdict send",
        "notchling bot verdict send <issue> [--project <p>] [--json] [--socket <path>]",
        "ask to post a held verdict: it puts a card with the exact comment and Status move in the Inbox; nothing goes to GitHub until you choose Send",
        &[with_switch(acts("bots.verdict.send.request"), "bots")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    ),
];
