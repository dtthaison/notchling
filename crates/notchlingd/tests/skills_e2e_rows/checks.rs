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
    ]
}
