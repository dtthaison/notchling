use super::GENERAL;
use super::{ex, Example};

const KEEPS: &str = "it keeps a record the release path reads";
const NEEDS_SWITCH: &str = "it needs the release switch and a release folder";

pub(crate) fn release_rows() -> Vec<Example> {
    vec![
        ex(
            GENERAL,
            "release smoke record --version <X.Y.Z> --result <pass|fail> --machine <name> [--build <beta|main>] [--beta <N>] [--job <id>] [--project <owner/repo>] [--json] [--socket <path>]",
        )
        .sub("<X.Y.Z>", "2.1.0")
        .sub("<pass|fail>", "pass")
        .sub("<name>", "m1")
        .sub("[--build <beta|main>]", "--build beta")
        .sub("[--beta <N>]", "--beta 2")
        .sub("[--job <id>]", "--job j-1")
        .sub("[--project <owner/repo>]", "--project octo/hello")
        .parse_only(KEEPS),
        ex(
            GENERAL,
            "release smoke status [--version <X.Y.Z>] [--beta <N>] [--json] [--socket <path>]",
        )
        .sub("[--version <X.Y.Z>]", "--version 2.1.0")
        .sub("[--beta <N>]", "--beta 2")
        .parse_only(KEEPS),
        ex(
            GENERAL,
            "release smoke run --version <X.Y.Z> --project <owner/repo> [--beta <N>] [--machine <name>] [--json] [--socket <path>]",
        )
        .sub("<X.Y.Z>", "2.1.0")
        .sub("<owner/repo>", "octo/hello")
        .sub("[--beta <N>]", "--beta 2")
        .sub("[--machine <name>]", "--machine m1")
        .parse_only("it sends a job to a machine"),
        ex(
            GENERAL,
            "release cut --version <X.Y.Z> --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("<X.Y.Z>", "2.1.0")
        .sub("<owner/repo>", "octo/hello")
        .parse_only(NEEDS_SWITCH),
        ex(
            GENERAL,
            "release promote --version <X.Y.Z> --beta <N> --project <owner/repo> [--json] [--socket <path>]",
        )
        .sub("<X.Y.Z>", "2.1.0")
        .sub("<N>", "2")
        .sub("<owner/repo>", "octo/hello")
        .parse_only(NEEDS_SWITCH),
        ex(GENERAL, "release switch on [--json] [--socket <path>]")
            .parse_only("only the user turns the switch on"),
        ex(GENERAL, "release switch off [--json] [--socket <path>]")
            .parse_only("it only turns the release switch off"),
    ]
}
