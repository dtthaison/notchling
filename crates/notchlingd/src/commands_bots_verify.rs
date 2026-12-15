use crate::commands::{acts, app, read, row, waits, with_switch, Row, ACT_EXITS, READ_EXITS};

pub(crate) const VERIFY_SETTINGS: &str =
    "Posting more, reproducing elsewhere or trusting more reporters widens what the Verifier does: the user says yes on a card.";
pub(crate) const REVIEW_SETTINGS: &str =
    "Posting on GitHub, looking more often or reading another rules file widens what the Reviewer does: the user says yes on a card.";
pub(crate) const WORK_STATUS: &str =
    "Turning Work Status on lets the bot move issues on the project board: the user says yes on a card.";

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
        "an issue's GitHub Status, whether it is open, and whether Work Status is on for the project with its moves today and whether it is held",
        &[with_switch(read("bots.issue_status.get"), "bots")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    waits(row(
        "bot work-status",
        "notchling bot work-status [--project <p>] on|off [--wait] [--dry-run] [--json] [--socket <path>]",
        "Turn Work Status on or off for a project: the bot moves an issue to In progress when its agent branch appears and to In review when a pull request that closes it opens, never backwards, with no comment and at most 40 moves a day. Off applies at once; on asks the user on a card. See bot status for the state",
        &[with_switch(acts("bots.work_status.set"), "bots")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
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
    row(
        "bot review",
        "notchling bot review <pr> --project <p> [--json] [--socket <path>]",
        "have the Reviewer review one pull request now, through the bots' limits and grants: it reviews the head if the author is trusted or a collaborator added the review label, stores the findings (see bot reviews) and posts a comment-only review on GitHub when the project's Post setting is on",
        &[with_switch(acts("bots.review.run"), "bots")],
        "none",
        true,
        ACT_EXITS,
        "notchling",
    ),
    waits(row(
        "bot review settings",
        "notchling bot review settings --project <p> [--every <min>] [--post on|off] [--rules-file <path>] [--wait] [--dry-run] [--json] [--socket <path>]",
        "the Reviewer's settings for a project: how often it looks for new pull request heads (5 to 60 minutes), whether it posts its reviews on GitHub, and the rules file it reads from the base branch; with a flag it changes them: a narrower change (posting off, looking less often) applies at once, a wider one asks you on a card",
        &[
            read("bots.review.settings.get"),
            with_switch(acts("bots.review.settings.request"), "bots"),
        ],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    )),
    row(
        "bot eval",
        "notchling bot eval [<bot>] [--skill <skill>] [--live] [--json] [--socket <path>]",
        "replay the built-in bot skills over recorded replies and report each case as passed or failed; live runs (--live) aren't available yet",
        &[read("bots.eval.run")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bot page publish",
        "notchling bot page publish <bot> <page> [--to <folder>] [--org <organization>] [--json] [--socket <path>]",
        "ask to publish a local page to a folder on this Mac: a card shows its preview, where it goes and who can see it; the folder is kept for the next time",
        &[with_switch(acts("bots.page.publish.request"), "bots"), app("bots.page.publish")],
        "request",
        true,
        ACT_EXITS,
        "notchling",
    ),
];
