use super::GENERAL;
use super::{ex, Example};

const READS: &str = "it reads GitHub";

pub(crate) fn delivery_rows() -> Vec<Example> {
    vec![
        ex(
            GENERAL,
            "delivery metrics [--project <owner/repo>] [--days <n>] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", "--project octo/hello")
        .sub("[--days <n>]", "--days 7")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery status [--project <owner/repo>] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", ""),
        ex(
            GENERAL,
            "delivery config get [<key>] --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("[<key>]", "size.t0Lines")
        .sub("<owner/repo>", "octo/hello")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery config set <key> <value> --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("<key>", "size.t0Lines")
        .sub("<value>", "250")
        .sub("<owner/repo>", "octo/hello")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery config preview <key> <value> [<key> <value>]... --project <owner/repo> [--count <n>] [--json] [--socket <path>]",
        )
        .sub("<key> <value> [<key> <value>]...", "size.t0Lines 250")
        .sub("[--count <n>]", "--count 10")
        .sub("<owner/repo>", "octo/hello")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery config propose <key> <value> [<key> <value>]... --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("<key> <value> [<key> <value>]...", "size.t0Lines 250")
        .sub("<owner/repo>", "octo/hello")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery budget <owner/repo> [--json] [--socket <path>]",
        )
        .sub("<owner/repo>", "octo/hello")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery budget set <owner/repo> [--daily-tokens <n>] [--weekly-tokens <n>] [--daily-dollars <n>] [--weekly-dollars <n>] [--json] [--socket <path>]",
        )
        .sub("<owner/repo>", "octo/hello")
        .sub("[--daily-tokens <n>]", "--daily-tokens 2000000")
        .sub("[--weekly-tokens <n>]", "")
        .sub("[--daily-dollars <n>]", "")
        .sub("[--weekly-dollars <n>]", "")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery quarantine list --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("<owner/repo>", "octo/hello")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery quarantine remove <test> --project <owner/repo> --reason <text> [--json] [--socket <path>]",
        )
        .sub("<test>", "rust-test")
        .sub("<owner/repo>", "octo/hello")
        .sub("<text>", "fixed")
        .parse_only(READS),
        ex(
            GENERAL,
            "delivery train status [--project <owner/repo>] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", ""),
        ex(
            GENERAL,
            "delivery gate status [--project <owner/repo>] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", ""),
        ex(
            GENERAL,
            "delivery shadow [--project <owner/repo>] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", ""),
        ex(GENERAL, "delivery merge status --project <owner/repo> [--json] [--socket <path>]")
            .sub("<owner/repo>", "octo/hello")
            .parse_only(READS),
        ex(
            GENERAL,
            "delivery merge ask --project <owner/repo> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("<text>", "ready after a week of shadow")
        .sub("<owner/repo>", "octo/hello")
        .parse_only("it asks the user to turn the merge switch on"),
        ex(GENERAL, "delivery merge off --project <owner/repo> [--json] [--socket <path>]")
            .sub("<owner/repo>", "octo/hello")
            .parse_only("it needs one of your projects"),
        ex(
            GENERAL,
            "delivery train run [--project <owner/repo>] [--off] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", "--project octo/hello")
        .sub("[--off]", "--off")
        .parse_only("it turns the train on or off"),
        ex(
            GENERAL,
            "delivery train hold [<pr>] --project <owner/repo> --reason <text> [--json] [--socket <path>]",
        )
        .sub("[<pr>]", "12")
        .sub("<owner/repo>", "octo/hello")
        .sub("<text>", "checking")
        .parse_only("it writes the train's kept state"),
        ex(
            GENERAL,
            "delivery train resume [<pr>] --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("[<pr>]", "12")
        .sub("<owner/repo>", "octo/hello")
        .parse_only("it writes the train's kept state"),
        ex(
            GENERAL,
            "delivery train ask --reason <text> [--project <owner/repo>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        )
        .sub("<text>", "approved and green")
        .sub("[--project <owner/repo>]", "--project octo/hello")
        .parse_only("it asks the user to turn the train on"),
        ex(
            GENERAL,
            "delivery train log [--project <owner/repo>] [--limit <n>] [--json] [--socket <path>]",
        )
        .sub("[--project <owner/repo>]", "")
        .sub("[--limit <n>]", "--limit 5"),
        ex(
            GENERAL,
            "delivery autonomy revert <pr> --project <owner/repo> [--dry-run] [--json] [--socket <path>]",
        )
        .sub("<pr>", "12")
        .sub("<owner/repo>", "octo/hello")
        .parse_only("it lowers the kept Autonomy level"),
    ]
}
