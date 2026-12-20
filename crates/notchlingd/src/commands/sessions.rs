use crate::commands::{acts, read, row, waits, with_switch, Row, ACT_EXITS, READ_EXITS};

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
    row(
        "session rename",
        "notchling session rename <id> <name> [--json] [--socket <path>]",
        "give any session a name Chat, the notch, search and the phone show, for every tool; an empty name goes back to the tool's own title",
        &[acts("session.rename")],
        "none",
        true,
        READ_EXITS,
        "notchling-sessions",
    ),
    waits(row(
        "session continue",
        "notchling session continue <id> [--account <name>] [--model <name>] [--tool claude|codex|agy] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
        "continue a session on another account or model, or hand its work to a new session of another tool; free for a session you started, a card for any other",
        &[with_switch(acts("session.continue"), "acting")],
        "own_free",
        true,
        ACT_EXITS,
        "notchling-sessions",
    )),
];
