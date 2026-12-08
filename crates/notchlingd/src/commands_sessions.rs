use crate::commands::{read, row, Row, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "sessions history",
        "notchling sessions history [--limit <n>] [--before <cursor>] [--json] [--socket <path>]",
        "the sessions Notchling no longer lists, newest first: the ones that ended in the last day, then older Claude Code sessions of this session's organization from the last 14 days (title masked); --before takes the next cursor of an earlier reply",
        &[read("sessions.history")],
        "none",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
    row(
        "sessions message",
        "notchling sessions message <session> <message> [--format markdown|html] [--json] [--socket <path>]",
        "one message of a Claude Code session of this session's organization as Markdown or as the HTML Chat's Copy puts on the clipboard; <message> is a message id, its number, last (the latest answer) or last-user; another session's text is masked, this session's own is not",
        &[read("sessions.message")],
        "none",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
];
