use crate::commands::{acts, read, row, waits, with_switch, Row, ACT_EXITS, READ_EXITS};

pub(crate) const GITHUB_APP: &str =
    "The GitHub App acts on GitHub as the user's own: the user makes, links and forgets it in the browser and the app.";

pub(crate) const GITHUB_ENABLE: &str =
    "Turning a bot on lets it read and write on a repository: the user says yes on a card.";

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
        "sign in as the organization's GitHub App and list its installations again; reads only, raises one Inbox card per newly missing permission, and when the check from the app succeeds, polls again at once the repositories whose poll GitHub refused",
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
    row(
        "github repos",
        "notchling github repos [--org <organization>] [--limit <n>] [--cursor <n>] [--json] [--socket <path>]",
        "the repositories each installation of the organization's GitHub App can reach, with whether each is private or archived and its default branch; at most 500 an installation, and the list says when it was cut; installations come a page at a time, and the reply's `next` is the cursor of the next page",
        &[read("github.repos")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "github grants",
        "notchling github grants [--org <organization>] [--limit <n>] [--cursor <n>] [--json] [--socket <path>]",
        "for each bot feature (Core, Verifier, Work Status, Reviewer, Merge Cards, Builder) the permissions it needs, whether the organization has it turned on, and which of them each installation of the GitHub App still lacks; reads what was last checked, nothing from GitHub; installations come a page at a time, and the reply's `next` is the cursor of the next page",
        &[read("github.grants")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    waits(row(
        "github enable",
        "notchling github enable <owner/repo> --bot reviewer|verifier [--off] [--wait] [--dry-run] [--json] [--socket <path>]",
        "turn the Reviewer or the Verifier on (or off with --off) for the project that has this repository; on is refused unless the organization's GitHub App can reach the repository, and a change asks the user on a card; a bot already that way answers at once",
        &[with_switch(acts("github.enable"), "bots")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
    row(
        "github poll",
        "notchling github poll [--project <project>] [--json] [--socket <path>]",
        "read GitHub now for the repositories of the projects the Verifier looks after, instead of waiting for the next poll; at most once a minute per repository and never while GitHub asked to wait; what it finds starts checks as a poll would, and those can post verdicts",
        &[acts("github.poll.now")],
        "none",
        true,
        ACT_EXITS,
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
