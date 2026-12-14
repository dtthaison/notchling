use crate::commands::{acts, read, row, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "bot machine",
        "notchling bot machine <bot> [--org <organization>] [--json] [--socket <path>]",
        "where a personal bot runs: the cluster machine it is pinned to, or this Mac and why",
        &[read("bots.machine")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bot pin",
        "notchling bot pin|unpin <bot> [<machine>] [--org <organization>] [--json] [--socket <path>]",
        "run a personal bot on a cluster machine of its organization that is marked to run models, or on this Mac again; what it makes comes back to this Mac; an agent's pin asks on an Inbox card",
        &[acts("bots.pin")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    ),
];
