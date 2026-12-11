use crate::commands::{acts, read, row, waits, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "github app",
        "notchling github app [--org <organization>] [--json] [--socket <path>]",
        "the organization's GitHub App: its number, name, owner, the Vault entry that holds its key (never the key), each installation with the permissions it granted and what the turned-on features still miss, with the link to grant them",
        &[read("github.app.get")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "github app check",
        "notchling github app check [--org <organization>] [--json] [--socket <path>]",
        "sign in as the organization's GitHub App and list its installations again; reads only, raises one Inbox card per newly missing permission",
        &[acts("github.app.check")],
        "none",
        true,
        ACT_EXITS,
        "notchling",
    ),
    row(
        "github permissions",
        "notchling github permissions [--org <organization>] [--json] [--socket <path>]",
        "the permissions the turned-on bot features need against what each installation of the organization's GitHub App granted",
        &[read("github.permissions")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    waits(row(
        "github app request",
        "notchling github app request create|link|forget [--org <organization>] [--features <list>] [--vault-key keep|remove] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--json]",
        "ask the user to create, link or forget the organization's GitHub bot; yes on the Mac opens Accounts \u{203a} GitHub for create and link, where the user finishes on GitHub; the agent hears only done or declined, never the App's key",
        &[acts("github.app.request")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
];
