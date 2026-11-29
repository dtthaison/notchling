use super::GENERAL;
use super::{ex, Example, Setup};

const APPS: &str = "it is the app's op, an agent gets forbidden";
const STATE: &str = "it needs an installed bot and a work item";

pub(crate) fn bots_rows() -> Vec<Example> {
    vec![
        ex(GENERAL, "bot list [--project <project>] [--json] [--socket <path>]")
            .sub("[--project <project>]", ""),
        ex(GENERAL, "bot show <bot> --project <project> [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "bot triggers <bot> --project <project> [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "bot runs [<bot>] [--project <project>] [--limit <n>] [--json] [--socket <path>]")
            .sub("[<bot>]", "")
            .sub("[--project <project>]", "")
            .sub("[--limit <n>]", "--limit 5"),
        ex(GENERAL, "bot reviews <project> [--limit <n>] [--json] [--socket <path>]")
            .sub("<project>", "p")
            .sub("[--limit <n>]", "--limit 5"),
        ex(GENERAL, "bot templates [--json] [--socket <path>]"),
        ex(GENERAL, "bot stop --project <project> [--json]")
            .sub("<project>", "p")
            .setup(Setup::SwitchOn("bots")),
        ex(GENERAL, "bot stop all [--json] [--socket <path>]").setup(Setup::SwitchOn("bots")),
        ex(GENERAL, "bot propose <template> --project <project> [--only <bot,bot>] [--schedule <cron>] [--purpose <text>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]")
            .sub("<template>", "review-only")
            .sub("<project>", "p")
            .sub("[--only <bot,bot>]", "")
            .sub("[--schedule <cron>]", "")
            .sub("[--purpose <text>]", "--purpose 'watch the pull requests'")
            .acting("--reason 'set up the reviewer'")
            .setup(Setup::SwitchOn("bots")),
        ex(GENERAL, "bot trigger add <bot> --project <project> --recipe <name> [--cron <expr>] [--tz <zone>] [--at <ms>] [--event <name>] [--share <n>] [--json]")
            .parse_only(APPS),
        ex(GENERAL, "bot trigger remove <id> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "bot level <active|review_only|watch|off> --project <project> [--bot <bot>] [--json] [--socket <path>]")
            .parse_only(APPS),
        ex(GENERAL, "work list [--project <project>] [--state <state>] [--json] [--socket <path>]")
            .sub("[--project <project>]", "")
            .sub("[--state <state>]", ""),
        ex(GENERAL, "work show <id> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "work propose --project <project> --title <text> --kind <kind> --dedupe <key> [--parent <id>] [--why <text>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "work task add <id> <title> [--json]").parse_only(STATE),
        ex(GENERAL, "work task update <id> <task> [--status <status>] [--title <text>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "work note <id> <text> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "work report <id> pass|issues|blocked [--summary <text>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "work approve <id> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work reject <id> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work park <id> [--until <ms>] [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work stop <id> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work retry <id> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work priority <id> high|normal|low [--json] [--socket <path>]")
            .parse_only(APPS),
        ex(GENERAL, "work steer <id> <text> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "project list [--json] [--socket <path>]"),
        ex(GENERAL, "project show <project> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "project set <project> [--priority high|normal|low] [--level <level>] [--paused true|false] [--repo owner/name] [--root <path>] [--json] [--socket <path>]")
            .parse_only(APPS),
    ]
}
