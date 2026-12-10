use crate::commands::{read, row, Row, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "checks scan",
        "notchling checks scan [<path>] [--json] [--socket <path>]",
        "read a project's files and show which of the seven check layers it has, with the file and line behind each, without running anything; keeps the scorecard",
        &[read("checks.scan")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "checks scorecard",
        "notchling checks scorecard [<path>] [--json] [--socket <path>]",
        "the last scorecard kept for a project (scanned now if there is none), or every kept scorecard when no path is given",
        &[read("checks.scorecard")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
];
