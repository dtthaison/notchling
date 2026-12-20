use super::GENERAL;
use super::{ex, Example, Setup};

const APPS: &str = "it is the app's op, an agent gets forbidden";
const NODES: &str = "it needs a machine of the cluster";
const STATE: &str = "it needs an installed bot and a work item";
const BROKEN: &str = "it needs a bot record that cannot load";
const SKILL: &str = "it needs a skill on the bot, which only the owner's card adds";
const EPISODE: &str = "it needs an episode, which only an ended conversation makes";
const CHAT: &str = "it needs a conversation with the bot, which only a turn starts";
const MEDIA: &str = "it needs a media item, which only the owner or a bot run adds";
const ACTION_FILE: &str = "it needs a payload file that a bot run writes";
const CLUSTER: &str = "it needs a cluster machine of the organization that is marked to run models";
const GRANT: &str = "it needs a standing grant, which only the owner gives on a card";
const REPO: &str = "it reads the project's .notchling/delivery.json on GitHub";
fn personal(row: Example) -> Example {
    row.sub("<bot>", "assistant")
        .sub("[--org <organization>]", "")
        .setup(Setup::PersonalBot)
}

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
        personal(ex(GENERAL, "bot stop <bot> [--org <organization>] [--json]")),
        ex(GENERAL, "bot personal [--json] [--socket <path>]"),
        personal(ex(GENERAL, "bot say <bot> <text> [--no-wait] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<text>", "hello")
            .sub("[--no-wait]", "--no-wait")
            .setup(Setup::SwitchOn("bots"))
            .setup(Setup::Deny),
        personal(ex(GENERAL, "bot turns <bot> [--limit <n>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--limit <n>]", "--limit 5"),
        personal(ex(GENERAL, "bot new-chat <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot pause <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot soul <bot> [--version <n>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--version <n>]", "--version 1"),
        personal(ex(GENERAL, "bot soul history <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot memory <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot memory propose <bot> <fact> [--core user|memory] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<fact>", "'likes green tea'")
            .sub("[--core user|memory]", "--core user")
            .setup(Setup::SwitchOn("bots"))
            .setup(Setup::Deny),
        personal(ex(GENERAL, "bot journal <bot> [--day <YYYY-MM-DD>] [--run <id>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--day <YYYY-MM-DD>]", "--day 2026-12-09")
            .sub("[--run <id>]", ""),
        personal(ex(GENERAL, "bot digest <bot> [--day <YYYY-MM-DD>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--day <YYYY-MM-DD>]", "--day 2026-12-09"),
        personal(ex(GENERAL, "bot routines <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot routine on|off <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("on|off", "off")
            .sub("<id>", "morning-brief")
            .parse_only("it needs a routine in the bot's bot.toml, which only the owner adds"),
        personal(ex(GENERAL, "bot reminders <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot remind <bot> <text> --at <ms> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<text>", "'call the bank'")
            .sub("<ms>", "4102444800000")
            .parse_only("it needs a time less than a year from now"),
        personal(ex(GENERAL, "bot reminder cancel <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "r1")
            .parse_only("it needs a pending reminder"),
        personal(ex(GENERAL, "bot memory episodes <bot> [--since <ms>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--since <ms>]", ""),
        personal(ex(GENERAL, "bot memory episode <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "chat-t1")
            .parse_only(EPISODE),
        personal(ex(GENERAL, "bot memory forget-episode <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "chat-t1")
            .parse_only(EPISODE),
        personal(ex(GENERAL, "bot memory search <bot> <query> [--since <ms>] [--run <id>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<query>", "dentist")
            .sub("[--since <ms>]", "")
            .sub("[--run <id>]", ""),
        personal(ex(GENERAL, "bot memory rebuild <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot memory forget <bot> [--about <text>] [--all] [--dry-run] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--about <text>]", "--about dentist")
            .sub("[--all]", "")
            .sub("[--dry-run]", "--dry-run"),
        personal(ex(GENERAL, "bot memory notes <bot> [--chat <id>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--chat <id>]", "")
            .parse_only(CHAT),
        personal(ex(GENERAL, "bot memory notes set <bot> <text> [--chat <id>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<text>", "'trains, not planes'")
            .sub("[--chat <id>]", "")
            .parse_only(CHAT),
        personal(ex(GENERAL, "bot media <bot> [--kind image|audio|video|file] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--kind image|audio|video|file]", "--kind image"),
        personal(ex(GENERAL, "bot media show <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "m1")
            .parse_only(MEDIA),
        personal(ex(GENERAL, "bot media get <bot> <id> [--offset <n>] [--length <n>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "m1")
            .sub("[--offset <n>]", "--offset 0")
            .sub("[--length <n>]", "")
            .parse_only(MEDIA),
        personal(ex(GENERAL, "bot media thumb <bot> <id> [--size 256|1024] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "m1")
            .sub("[--size 256|1024]", "--size 256")
            .parse_only(MEDIA),
        personal(ex(GENERAL, "bot machine <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot pin|unpin <bot> [<machine>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("pin|unpin", "pin")
            .sub("[<machine>]", "m1")
            .parse_only(CLUSTER),
        personal(ex(GENERAL, "bot media pin|unpin <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("pin|unpin", "pin")
            .sub("<id>", "m1")
            .parse_only(MEDIA),
        personal(ex(GENERAL, "bot media remove <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "m1")
            .parse_only(MEDIA),
        personal(ex(GENERAL, "bot generators <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot actions <bot> [--pending] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--pending]", "--pending"),
        personal(ex(GENERAL, "bot action propose <bot> --run <id> --tool <name> --class <class> --target <text> --payload-file <file> [--plan <text>] [--chat <id>] [--tainted] [--private] [--org <organization>] [--json] [--socket <path>]"))
            .sub("[--plan <text>]", "")
            .sub("[--chat <id>]", "")
            .sub("<id>", "r1")
            .sub("<name>", "gmail.send")
            .sub("<class>", "send")
            .sub("<text>", "ann@example.com")
            .sub("<file>", "mail.json")
            .sub("[--tainted]", "")
            .sub("[--private]", "")
            .parse_only(ACTION_FILE),
        personal(ex(GENERAL, "bot action revoke <bot> <grant> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<grant>", "g1")
            .parse_only(GRANT),
        personal(ex(GENERAL, "bot media add <bot> --file <path> [--caption <text>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<path>", "photo.png")
            .sub("[--caption <text>]", "")
            .parse_only("only the owner adds a file, from Chat or the phone"),
        personal(ex(GENERAL, "bot pages <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot page make <bot> --title <text> [--body-file <file>] [--media <id,id>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<text>", "Trip")
            .sub("[--body-file <file>]", "")
            .sub("[--media <id,id>]", "--media m1")
            .parse_only(MEDIA),
        personal(ex(GENERAL, "bot page remove <bot> <id> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<id>", "p1")
            .parse_only("it needs a page, which only a bot run or the owner makes"),
        personal(ex(GENERAL, "bot soul propose <bot> --file <SOUL.md> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<SOUL.md>", "SOUL.md")
            .parse_only("it needs a changed SOUL.md file beside the agent"),
        personal(ex(GENERAL, "bot soul revert <bot> --to <n> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<n>", "1")
            .parse_only("it needs a second soul version, which only the owner's card makes"),
        ex(GENERAL, "bot personal install [--org <organization>] [--json] [--socket <path>]")
            .sub("[--org <organization>]", "")
            .parse_only("it needs a Mac where the Assistant is not set up yet and an agent of the Personal organization"),
        personal(ex(GENERAL, "bot skills <bot> [--org <organization>] [--json] [--socket <path>]")),
        personal(ex(GENERAL, "bot skill show <bot> <name> [--file <references/x.md>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<name>", "brief")
            .sub("[--file <references/x.md>]", "")
            .parse_only(SKILL),
        personal(ex(GENERAL, "bot skill preview <bot> --from <folder>|builtin:<name> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<folder>|builtin:<name>", "builtin:brief")
            .setup(Setup::SwitchOn("bots")),
        personal(ex(GENERAL, "bot skill add <bot> --from <folder>|builtin:<name> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<folder>|builtin:<name>", "builtin:brief")
            .setup(Setup::SwitchOn("bots"))
            .setup(Setup::Deny),
        personal(ex(GENERAL, "bot skill remove <bot> <name> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<name>", "brief")
            .parse_only(SKILL),
        personal(ex(GENERAL, "bot skill off <bot> <name> [--org <organization>] [--json] [--socket <path>]"))
            .sub("<name>", "brief")
            .parse_only(SKILL),
        ex(GENERAL, "bot remove <bot> [--org <organization>] [--json] [--socket <path>]")
            .sub("<bot>", "assistant")
            .sub("[--org <organization>]", "")
            .parse_only(BROKEN),
        ex(GENERAL, "bot propose <template> --project <project> [--only <bot,bot>] [--schedule <cron>] [--purpose <text>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]")
            .sub("<template>", "review-only")
            .sub("<project>", "p")
            .sub("[--only <bot,bot>]", "")
            .sub("[--schedule <cron>]", "")
            .sub("[--purpose <text>]", "--purpose 'watch the pull requests'")
            .acting("--reason 'set up the reviewer'")
            .setup(Setup::SwitchOn("bots")),
        ex(GENERAL, "bot trigger add <bot> --project <project> --recipe <name> [--cron <expr>] [--tz <zone>] [--at <ms>] [--event <name>] [--share <n>]")
            .parse_only(APPS),
        ex(GENERAL, "bot trigger on|off|remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]")
            .sub("on|off|remove", "remove")
            .parse_only(APPS),
        ex(GENERAL, "bot level <active|review_only|watch|off> --project <project> [--bot <bot>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]")
            .parse_only(APPS),
        ex(GENERAL, "bot checks <item> [--json] [--socket <path>]")
            .sub("<item>", "item-1"),
        ex(GENERAL, "bot cost [--project <project>] [--merged] [--since <date>] [--json] [--socket <path>]")
            .sub("[--project <project>]", "")
            .sub("[--merged]", "--merged")
            .sub("[--since <date>]", "--since 2026-01-01"),
        ex(GENERAL, "bot grant <bot> --project <p> [--publish <actions>] [--no-checks] [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("<bot>", "builder")
            .sub("<p>", "p")
            .sub("[--publish <actions>]", "")
            .sub("[--no-checks]", "--no-checks")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "--dry-run")
            .parse_only(APPS),
        ex(GENERAL, "bot mark <node> <kind> on|off [--at-once <n>] [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("<node>", "m1")
            .sub("<kind>", "checks")
            .sub("on|off", "on")
            .sub("[--at-once <n>]", "--at-once 1")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "--dry-run")
            .parse_only(NODES),
        ex(GENERAL, "bot marks [--json] [--socket <path>]"),
        ex(GENERAL, "bot probe checks --node <name> [--json] [--socket <path>]")
            .sub("<name>", "m1")
            .parse_only(APPS),
        ex(GENERAL, "bot probe publish --issue <n> [--project <p>] [--live] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]")
            .sub("<n>", "1")
            .sub("[--project <p>]", "")
            .sub("[--live]", "")
            .parse_only(APPS),
        ex(GENERAL, "bot publishes [--item <id>] [--project <p>] [--limit <n>] [--before <cursor>] [--json] [--socket <path>]")
            .sub("[--item <id>]", "--item item-1")
            .sub("[--project <p>]", "")
            .sub("[--limit <n>]", "")
            .sub("[--before <cursor>]", ""),
        ex(GENERAL, "bot pr ready <number> [--project <p>] [--json] [--socket <path>]")
            .sub("<number>", "1")
            .sub("[--project <p>]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it reads the project's open pull requests on GitHub"),
        ex(GENERAL, "bot verify <issue> [--project <p>] [--json] [--socket <path>]")
            .sub("<issue>", "1")
            .sub("[--project <p>]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it reads the project's open issues on GitHub"),
        ex(GENERAL, "bot verify settings [--project <p>] [--post auto|ask|off] [--reproduce-on mac|<machine>] [--auto-queue on|off] [--cap <kind>=<n>]... [--trusted <login,login>] [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("[--project <p>]", "")
            .sub("[--post auto|ask|off]", "--post off")
            .sub("[--reproduce-on mac|<machine>]", "")
            .sub("[--auto-queue on|off]", "")
            .sub("[--cap <kind>=<n>]...", "")
            .sub("[--trusted <login,login>]", "")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it needs a project with a GitHub repository"),
        ex(GENERAL, "bot review <pr> --project <p> [--json] [--socket <path>]")
            .sub("<pr>", "1")
            .sub("<p>", "p")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it needs a project with a GitHub repository and an installed Reviewer"),
        ex(GENERAL, "bot review settings --project <p> [--every <min>] [--post on|off] [--rules-file <path>] [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("<p>", "p")
            .sub("[--every <min>]", "--every 30")
            .sub("[--post on|off]", "--post off")
            .sub("[--rules-file <path>]", "")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it needs a project with a GitHub repository"),
        ex(GENERAL, "bot verdicts [--project <p>] [--limit <n>] [--json] [--socket <path>]")
            .sub("[--project <p>]", "")
            .sub("[--limit <n>]", "--limit 5"),
        ex(GENERAL, "bot posts [--project <p>] [--kind comment|status|label|review] [--limit <n>] [--json] [--socket <path>]")
            .sub("[--project <p>]", "")
            .sub("[--kind comment|status|label|review]", "--kind comment")
            .sub("[--limit <n>]", "--limit 5"),
        ex(GENERAL, "bot status <issue> [--project <p>] [--json] [--socket <path>]")
            .sub("<issue>", "1")
            .sub("[--project <p>]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it reads the issue's Status on GitHub"),
        ex(GENERAL, "bot work-status [--project <p>] on|off [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("[--project <p>]", "")
            .sub("on|off", "off")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it needs a project with a GitHub repository"),
        ex(GENERAL, "bot verdict send <issue> [--project <p>] [--json] [--socket <path>]")
            .sub("<issue>", "1")
            .sub("[--project <p>]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it needs a project with a GitHub repository and a held verdict"),
        ex(GENERAL, "bot issue open --title <text> --body-file <file> [--small] [--repro <file>] [--project <p>] [--json] [--socket <path>]")
            .sub("<text>", "t")
            .sub("<file>", "/nowhere")
            .sub("[--small]", "")
            .sub("[--repro <file>]", "")
            .sub("[--project <p>]", "")
            .setup(Setup::SwitchOn("bots"))
            .parse_only("it opens an issue through the project's GitHub App"),
        ex(GENERAL, "bot replay <set> [--item <id>] [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("<set>", "smoke")
            .sub("[--item <id>]", "--item item-1")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "--dry-run")
            .setup(Setup::SwitchOn("bots"))
            .parse_only(STATE),
        personal(
            ex(GENERAL, "bot eval [<bot>] [--skill <skill>] [--live] [--json] [--socket <path>]")
                .sub("[<bot>]", "assistant")
                .sub("[--skill <skill>]", "")
                .sub("[--live]", ""),
        ),
        personal(ex(GENERAL, "bot page publish <bot> <page> [--to <folder>] [--org <organization>] [--json] [--socket <path>]"))
            .sub("<page>", "p1")
            .sub("[--to <folder>]", "")
            .parse_only("it needs a page, which only a bot run or the owner makes, and the owner's card"),
        ex(GENERAL, "bot replays [<id>] [--json] [--socket <path>]")
            .sub("[<id>]", ""),
        ex(GENERAL, "bot renew <bot> --project <p> [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("<bot>", "reviewer")
            .sub("<p>", "p")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "--dry-run")
            .parse_only("it needs a bot installed on a project; the fixture has none"),
        ex(GENERAL, "bot shortcut --project <p> on|off [--wait] [--dry-run] [--json] [--socket <path>]")
            .sub("<p>", "p")
            .sub("on|off", "on")
            .sub("[--wait]", "")
            .sub("[--dry-run]", "--dry-run")
            .setup(Setup::SwitchOn("bots")),
        ex(GENERAL, "bot where [--item <id>] [--json] [--socket <path>]")
            .sub("[--item <id>]", "--item item-1"),
        ex(GENERAL, "work list|mine [--project <project>] [--state <state>] [--parent <id>] [--limit <n>] [--before <cursor>] [--json] [--socket <path>]")
            .sub("list|mine", "list")
            .sub("[--project <project>]", "")
            .sub("[--state <state>]", "")
            .sub("[--parent <id>]", "")
            .sub("[--limit <n>]", "--limit 5")
            .sub("[--before <cursor>]", ""),
        ex(GENERAL, "work show <id> [--after <n>] [--limit <n>] [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "work cost <id> [--json] [--socket <path>]")
            .sub("<id>", "item-1")
            .parse_only(STATE),
        ex(GENERAL, "work proof <id> [--json] [--socket <path>]")
            .sub("<id>", "item-1")
            .parse_only(STATE),
        ex(GENERAL, "work propose --project <project> --title <text> --kind bug|feature|docs|chore --key <text> [--why <text>] [--where <path,path>] [--link <type:ref>] [--subject <type:ref>] [--parent <id>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "work task add <id> <title> [--json]").parse_only(STATE),
        ex(GENERAL, "work task update|set <id> <task> [--status <status>] [--title <text>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "work note <id> <text> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "work report <id> pass|issues|blocked [--summary <text>] [--result <path>|-] [--question <text>] [--choices <a,b>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "work approve <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]").parse_only(APPS),
        ex(GENERAL, "work reject <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]").parse_only(APPS),
        ex(GENERAL, "work park <id> [--until <ms>] [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work stop <id> [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "work retry <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]").parse_only(APPS),
        ex(GENERAL, "work priority <id> high|normal|low [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]")
            .parse_only(APPS),
        ex(GENERAL, "work steer|answer <id> <text> --key <text> [--for next|<bot>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--retry-of <id>] [--dry-run] [--json]").parse_only(APPS),
        ex(GENERAL, "work output add <item> <path> --kind <kind> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "work outputs <item> [--kind <kind>[,<kind>]] [--run <run>] [--limit <n>] [--before <id>] [--json] [--socket <path>]")
            .parse_only(STATE),
        ex(GENERAL, "outputs [--project <project>] [--bot <bot>] [--kind <kind>[,<kind>]] [--pinned true|false] [--limit <n>] [--before <id>] [--json] [--socket <path>]")
            .sub("[--project <project>]", "")
            .sub("[--bot <bot>]", "")
            .sub("[--kind <kind>[,<kind>]]", "")
            .sub("[--pinned true|false]", "")
            .sub("[--limit <n>]", "--limit 5")
            .sub("[--before <id>]", ""),
        ex(GENERAL, "output <id> [--save <absolute path>] [--max-bytes <n>] [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "output pin <id> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "output remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]").parse_only(APPS),
        ex(GENERAL, "project list [--json] [--socket <path>]"),
        ex(GENERAL, "project show <project> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "project set <project> [--priority high|normal|low] [--level <level>] [--paused true|false] [--repo owner/name] [--root <path>] [--json] [--socket <path>]")
            .parse_only(APPS),
        ex(GENERAL, "project rules <project> [--json] [--socket <path>]").parse_only(STATE),
        ex(GENERAL, "project rules set <project> <proven|person|grader|doors|corrections|1-5> on|off [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]")
            .sub("<proven|person|grader|doors|corrections|1-5>", "proven")
            .sub("on|off", "on")
            .parse_only(APPS),
        ex(GENERAL, "project autonomy [ask|tiered|full] [--project owner/repo] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]")
            .sub("[ask|tiered|full]", "")
            .sub("[--project owner/repo]", "--project octo/hello")
            .parse_only(REPO),
    ]
}
