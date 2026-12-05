use crate::commands::{app, read, row, Row, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "delivery metrics",
        "notchling delivery metrics [--project <owner/repo>] [--days <n>] [--json] [--socket <path>]",
        "how a project delivers: pull requests merged per week, time to merge, CI time, flaky and red runs on the default branch, and follow-up fixes, read from GitHub and kept for the trend",
        &[read("delivery.metrics")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "delivery status",
        "notchling delivery status [--project <owner/repo>] [--json] [--socket <path>]",
        "the last delivery numbers kept for each project and how they changed since the one before, without asking GitHub",
        &[read("delivery.status")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "delivery config get",
        "notchling delivery config get [<key>] --project <owner/repo> [--json] [--socket <path>]",
        "a project's .notchling/delivery.json as GitHub has it on the default branch: whether it is missing, valid or broken, and one setting or all of them",
        &[read("delivery.config.get")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "delivery config set",
        "notchling delivery config set <key> <value> --project <owner/repo> [--json] [--socket <path>]",
        "preview a change to a project's .notchling/delivery.json: prints the new file and what changed, and writes nothing; put it on a branch and open a pull request",
        &[app("delivery.config.set")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
];
