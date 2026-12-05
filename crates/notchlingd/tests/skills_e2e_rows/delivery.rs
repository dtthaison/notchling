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
    ]
}
