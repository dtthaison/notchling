use crate::commands::{acts, read, row, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "limits",
        "notchling limits [--tool <claude|codex|agy> [--pool <name>] [--raw]] [--json] [--socket <path>]",
        "whether each tool can run now, its pools and windows and how old the reading is; with --tool exits 0 when usable and 1 when not (4 for other_organization), the reason in the error (credits_out, pool_full, signed_out, stale, limit_reached, other_organization); a tool or pool that is not there or matches twice is a usage error, exit 2 (unknown_tool, unknown_pool, ambiguous_pool), and the message lists the choices",
        &[read("limits.summary")],
        "none",
        true,
        READ_EXITS,
        "notchling-delegate",
    ),
    row(
        "limits recheck",
        "notchling limits recheck --tool <codex|agy> [--json] [--socket <path>]",
        "takes a fresh reading for the account in use and clears the stored delegate hits of that tool whose pool has room again; lists what it cleared and what it kept, with why; once a minute per tool (exit 7, retryAfterMs)",
        &[acts("limits.recheck")],
        "none",
        true,
        ACT_EXITS,
        "notchling-delegate",
    ),
];
