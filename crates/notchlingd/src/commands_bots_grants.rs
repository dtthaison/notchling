use crate::commands::{acts, row, waits, with_switch, Row, ACT_EXITS};

pub const ROWS: &[Row] = &[
    waits(row(
        "bot renew",
        "notchling bot renew <bot> --project <p> [--wait] [--dry-run] [--json] [--socket <path>]",
        "Ask to renew a bot's grant on a project so its runs stop being skipped: the user says yes on a card.",
        &[with_switch(acts("bots.renew.request"), "bots")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
];
