use super::GENERAL;
use super::{ex, Example};

pub(crate) fn bridge_rows() -> Vec<Example> {
    vec![
        ex(GENERAL, "bridge status [--json] [--socket <path>]").run("bridge status --json"),
        ex(GENERAL, "bridge devices [--json] [--socket <path>]").run("bridge devices --json"),
        ex(GENERAL, "bridge tunnel [--json] [--socket <path>]").run("bridge tunnel --json"),
    ]
}
