use super::GENERAL;
use super::{ex, Example};

pub(crate) fn github_rows() -> Vec<Example> {
    vec![
        ex(
            GENERAL,
            "github app [--org <organization>] [--json] [--socket <path>]",
        )
        .sub("[--org <organization>]", ""),
        ex(
            GENERAL,
            "github app check [--org <organization>] [--json] [--socket <path>]",
        )
        .sub("[--org <organization>]", "")
        .parse_only("it signs in as the organization's GitHub App"),
        ex(
            GENERAL,
            "github permissions [<owner/repo>] [--org <organization>] [--json] [--socket <path>]",
        )
        .sub("[<owner/repo>]", "")
        .sub("[--org <organization>]", ""),
        ex(
            GENERAL,
            "github permission <owner/repo> <issues|comment|push|pr|merge|release> on|off [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("<owner/repo>", "o/r")
        .sub("<issues|comment|push|pr|merge|release>", "pr")
        .sub("on|off", "off")
        .acting("because a check failed")
        .parse_only("it turns a permission off or asks the user on an Inbox card"),
        ex(
            GENERAL,
            "perf check [--results <file>] [--budgets <file>] [--json] [--socket <path>]",
        )
        .sub("[--results <file>]", "")
        .sub("[--budgets <file>]", "")
        .parse_only("it reads the perf results this Mac kept"),
        ex(
            GENERAL,
            "github repos [--org <organization>] [--limit <n>] [--cursor <n>] [--json] [--socket <path>]",
        )
        .sub("[--org <organization>]", "")
        .sub("[--limit <n>]", "")
        .sub("[--cursor <n>]", "")
        .parse_only("it reads GitHub for the repositories the App can reach"),
        ex(
            GENERAL,
            "github grants [--org <organization>] [--limit <n>] [--cursor <n>] [--json] [--socket <path>]",
        )
        .sub("[--org <organization>]", "")
        .sub("[--limit <n>]", "")
        .sub("[--cursor <n>]", ""),
        ex(
            GENERAL,
            "github enable <owner/repo> --bot reviewer|verifier [--off] [--wait] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("<owner/repo>", "o/r")
        .sub("reviewer|verifier", "reviewer")
        .sub("[--off]", "")
        .sub("[--wait]", "")
        .sub("[--dry-run]", "")
        .parse_only("it asks the user on an Inbox card"),
        ex(
            GENERAL,
            "github poll [--project <project>] [--json] [--socket <path>]",
        )
        .sub("[--project <project>]", "")
        .parse_only("it reads GitHub for every watched repository"),
        ex(
            GENERAL,
            "github app request create|link|forget [--org <organization>] [--features <list>] [--vault-key keep|remove] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--json]",
        )
        .parse_only("it asks the user on an Inbox card"),
    ]
}
