use super::GENERAL;
use super::{ex, Example};

pub(crate) fn checks_rows() -> Vec<Example> {
    vec![
        ex(GENERAL,"checks nightly status [<path>] [--json] [--socket <path>]").sub("[<path>]","").parse_only("nightly needs a project and a cluster"),
        ex(GENERAL,"checks nightly run-now [<path>] [--json] [--socket <path>]").sub("[<path>]","").parse_only("nightly needs a project and a cluster"),
        ex(GENERAL,"checks nightly window <HH:MM-HH:MM> [<path>] [--json] [--socket <path>]").sub("[<path>]","").sub("<HH:MM-HH:MM>","01:00-06:00").parse_only("nightly needs a project and a cluster"),
        ex(GENERAL, "checks scan [<path>] [--json] [--socket <path>]")
            .sub("[<path>]", "")
            .parse_only("it reads the current folder"),
        ex(
            GENERAL,
            "checks scorecard [<path>] [--json] [--socket <path>]",
        )
        .sub("[<path>]", ""),
        ex(GENERAL, "checks config [<path>] [--json] [--socket <path>]")
            .sub("[<path>]", "")
            .parse_only("it reads the current folder"),
        ex(
            GENERAL,
            "checks ci [--path <folder>] [--json] [--socket <path>]",
        )
        .sub("[--path <folder>]", "")
        .parse_only("it reads the current folder"),
        ex(
            GENERAL,
            "checks run [<path>] [--set <name>] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("[--set <name>]", "--set fast")
        .parse_only("it runs only a set approved on this Mac"),
        ex(
            GENERAL,
            "checks approve [<path>] --set <name> --hash <sha256> [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("<name>", "fast")
        .sub("<sha256>", "00")
        .parse_only("only the user approves"),
        ex(
            GENERAL,
            "checks gate [status] [<path>] [--session <id>] [--json] [--socket <path>]",
        )
        .sub("[status]", "status")
        .sub("[<path>]", "")
        .sub("[--session <id>]", "--session s1")
        .parse_only("it reads the gate's data folder"),
        ex(
            GENERAL,
            "checks gate on|off [<path>] [--retries <1-5>] [--on-timeout pass|block] [--feedback codex|antigravity=on|off] [--warm on|off] [--json] [--socket <path>]",
        )
        .sub("on|off", "on")
        .sub("[<path>]", "")
        .sub("[--retries <1-5>]", "--retries 3")
        .sub("[--on-timeout pass|block]", "--on-timeout pass")
        .sub("[--feedback codex|antigravity=on|off]", "--feedback codex=on")
        .sub("[--warm on|off]", "--warm on")
        .parse_only("only the user turns the gate on"),
        ex(
            GENERAL,
            "checks gate pause|resume --session <id> [--json] [--socket <path>]",
        )
        .sub("pause|resume", "pause")
        .sub("<id>", "s1")
        .parse_only("only the user pauses the gate"),
        ex(GENERAL, "checks lessons [<path>] [--json] [--socket <path>]")
            .sub("[<path>]", "")
            .parse_only("it scans the project folder"),
        ex(
            GENERAL,
            "checks lesson off|on <id> [<path>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("off|on", "off")
        .sub("<id>", "rust.rustfmt")
        .sub("[<path>]", "")
        .sub("[--reason <text>]", "--reason later")
        .parse_only("it asks the user to turn a lesson off"),
        ex(
            GENERAL,
            "checks mistakes [list] [<path>] [--fingerprint <fp>] [--source <source>] [--json] [--socket <path>]",
        )
        .sub("[list]", "list")
        .sub("[<path>]", "")
        .sub("[--fingerprint <fp>]", "")
        .sub("[--source <source>]", "--source correction")
        .parse_only("it reads the ledger's data folder"),
        ex(GENERAL, "checks corrections [<path>] [--json] [--socket <path>]")
            .sub("[<path>]", "")
            .parse_only("it reads the corrections setting's data folder"),
        ex(
            GENERAL,
            "checks corrections on|off <path> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("on|off <path>", "on {work}")
        .sub("[--reason <text>]", "--reason repeats")
        .parse_only("it asks the user to count chat corrections"),
        ex(
            GENERAL,
            "checks mistakes propose <fp> [<path>] [--json] [--socket <path>]",
        )
        .sub("<fp>", "clippy:needless_borrow")
        .sub("[<path>]", "")
        .parse_only("it raises an Inbox card"),
        ex(
            GENERAL,
            "checks mistakes record [<path>] --source gate|ci|review|guard [--session <id>] [--tool <t> --code <c>] [--test <name>] [--job <job> [--step <step>]] [--guard-rule <id>] [--category <c> [--rule <id>]] [--line <text>] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("gate|ci|review|guard", "review")
        .sub("[--session <id>]", "--session s1")
        .sub("[--tool <t> --code <c>]", "")
        .sub("[--test <name>]", "")
        .sub("[--job <job> [--step <step>]]", "")
        .sub("[--guard-rule <id>]", "")
        .sub("[--category <c> [--rule <id>]]", "--category style")
        .sub("[--line <text>]", "")
        .parse_only("it writes the ledger"),
        ex(
            GENERAL,
            "checks mistakes write|not-now|never|ruled <fp> [<path>] [--tool <t>] [--rule <id>] [--json] [--socket <path>]",
        )
        .sub("write|not-now|never|ruled", "never")
        .sub("<fp>", "clippy:needless_borrow")
        .sub("[<path>]", "")
        .sub("[--rule <id>]", "")
        .parse_only("only the user answers the card"),
        ex(GENERAL, "checks evals [<path>] [--json] [--socket <path>]")
            .sub("[<path>]", "")
            .parse_only("it reads the evals' data folder"),
        ex(
            GENERAL,
            "checks eval [run] <id> [<path>] [--trials <5-20>] [--json] [--socket <path>]",
        )
        .sub("[run]", "run")
        .sub("<id>", "no-comments")
        .sub("[<path>]", "")
        .sub("[--trials <5-20>]", "--trials 5")
        .parse_only("it raises an Inbox card and spends tokens"),
        ex(GENERAL, "checks eval show <run> [--json] [--socket <path>]")
            .sub("<run>", "ev_0123456789ab")
            .parse_only("it reads the evals' data folder"),
        ex(GENERAL, "checks eval stop <run> [--json] [--socket <path>]")
            .sub("<run>", "ev_0123456789ab")
            .parse_only("it stops a running eval"),
        ex(GENERAL, "checks upgrades [<path>] [--json] [--socket <path>]")
            .sub("[<path>]", "")
            .parse_only("it scans the project folder"),
        ex(
            GENERAL,
            "checks upgrade <job> [<path>] [--json] [--socket <path>]",
        )
        .sub("<job>", "rust.cargo-deny")
        .sub("[<path>]", "")
        .parse_only("it raises an Inbox card"),
        ex(
            GENERAL,
            "checks upgrade start|not-now|open <job> [<path>] [--tool codex|agy|claude] [--json] [--socket <path>]",
        )
        .sub("start|not-now|open", "not-now")
        .sub("<job>", "rust.cargo-deny")
        .sub("[<path>]", "")
        .sub("[--tool codex|agy|claude]", "")
        .parse_only("only the user starts a builder"),
        ex(
            GENERAL,
            "checks upgrade pr <job> [<path>] [--json] [--socket <path>]",
        )
        .sub("<job>", "rust.cargo-deny")
        .sub("[<path>]", "")
        .parse_only("it raises an Inbox card"),
        ex(
            GENERAL,
            "checks request-approval [<path>] --set <name> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("<name>", "fast")
        .sub("[--reason <text>]", "--reason gate")
        .parse_only("it asks the user to approve the set"),
        ex(
            GENERAL,
            "checks setup [<path>] [--file <checks.json>] [--retries <1-5>] [--warm on|off] [--parts <ids>] [--no-jobs] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("[--file <checks.json>]", "")
        .sub("<text>", "gate")
        .parse_only("it asks the user to set up checks"),
        ex(
            GENERAL,
            "checks setup undo [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("<text>", "unwanted")
        .parse_only("it asks the user to undo a checks setup"),
        ex(GENERAL, "checks offers [<path>] [--json] [--socket <path>]").sub("[<path>]", ""),
        ex(GENERAL, "checks features [<path>] [--json] [--socket <path>]").sub("[<path>]", ""),
        ex(
            GENERAL,
            "checks features draft [<path>] [--json] [--socket <path>]",
        )
        .sub("[<path>]", ""),
        ex(
            GENERAL,
            "checks features propose [<path>] [--file <features.json>] [--expect <sha256>|none] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("[--file <features.json>]", "")
        .sub("[--expect <sha256>|none]", "--expect none")
        .sub("[--reason <text>]", "--reason walkthroughs")
        .parse_only("it asks the user to write the walkthrough map"),
        ex(
            GENERAL,
            "checks gate request-off [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("<text>", "slow")
        .parse_only("it asks the user to turn the gate off"),
        ex(
            GENERAL,
            "checks gate set [<path>] [--retries <1-5>] [--on-timeout pass|block] [--feedback codex|antigravity=on|off] [--warm on|off] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("[--retries <1-5>]", "--retries 4")
        .sub("[--on-timeout pass|block]", "--on-timeout block")
        .sub("[--feedback codex|antigravity=on|off]", "--feedback codex=on")
        .sub("[--warm on|off]", "--warm on")
        .sub("<text>", "strict")
        .parse_only("it changes the gate or asks the user to"),
        ex(
            GENERAL,
            "checks gate request-pause|request-resume [<path>] [--session <id>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("request-pause|request-resume", "request-pause")
        .sub("[<path>]", "")
        .sub("[--session <id>]", "--session s1")
        .sub("[--reason <text>]", "--reason flaky")
        .parse_only("it asks the user to pause the gate"),
        ex(
            GENERAL,
            "file edit-request <path> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("<path>", "/tmp/notchling-fixture/notes.txt")
        .sub("<text>", "fix")
        .parse_only("it asks the user to edit the file"),
    ]
}
