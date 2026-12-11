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
            "github permissions [--org <organization>] [--json] [--socket <path>]",
        )
        .sub("[--org <organization>]", ""),
        ex(
            GENERAL,
            "github app request create|link|forget [--org <organization>] [--features <list>] [--vault-key keep|remove] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--json]",
        )
        .parse_only("it asks the user on an Inbox card"),
    ]
}
