use super::GENERAL;
use super::{ex, Example};

pub(crate) fn checks_rows() -> Vec<Example> {
    vec![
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
            "checks request-approval [<path>] --set <name> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("[<path>]", "")
        .sub("<name>", "fast")
        .sub("[--reason <text>]", "--reason gate")
        .parse_only("it asks the user to approve the set"),
    ]
}
