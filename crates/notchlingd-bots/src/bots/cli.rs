use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};

pub const USAGE: &str = "Usage: notchling bot list [--project <project>]\n       notchling bot show <bot> --project <project>\n       notchling bot triggers <bot> --project <project>\n       notchling bot runs [<bot>] [--project <project>] [--limit <n>]\n       notchling bot reviews <project> [--limit <n>]\n       notchling bot templates\n       notchling bot stop --project <project> | all | <bot>\n       notchling bot personal\n       notchling bot say <bot> <text> [--no-wait] [--org <organization>]\n       notchling bot turns <bot> [--limit <n>]\n       notchling bot new-chat <bot>\n       notchling bot pause <bot>\n       notchling bot remove <bot>\n       notchling bot soul <bot> [--version <n>]\n       notchling bot soul history <bot>\n       notchling bot soul propose <bot> --file <SOUL.md>\n       notchling bot soul revert <bot> --to <n>\n       notchling bot personal install\n       notchling bot memory <bot>\n       notchling bot memory propose <bot> <fact> [--core user|memory]\n       notchling bot journal <bot> [--day <YYYY-MM-DD>] [--run <id>]\n       notchling bot memory episodes <bot> [--since <ms>]\n       notchling bot memory episode <bot> <id>\n       notchling bot memory forget-episode <bot> <id>\n       notchling bot memory forget <bot> [--about <text>] [--all] [--dry-run]\n       notchling bot routines <bot>\n       notchling bot digest <bot> [--day <YYYY-MM-DD>]\n       notchling bot routine on|off <bot> <id>\n       notchling bot reminders <bot>\n       notchling bot remind <bot> <text> --at <ms>\n       notchling bot reminder cancel <bot> <id>\n       notchling bot secret list [<bot>] [--entry <name>]\n       notchling bot secret share <bot> <entry> --connector notion|gmail [--days <n>] [--machine <m>] [--owner-only]\n       notchling bot secret request <bot> <name> --connector notion|gmail\n       notchling bot secret revoke <bot> [<entry>] [--machine <m>]\n       notchling bot secret uses <entry>\n       notchling bot channel list [<bot>]\n       notchling bot channel add telegram <bot> --token-entry <entry>\n       notchling bot channel pair <bot>\n       notchling bot channel remove <bot>\n       notchling bot media <bot> [--kind image|audio|video|file]\n       notchling bot media show <bot> <id>\n       notchling bot media get <bot> <id> [--offset <n>] [--length <n>]\n       notchling bot media thumb <bot> <id> [--size 256|1024]\n       notchling bot media pin|unpin <bot> <id>\n       notchling bot media remove <bot> <id>\n       notchling bot generators <bot>\n       notchling bot media add <bot> --file <path> [--caption <text>]\n       notchling bot pages <bot>\n       notchling bot page make <bot> --title <text> [--body-file <file>] [--media <id,id>]\n       notchling bot page remove <bot> <id>\n       notchling bot actions <bot> [--pending]\n       notchling bot action propose <bot> --run <id> --tool <name> --class <class> --target <text> --payload-file <file> [--plan <text>] [--chat <id>] [--tainted] [--private]\n       notchling bot action revoke <bot> <grant>\n       notchling bot skills <bot>\n       notchling bot skill show <bot> <name> [--file <references/x.md>]\n       notchling bot skill preview <bot> --from <folder>|builtin:<name>\n       notchling bot skill add <bot> --from <folder>|builtin:<name>\n       notchling bot skill off <bot> <name>\n       notchling bot skill remove <bot> <name>\n       notchling bot propose <template> --project <project> [--only <bot,bot>] [--schedule <cron> [--tz <zone>]] [--purpose <text>]\n       notchling bot install <template> ...   (the same as propose: the user says yes on a card)\n       notchling bot trigger add <bot> --project <project> --recipe <name> (--cron <expr> [--tz <zone>] | --at <ms> | --event <name> | manual) [--share <n>]\n       notchling bot trigger remove <id>\n       notchling bot trigger on|off <id>\n       notchling bot level active|review_only|watch|off --project <project> [--bot <bot>]\n       notchling bot publishes [--item <id>] [--project <p>] [--limit <n>] [--before <cursor>]\n       notchling bot pr ready <number> [--project <p>]\n       notchling bot verify <issue> [--project <p>]\n       notchling bot verify settings [--project <p>] [--post auto|ask|off] [--reproduce-on mac|<machine>] [--auto-queue on|off] [--cap <kind>=<n>]... [--trusted <login,login>]\n       notchling bot review <pr> --project <p>\n       notchling bot review settings --project <p> [--every <min>] [--post on|off] [--rules-file <path>]\n       notchling bot verdicts [--project <p>] [--limit <n>]\n       notchling bot probe publish --issue <n> [--project <p>] [--live]\n       notchling bot checks <item>\n       notchling bot marks\n       notchling bot mark <node> <kind> on|off [--at-once <n>]\n       notchling bot where [--item <id>]\n       notchling bot probe checks --node <name>\n       notchling bot grant <bot> --project <p> [--publish <actions>] [--no-checks]\n       notchling bot shortcut --project <p> on|off\n       notchling bot cost [--project <project>] [--merged] [--since <date>]\n       notchling bot issue open --title <text> --body-file <file> [--small] [--repro <file>] [--project <p>]\n       notchling bot verdict send <issue> [--project <p>]\n       notchling bot posts [--project <p>] [--kind comment|status|label|review] [--limit <n>]\n       notchling bot status <issue> [--project <p>]
       notchling bot work-status [--project <p>] on|off
       notchling bot replay <set> [--item <id>]\n       notchling bot replays [<id>]\n       notchling bot eval [<bot>] [--skill <skill>] [--live]\n       notchling bot page publish <bot> <page> [--to <folder>]\n       mark, grant, shortcut and replay take [--wait] [--dry-run]\n       trigger, level and probe publish take [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run]\n       propose takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run]; every command takes [--json]";

pub const OWN: [&str; 10] = [
    "--project",
    "--limit",
    "--only",
    "--schedule",
    "--purpose",
    "--recipe",
    "--cron",
    "--tz",
    "--at",
    "--event",
];

const OWN_MORE: &[&str] = &[
    "--share",
    "--bot",
    "--item",
    "--issue",
    "--at-once",
    "--node",
    "--publish",
    "--since",
    "--before",
    "--title",
    "--body-file",
    "--repro",
    "--org",
    "--version",
    "--core",
    "--day",
    "--run",
    "--from",
    "--file",
    "--to",
    "--kind",
    "--caption",
    "--media",
    "--offset",
    "--length",
    "--size",
    "--about",
    "--post",
    "--reproduce-on",
    "--auto-queue",
    "--cap",
    "--trusted",
    "--tool",
    "--class",
    "--target",
    "--payload-file",
    "--plan",
    "--chat",
    "--connector",
    "--days",
    "--machine",
    "--entry",
    "--token-entry",
    "--every",
    "--rules-file",
    "--skill",
];
pub(crate) const FLAGS: &[&str] = &[
    "--live",
    "--no-checks",
    "--merged",
    "--small",
    "--all",
    "--pending",
    "--tainted",
    "--private",
    "--owner-only",
];

pub enum Plan {
    Call(&'static str, Value),
    Card(&'static str, Value),
}

pub fn own() -> Vec<&'static str> {
    OWN.iter().chain(OWN_MORE.iter()).copied().collect()
}

fn personal(scanned: &Scanned, bot: &str) -> Value {
    with(json!({"bot": bot}), scanned, "org", "organization")
}

fn skill_from(from: &str) -> String {
    if from.starts_with("builtin:") || std::path::Path::new(from).is_absolute() {
        return from.to_string();
    }
    std::env::current_dir()
        .map(|d| d.join(from).to_string_lossy().into_owned())
        .unwrap_or_else(|_| from.to_string())
}

pub(crate) fn project(scanned: &Scanned) -> Result<&str, String> {
    scanned
        .one("project")
        .ok_or_else(|| format!("Say which project with --project.\n{USAGE}"))
}

fn number(scanned: &Scanned, name: &str) -> Result<Option<i64>, String> {
    match scanned.one(name) {
        Some(text) => text
            .parse::<i64>()
            .map(Some)
            .map_err(|_| format!("--{name} takes a number.\n{USAGE}")),
        None => Ok(None),
    }
}

fn with(mut args: Value, scanned: &Scanned, name: &str, key: &str) -> Value {
    if let Some(v) = scanned.one(name) {
        args[key] = json!(v);
    }
    args
}

fn propose(scanned: &Scanned, template: &str) -> Result<Plan, String> {
    let mut body = json!({"template": template, "project": project(scanned)?,
        "consent": consent_of(scanned)});
    if let Some(only) = scanned.one("only") {
        let list: Vec<&str> = only
            .split(',')
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .collect();
        body["only"] = json!(list);
    }
    if let Some(expr) = scanned.one("schedule") {
        body["schedule"] = json!({"expr": expr, "tz": scanned.one("tz").unwrap_or("UTC")});
    }
    body = with(body, scanned, "purpose", "purpose");
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(Plan::Card(ops::BOTS_PROPOSE, body))
}

fn trigger_add(scanned: &Scanned, bot: &str, manual: bool) -> Result<Plan, String> {
    let recipe = scanned
        .one("recipe")
        .ok_or_else(|| format!("Say the recipe with --recipe.\n{USAGE}"))?;
    let mut args = json!({"bot": bot, "project": project(scanned)?, "recipe": recipe});
    let kinds = [
        scanned.one("cron").is_some(),
        scanned.one("at").is_some(),
        scanned.one("event").is_some(),
        manual,
    ];
    if kinds.iter().filter(|k| **k).count() != 1 {
        return Err(format!(
            "Give exactly one of --cron, --at, --event or the word manual.\n{USAGE}"
        ));
    }
    if let Some(expr) = scanned.one("cron") {
        args["kind"] = json!("cron");
        args["expr"] = json!(expr);
        args = with(args, scanned, "tz", "tz");
    } else if let Some(at) = number(scanned, "at")? {
        args["kind"] = json!("at");
        args["at"] = json!(at);
    } else if let Some(event) = scanned.one("event") {
        args["kind"] = json!("event");
        args["event"] = json!(event);
    } else {
        args["kind"] = json!("manual");
    }
    if let Some(share) = number(scanned, "share")? {
        args["share"] = json!(share);
    }
    Ok(asked(scanned, ops::BOTS_TRIGGER_ADD, args))
}

fn asked(scanned: &Scanned, op: &'static str, body: Value) -> Plan {
    build_card(scanned, op, body)
}

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let planned = routed(scanned)?;
    let (Plan::Call(_, body) | Plan::Card(_, body)) = &planned;
    if scanned.flags.dry_run && body.get("dryRun").and_then(Value::as_bool) != Some(true) {
        return Err(format!("This command has no --dry-run.\n{USAGE}"));
    }
    Ok(planned)
}

fn routed(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let usage = || USAGE.to_string();
    match words.as_slice() {
        ["list"] => Ok(Plan::Call(
            ops::BOTS_LIST,
            with(json!({}), scanned, "project", "project"),
        )),
        ["show", bot] => Ok(Plan::Call(
            ops::BOTS_GET,
            json!({"bot": bot, "project": project(scanned)?}),
        )),
        ["triggers", bot] => Ok(Plan::Call(
            ops::BOTS_TRIGGERS,
            json!({"bot": bot, "project": project(scanned)?}),
        )),
        ["runs"] | ["runs", _] => {
            let mut args = with(json!({}), scanned, "project", "project");
            if let ["runs", bot] = words.as_slice() {
                args["bot"] = json!(bot);
            }
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            Ok(Plan::Call(ops::BOTS_RUNS, args))
        }
        ["reviews", project] => {
            let mut args = json!({"project": project});
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            Ok(Plan::Call(ops::BOTS_REVIEWS, args))
        }
        ["templates"] => Ok(Plan::Call(ops::BOTS_TEMPLATES, json!({}))),
        ["stop", "all"] => Ok(Plan::Call(ops::BOTS_STOP, json!({"all": true}))),
        ["stop", bot] => Ok(Plan::Call(ops::BOTS_PERSONAL_STOP, personal(scanned, bot))),
        ["personal"] => Ok(Plan::Call(ops::BOTS_PERSONAL_LIST, json!({}))),
        ["say", bot, text @ ..] if !text.is_empty() => {
            let mut args = personal(scanned, bot);
            args["text"] = json!(text.join(" "));
            if scanned.flags.wait {
                args["wait"] = json!(true);
            }
            Ok(Plan::Call(ops::BOTS_SAY, args))
        }
        ["turns", bot] => {
            let mut args = personal(scanned, bot);
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            Ok(Plan::Call(ops::BOTS_TURNS, args))
        }
        ["new-chat", bot] => Ok(Plan::Call(ops::BOTS_CHAT_NEW, personal(scanned, bot))),
        ["pause", bot] => Ok(Plan::Call(ops::BOTS_PERSONAL_PAUSE, personal(scanned, bot))),
        ["remove", bot] => Ok(Plan::Call(
            ops::BOTS_PERSONAL_REMOVE,
            personal(scanned, bot),
        )),
        ["memory", bot] => Ok(Plan::Call(ops::BOTS_MEMORY_GET, personal(scanned, bot))),
        ["memory", "propose", bot, text @ ..] if !text.is_empty() => {
            let mut args = with(personal(scanned, bot), scanned, "core", "core");
            args["text"] = json!(text.join(" "));
            Ok(Plan::Call(ops::BOTS_MEMORY_PROPOSE, args))
        }
        ["memory", "episodes", bot] => {
            let mut args = personal(scanned, bot);
            if let Some(since) = number(scanned, "since")? {
                args["since"] = json!(since);
            }
            Ok(Plan::Call(ops::BOTS_MEMORY_EPISODES, args))
        }
        ["memory", "episode", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_MEMORY_EPISODE_GET, args))
        }
        ["memory", "search", bot, text @ ..] if !text.is_empty() => {
            let mut args = with(personal(scanned, bot), scanned, "run", "run");
            args["query"] = json!(text.join(" "));
            if let Some(since) = number(scanned, "since")? {
                args["since"] = json!(since);
            }
            Ok(Plan::Call(ops::BOTS_MEMORY_SEARCH, args))
        }
        ["memory", "rebuild", bot] => {
            Ok(Plan::Call(ops::BOTS_MEMORY_REBUILD, personal(scanned, bot)))
        }
        ["memory", "notes", "set", bot, text @ ..] => {
            let mut args = with(personal(scanned, bot), scanned, "chat", "chat");
            args["text"] = json!(text.join(" "));
            Ok(Plan::Call(ops::BOTS_MEMORY_NOTES_SET, args))
        }
        ["memory", "notes", bot] => Ok(Plan::Call(
            ops::BOTS_MEMORY_NOTES,
            with(personal(scanned, bot), scanned, "chat", "chat"),
        )),
        ["memory", "forget", bot] => {
            let mut args = with(personal(scanned, bot), scanned, "about", "about");
            if scanned.one("all").is_some() {
                args["all"] = json!(true);
            }
            if scanned.flags.dry_run {
                args["dryRun"] = json!(true);
            }
            Ok(Plan::Call(ops::BOTS_MEMORY_FORGET, args))
        }
        ["memory", "forget-episode", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_MEMORY_EPISODE_FORGET, args))
        }
        ["routines", bot] => Ok(Plan::Call(ops::BOTS_ROUTINES, personal(scanned, bot))),
        ["digest", bot] => Ok(Plan::Call(
            ops::BOTS_DIGEST,
            with(personal(scanned, bot), scanned, "day", "day"),
        )),
        ["routine", state @ ("on" | "off"), bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            args["on"] = json!(*state == "on");
            Ok(Plan::Call(ops::BOTS_ROUTINE_SET, args))
        }
        ["reminders", bot] => Ok(Plan::Call(ops::BOTS_REMINDERS, personal(scanned, bot))),
        ["remind", bot, text @ ..] if !text.is_empty() => {
            let at = number(scanned, "at")?.ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["text"] = json!(text.join(" "));
            args["at"] = json!(at);
            Ok(Plan::Call(ops::BOTS_REMINDER_ADD, args))
        }
        ["reminder", "cancel", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_REMINDER_CANCEL, args))
        }
        ["media", bot] => Ok(Plan::Call(
            ops::BOTS_MEDIA_LIST,
            with(personal(scanned, bot), scanned, "kind", "kind"),
        )),
        ["media", "show", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_MEDIA_GET, args))
        }
        ["media", "get", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            args["offset"] = json!(number(scanned, "offset")?.unwrap_or(0));
            args["length"] = json!(number(scanned, "length")?.unwrap_or(262_144));
            Ok(Plan::Call(ops::BOTS_MEDIA_READ, args))
        }
        ["media", "thumb", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            if let Some(size) = number(scanned, "size")? {
                args["size"] = json!(size);
            }
            Ok(Plan::Call(ops::BOTS_MEDIA_THUMB, args))
        }
        ["machine", bot] => Ok(Plan::Call(ops::BOTS_WHERE, personal(scanned, bot))),
        ["pin", bot, node] => {
            let mut args = personal(scanned, bot);
            args["node"] = json!(node);
            Ok(Plan::Call(ops::BOTS_PIN, args))
        }
        ["unpin", bot] => {
            let mut args = personal(scanned, bot);
            args["node"] = Value::Null;
            Ok(Plan::Call(ops::BOTS_PIN, args))
        }
        ["media", state @ ("pin" | "unpin"), bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            args["pinned"] = json!(*state == "pin");
            Ok(Plan::Call(ops::BOTS_MEDIA_PIN, args))
        }
        ["media", "remove", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_MEDIA_REMOVE, args))
        }
        ["generators", bot] => Ok(Plan::Call(ops::BOTS_GENERATORS, personal(scanned, bot))),
        ["actions", bot] => {
            let mut args = personal(scanned, bot);
            if scanned.one("pending").is_some() {
                args["pending"] = json!(true);
            }
            Ok(Plan::Call(ops::BOTS_ACTIONS, args))
        }
        ["action", "propose", bot] => {
            let mut args = personal(scanned, bot);
            for key in ["run", "tool", "class", "target"] {
                args[key] = json!(scanned.one(key).ok_or_else(usage)?);
            }
            args = with(args, scanned, "plan", "plan");
            args = with(args, scanned, "chat", "chat");
            for key in ["tainted", "private"] {
                if scanned.one(key).is_some() {
                    args[key] = json!(true);
                }
            }
            let file = scanned.one("payload-file").ok_or_else(usage)?;
            let text = std::fs::read_to_string(skill_from(file))
                .map_err(|e| format!("--payload-file: {e}"))?;
            let payload: Value =
                serde_json::from_str(&text).map_err(|e| format!("--payload-file: {e}"))?;
            args["payload"] = payload;
            Ok(Plan::Call(ops::BOTS_ACTION_PROPOSE, args))
        }
        ["action", "revoke", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_ACTION_GRANT_REVOKE, args))
        }
        ["media", "add", bot] => {
            let file = scanned.one("file").ok_or_else(usage)?;
            let mut args = with(personal(scanned, bot), scanned, "caption", "caption");
            args["path"] = json!(skill_from(file));
            Ok(Plan::Call(ops::BOTS_MEDIA_PUT, args))
        }
        ["pages", bot] => Ok(Plan::Call(ops::BOTS_PAGES, personal(scanned, bot))),
        ["page", "remove", bot, id] => {
            let mut args = personal(scanned, bot);
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_PAGE_REMOVE, args))
        }
        ["page", "make", bot] => {
            let title = scanned.one("title").ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["title"] = json!(title);
            if let Some(file) = scanned.one("body-file") {
                let body = std::fs::read_to_string(skill_from(file))
                    .map_err(|e| format!("--body-file: {e}"))?;
                args["body"] = json!(body);
            }
            if let Some(ids) = scanned.one("media") {
                let ids: Vec<&str> = ids
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                args["media"] = json!(ids);
            }
            Ok(Plan::Call(ops::BOTS_PAGE_MAKE, args))
        }
        ["journal", bot] => {
            let mut args = with(personal(scanned, bot), scanned, "day", "day");
            args = with(args, scanned, "run", "run");
            Ok(Plan::Call(ops::BOTS_JOURNAL, args))
        }
        ["secret", "list"] => Ok(Plan::Call(
            ops::BOTS_SECRET_LIST,
            with(
                with(json!({}), scanned, "org", "organization"),
                scanned,
                "entry",
                "entry",
            ),
        )),
        ["secret", "list", bot] => Ok(Plan::Call(
            ops::BOTS_SECRET_LIST,
            with(personal(scanned, bot), scanned, "entry", "entry"),
        )),
        ["secret", "uses", entry] => Ok(Plan::Call(ops::VAULT_USES, json!({"entry": entry}))),
        ["secret", "share", bot, entry] => {
            let connector = scanned.one("connector").ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["entry"] = json!(entry);
            args["connector"] = json!(connector);
            if let Some(days) = number(scanned, "days")? {
                args["days"] = json!(days);
            }
            if let Some(machine) = scanned.one("machine") {
                args["machines"] = json!([machine]);
            }
            if scanned.one("owner-only").is_some() {
                args["ownerTurnsOnly"] = json!(true);
            }
            Ok(Plan::Call(ops::BOTS_SECRET_SHARE_REQUEST, args))
        }
        ["secret", "request", bot, name] => {
            let connector = scanned.one("connector").ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["name"] = json!(name);
            args["connector"] = json!(connector);
            Ok(Plan::Call(ops::BOTS_SECRET_REQUEST, args))
        }
        ["channel", "list"] => Ok(Plan::Call(
            ops::BOTS_CHANNELS,
            with(json!({}), scanned, "org", "organization"),
        )),
        ["channel", "list", bot] => Ok(Plan::Call(ops::BOTS_CHANNELS, personal(scanned, bot))),
        ["channel", "add", "telegram", bot] => {
            let entry = scanned.one("token-entry").ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["kind"] = json!("telegram");
            args["entry"] = json!(entry);
            Ok(Plan::Call(ops::BOTS_CHANNEL_REQUEST, args))
        }
        ["channel", "pair", bot] => Ok(Plan::Call(
            ops::BOTS_CHANNEL_PAIR_REQUEST,
            personal(scanned, bot),
        )),
        ["channel", "remove", bot] => {
            Ok(Plan::Call(ops::BOTS_CHANNEL_REMOVE, personal(scanned, bot)))
        }
        ["secret", "revoke", bot] | ["secret", "revoke", bot, _] => {
            let mut args = with(personal(scanned, bot), scanned, "machine", "machine");
            if let ["secret", "revoke", _, entry] = words.as_slice() {
                args["entry"] = json!(entry);
            }
            Ok(Plan::Call(ops::BOTS_SECRET_REVOKE, args))
        }
        ["skills", bot] => Ok(Plan::Call(ops::BOTS_SKILLS, personal(scanned, bot))),
        ["skill", "show", bot, name] => {
            let mut args = with(personal(scanned, bot), scanned, "file", "file");
            args["name"] = json!(name);
            Ok(Plan::Call(ops::BOTS_SKILL_GET, args))
        }
        ["skill", "preview", bot] => {
            let from = scanned.one("from").ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["from"] = json!(skill_from(from));
            Ok(Plan::Call(ops::BOTS_SKILL_PREVIEW, args))
        }
        ["skill", "add", bot] => {
            let from = scanned.one("from").ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["from"] = json!(skill_from(from));
            Ok(Plan::Call(ops::BOTS_SKILL_REQUEST, args))
        }
        ["skill", "remove", bot, name] => {
            let mut args = personal(scanned, bot);
            args["name"] = json!(name);
            Ok(Plan::Call(ops::BOTS_SKILL_REMOVE, args))
        }
        ["skill", "off", bot, name] => {
            let mut args = personal(scanned, bot);
            args["name"] = json!(name);
            Ok(Plan::Call(ops::BOTS_SKILL_OFF, args))
        }
        ["soul", "propose", bot] => {
            let file = scanned.one("file").ok_or_else(usage)?;
            let text = std::fs::read_to_string(file)
                .map_err(|e| format!("Can't read {file}: {e}.\n{USAGE}"))?;
            let mut args = personal(scanned, bot);
            args["text"] = json!(text);
            Ok(Plan::Call(ops::BOTS_SOUL_PROPOSE, args))
        }
        ["soul", "revert", bot] => {
            let to = number(scanned, "to")?.ok_or_else(usage)?;
            let mut args = personal(scanned, bot);
            args["to"] = json!(to);
            Ok(Plan::Call(ops::BOTS_SOUL_REVERT_REQUEST, args))
        }
        ["personal", "install"] => Ok(Plan::Call(
            ops::BOTS_PERSONAL_INSTALL_REQUEST,
            with(
                json!({"template": "assistant"}),
                scanned,
                "org",
                "organization",
            ),
        )),
        ["soul", "history", bot] => Ok(Plan::Call(ops::BOTS_SOUL_HISTORY, personal(scanned, bot))),
        ["soul", bot] => {
            let mut args = personal(scanned, bot);
            if let Some(v) = number(scanned, "version")? {
                args["version"] = json!(v);
            }
            Ok(Plan::Call(ops::BOTS_SOUL_GET, args))
        }
        ["stop"] => Ok(Plan::Call(
            ops::BOTS_STOP,
            json!({"project": project(scanned)?}),
        )),
        ["propose", template] | ["install", template] => propose(scanned, template),
        ["trigger", "add", bot] => trigger_add(scanned, bot, false),
        ["trigger", "add", bot, "manual"] => trigger_add(scanned, bot, true),
        ["level", level] => {
            let mut args = json!({"level": level, "project": project(scanned)?});
            args = with(args, scanned, "bot", "bot");
            Ok(asked(scanned, ops::BOTS_LEVEL_SET, args))
        }
        ["trigger", "remove", id] => {
            Ok(asked(scanned, ops::BOTS_TRIGGER_REMOVE, json!({"id": id})))
        }
        ["trigger", on @ ("on" | "off"), id] => Ok(asked(
            scanned,
            ops::BOTS_TRIGGER_UPDATE,
            json!({"id": id, "on": *on == "on"}),
        )),
        ["publishes"] => {
            let mut args = with(json!({}), scanned, "item", "item");
            args = with(args, scanned, "project", "project");
            args = with(args, scanned, "before", "before");
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            Ok(Plan::Call(ops::BOTS_PUBLISHES, args))
        }
        ["pr", "ready", n] => {
            let number = n.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(usage)?;
            Ok(Plan::Call(
                ops::BOTS_PR_READY,
                with(json!({"number": number}), scanned, "project", "project"),
            ))
        }
        ["review", "settings"] if review_change(scanned) => Ok(build_card(
            scanned,
            ops::BOTS_REVIEW_SETTINGS_REQUEST,
            verify::review_settings_args(scanned, project(scanned)?).ok_or_else(usage)?,
        )),
        ["review", "settings"] => Ok(Plan::Call(
            ops::BOTS_REVIEW_SETTINGS_GET,
            json!({"project": project(scanned)?}),
        )),
        ["review", n] => {
            let pull = n.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(usage)?;
            Ok(Plan::Call(
                ops::BOTS_REVIEW_RUN,
                json!({"project": project(scanned)?, "pull": pull}),
            ))
        }
        ["verify", "settings"] if settings_change(scanned) => Ok(build_card(
            scanned,
            ops::BOTS_VERIFY_SETTINGS_REQUEST,
            verify::settings_args(scanned).ok_or_else(usage)?,
        )),
        ["verify", "settings"] => {
            let args = with(json!({}), scanned, "project", "project");
            Ok(Plan::Call(ops::BOTS_VERIFY_SETTINGS_GET, args))
        }
        ["verify", n] => {
            let number = n.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(usage)?;
            Ok(Plan::Call(
                ops::BOTS_VERIFY,
                with(json!({"number": number}), scanned, "project", "project"),
            ))
        }
        ["posts"] => {
            let mut args = with(json!({}), scanned, "project", "project");
            args = with(args, scanned, "kind", "kind");
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            Ok(Plan::Call(ops::BOTS_POSTS, args))
        }
        ["status", n] => Ok(Plan::Call(
            ops::BOTS_ISSUE_STATUS_GET,
            verify::issue_args(scanned, n).ok_or_else(usage)?,
        )),
        ["verdict", "send", n] => Ok(Plan::Call(
            ops::BOTS_VERDICT_SEND_REQUEST,
            verify::issue_args(scanned, n).ok_or_else(usage)?,
        )),
        ["verdicts"] => {
            let mut args = with(json!({}), scanned, "project", "project");
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            Ok(Plan::Call(ops::BOTS_VERDICTS, args))
        }
        ["probe", "publish"] => {
            let issue = number(scanned, "issue")?
                .filter(|n| *n > 0)
                .ok_or_else(usage)?;
            let args = json!({"issue": issue, "live": scanned.one("live").is_some()});
            Ok(asked(
                scanned,
                ops::BOTS_PUBLISH_PROBE,
                with(args, scanned, "project", "project"),
            ))
        }
        ["checks", item] => Ok(Plan::Call(ops::BOTS_CHECKS, json!({"item": item}))),
        ["marks"] => Ok(Plan::Call(ops::BOTS_MARKS, json!({}))),
        ["mark", node, kind @ ("model" | "checks" | "publish"), on @ ("on" | "off")] => {
            let mut args = json!({"node": node, "kind": kind, "on": *on == "on"});
            if let Some(n) = number(scanned, "at-once")? {
                if n <= 0 {
                    return Err(usage());
                }
                args["atOnce"] = json!(n);
            }
            Ok(build_card(scanned, ops::BOTS_MARK_SET, args))
        }
        ["where"] => Ok(Plan::Call(
            ops::BOTS_PLACEMENT,
            with(json!({}), scanned, "item", "item"),
        )),
        ["probe", "checks"] => {
            let node = scanned.one("node").ok_or_else(usage)?;
            Ok(Plan::Call(ops::BOTS_CHECKS_PROBE, json!({"node": node})))
        }
        ["grant", bot] => crate::bots_cli_build::grant(scanned, bot),
        ["renew", bot] => crate::bots_cli_build::renew(scanned, bot),
        ["work-status", on @ ("on" | "off")] => Ok(build_card(
            scanned,
            ops::BOTS_WORK_STATUS_SET,
            with(json!({"on": *on == "on"}), scanned, "project", "project"),
        )),
        ["shortcut", on @ ("on" | "off")] => crate::bots_cli_build::shortcut(scanned, on),
        ["cost"] => {
            let mut args = with(json!({}), scanned, "since", "since");
            args = with(args, scanned, "project", "project");
            if scanned.one("merged").is_some() {
                args["merged"] = json!(true);
            }
            Ok(Plan::Call(ops::BOTS_COST, args))
        }
        ["page", "publish", bot, id] => {
            let mut args = with(personal(scanned, bot), scanned, "to", "to");
            args["id"] = json!(id);
            Ok(Plan::Call(ops::BOTS_PAGE_PUBLISH_REQUEST, args))
        }
        ["eval"] => Ok(Plan::Call(ops::BOTS_EVAL_RUN, eval_args(scanned, None))),
        ["eval", bot] => Ok(Plan::Call(
            ops::BOTS_EVAL_RUN,
            eval_args(scanned, Some(bot)),
        )),
        ["replay", set] => {
            let mut args = json!({"set": set});
            let items = scanned.all("item");
            if !items.is_empty() {
                args["items"] = json!(items);
            }
            Ok(build_card(scanned, ops::BOTS_REPLAY, args))
        }
        ["issue", "open"] => crate::bots_cli_issue::open(scanned),
        ["replays", id] => Ok(Plan::Call(ops::BOTS_REPLAYS, json!({"id": id}))),
        ["replays"] => Ok(Plan::Call(ops::BOTS_REPLAYS, json!({}))),
        _ => Err(usage()),
    }
}

fn eval_args(scanned: &Scanned, bot: Option<&str>) -> Value {
    let mut args = with(json!({}), scanned, "skill", "skill");
    if let Some(bot) = bot {
        args["bot"] = json!(bot);
    }
    if scanned.one("live").is_some() {
        args["live"] = json!(true);
    }
    args
}

fn settings_change(scanned: &Scanned) -> bool {
    ["post", "reproduce-on", "auto-queue", "cap", "trusted"]
        .iter()
        .any(|name| scanned.one(name).is_some())
}

fn review_change(scanned: &Scanned) -> bool {
    ["every", "post", "rules-file"]
        .iter()
        .any(|name| scanned.one(name).is_some())
}

#[path = "cli_verify.rs"]
mod verify;

pub(crate) fn build_card(scanned: &Scanned, op: &'static str, mut body: Value) -> Plan {
    body["consent"] = consent_of(scanned);
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Plan::Card(op, body)
}

pub fn done_line(reply: &Value) -> String {
    if let Some(line) = crate::bots_cli_build::done_line(reply) {
        return line;
    }
    if reply.get("dryRun").and_then(Value::as_bool) == Some(true) {
        return "Dry run: nothing changed.".to_string();
    }
    if crate::jobs_cli::free_reply(reply) {
        return "Done.".to_string();
    }
    let template = reply
        .pointer("/request/change/apply/args/template")
        .and_then(Value::as_str)
        .unwrap_or("bots");
    format!("Done: set up {template} (the user said yes).")
}

pub fn run_plan(
    raw: &[String],
    usage: &str,
    own: &[&str],
    plan: impl Fn(&Scanned) -> Result<Plan, String>,
) -> i32 {
    let json = contract::wants_json(raw);
    let flags = if usage == USAGE { FLAGS } else { &[] };
    let scanned = match scan_with_flags(raw, usage, own, flags) {
        Ok(s) => s,
        Err(m) if m == usage && raw.iter().any(|a| a == "--help" || a == "-h") => {
            return crate::machines_cli::print_help(&m);
        }
        Err(m) => return Failure::usage(m).report(json),
    };
    match plan(&scanned) {
        Ok(Plan::Call(op, args)) => crate::machines_cli::read(&scanned, op, args),
        Ok(Plan::Card(op, body)) => through_card(op, body, &scanned, usage, |reply, _| {
            done_line(reply.get("request").unwrap_or(reply))
        }),
        Err(m) => Failure::usage(m).report(json),
    }
}

pub fn run(args: &[String]) -> i32 {
    if args.len() == 1 && args[0] == "gateway" {
        return crate::bots_gateway::serve();
    }
    let own = own();
    run_plan(args, USAGE, &own, plan)
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
