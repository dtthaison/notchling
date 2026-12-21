use crate::contract::{self, Failure};
use crate::delivery_ops::{MAX_DAYS, MAX_PULLS};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const USAGE: &str = "Usage: notchling delivery metrics [--project <owner/repo>] [--days <n>] [--json] [--socket <path>]\n       notchling delivery status [--project <owner/repo>] [--json] [--socket <path>]\n       notchling delivery config get [<key>] --project <owner/repo> [--json] [--socket <path>]\n       notchling delivery config set <key> <value> --project <owner/repo> [--json] [--socket <path>]\n       config set writes nothing: it prints the new file and what changed\n       notchling delivery config preview <key> <value> [<key> <value>]... --project <owner/repo> [--count <n>] [--json] [--socket <path>]\n       config preview shows how the last merged pull requests would be tiered with the change, and writes nothing\n       notchling delivery config propose <key> <value> [<key> <value>]... --project <owner/repo> [--json] [--socket <path>]\n       config propose puts the new file on a branch and opens a pull request through the project's bot; main is never changed directly\n       notchling delivery budget <owner/repo> [--json] [--socket <path>]\n       notchling delivery budget set <owner/repo> [--daily-tokens <n>] [--weekly-tokens <n>] [--daily-dollars <n>] [--weekly-dollars <n>] [--json] [--socket <path>]\n       budget shows a project's token budget, what was spent today and this week (UTC), and when it resets; budget set puts the change on a branch and opens a pull request through the project's bot, after the user allows the bot's key; 0 turns one amount off\n       notchling delivery quarantine list --project <owner/repo> [--json] [--socket <path>]\n       notchling delivery quarantine remove <test> --project <owner/repo> --reason <text> [--json] [--socket <path>]\n       quarantine remove puts the change on a branch and opens a pull request through the project's bot; main is never changed directly\n       notchling delivery gate status [--project <owner/repo>] [--json] [--socket <path>]\n       notchling delivery shadow [--project <owner/repo>] [--json] [--socket <path>]\n       shadow shows what the evidence check would have done with each pull request and what the maintainer did\n       notchling delivery merge status --project <owner/repo> [--json] [--socket <path>]\n       notchling delivery merge ask --project <owner/repo> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       notchling delivery merge off --project <owner/repo> [--json] [--socket <path>]\n       merge status shows one project's merge switch, the shadow numbers and the conditions still missing; merge ask puts a card with the shadow comparison in front of the user, and is refused while a condition is missing; merge off turns the switch off, which any agent may do; only the user turns it on\n       notchling delivery train status [--project <owner/repo>] [--json] [--socket <path>]\n       notchling delivery train run [--project <owner/repo>] [--off] [--json] [--socket <path>]\n       notchling delivery train hold [<pr>] --project <owner/repo> --reason <text> [--json] [--socket <path>]\n       notchling delivery train resume [<pr>] --project <owner/repo> [--json] [--socket <path>]\n       notchling delivery train ask --reason <text> [--project <owner/repo>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       train ask puts a card in front of the user: Allow turns the train on, or resumes it after a hold; an agent never does either itself\n       notchling delivery train log [--project <owner/repo>] [--limit <n>] [--json] [--socket <path>]\n       train log shows what the train landed, sent back, held and resumed, with counts and the median wait for 7 and 30 days\n       notchling delivery autonomy revert <pr> --project <owner/repo> [--dry-run] [--json] [--socket <path>]\n       autonomy revert records the revert of a change that merged without a person and drops the project one Autonomy level at once (Full to Tiered, Tiered to Ask); only the user raises it again";

pub const WAIT: Duration = Duration::from_secs(150);

pub const PROPOSE_WAIT: Duration = Duration::from_secs(360);

pub fn wait_for(action: &Action) -> Duration {
    match action {
        Action::ConfigPropose { .. }
        | Action::BudgetSet { .. }
        | Action::QuarantineRemove { .. } => PROPOSE_WAIT,
        _ => WAIT,
    }
}

pub const OWN: [&str; 8] = [
    "--project",
    "--days",
    "--count",
    "--limit",
    "--daily-tokens",
    "--weekly-tokens",
    "--daily-dollars",
    "--weekly-dollars",
];
pub const BUDGET_FLAGS: [(&str, &str); 4] = [
    ("daily-tokens", "budget.dailyTokens"),
    ("weekly-tokens", "budget.weeklyTokens"),
    ("daily-dollars", "budget.dailyDollars"),
    ("weekly-dollars", "budget.weeklyDollars"),
];
pub const LOG_MAX: u32 = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Metrics {
        days: Option<u32>,
    },
    Status,
    ConfigGet {
        key: Option<String>,
    },
    ConfigSet {
        key: String,
        value: String,
    },
    ConfigPreview {
        pairs: Vec<(String, String)>,
        count: Option<u32>,
    },
    ConfigPropose {
        pairs: Vec<(String, String)>,
    },
    Budget,
    BudgetSet {
        pairs: Vec<(String, String)>,
    },
    GateStatus,
    Shadow,
    MergeStatus,
    MergeAsk {
        reason: String,
    },
    MergeOff,
    QuarantineList,
    QuarantineRemove {
        test: String,
        reason: String,
    },
    TrainStatus,
    TrainRun {
        off: bool,
    },
    TrainHold {
        pr: Option<u64>,
        reason: String,
    },
    TrainResume {
        pr: Option<u64>,
    },
    TrainAsk {
        reason: String,
    },
    TrainLog {
        limit: Option<u32>,
    },
    AutonomyRevert {
        pr: u64,
        dry_run: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub action: Action,
    pub project: Option<String>,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

fn budget_pairs(scanned: &Scanned) -> Result<Vec<(String, String)>, String> {
    let mut pairs = Vec::new();
    for (flag, key) in BUDGET_FLAGS {
        if let Some(text) = scanned.one(flag) {
            let fits = text.parse::<f64>().is_ok_and(|n| n.is_finite() && n >= 0.0);
            if !fits {
                return Err(format!("--{flag} needs a number from 0 up.\n{USAGE}"));
            }
            pairs.push((key.to_string(), text.to_string()));
        }
    }
    if pairs.is_empty() {
        return Err(format!(
            "budget set needs at least one of --daily-tokens, --weekly-tokens, --daily-dollars, --weekly-dollars (0 turns one off).\n{USAGE}"
        ));
    }
    Ok(pairs)
}

fn days_of(text: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(n) if (1..=MAX_DAYS).contains(&n) => Ok(n),
        _ => Err(format!(
            "--days needs a number from 1 to {MAX_DAYS}.\n{USAGE}"
        )),
    }
}

fn count_of(text: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(n) if (1..=MAX_PULLS).contains(&n) => Ok(n),
        _ => Err(format!(
            "--count needs a number from 1 to {MAX_PULLS}.\n{USAGE}"
        )),
    }
}

fn pr_of(text: &str) -> Result<u64, String> {
    match text.parse::<u64>() {
        Ok(n) if n > 0 => Ok(n),
        _ => Err(format!("<pr> is a pull request number.\n{USAGE}")),
    }
}

fn limit_of(text: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(n) if (1..=LOG_MAX).contains(&n) => Ok(n),
        _ => Err(format!(
            "--limit needs a number from 1 to {LOG_MAX}.\n{USAGE}"
        )),
    }
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let scanned = scan_with_flags(args, USAGE, &OWN, &["--off"])?;
    let off = scanned.one("off").is_some();
    let mut project = scanned.one("project").map(str::to_string);
    let days = scanned.one("days").map(days_of).transpose()?;
    let count = scanned.one("count").map(count_of).transpose()?;
    let limit = scanned.one("limit").map(limit_of).transpose()?;
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let action = match words.as_slice() {
        ["metrics"] => Action::Metrics { days },
        ["status"] => Action::Status,
        ["config", "get"] => Action::ConfigGet { key: None },
        ["config", "get", key] => Action::ConfigGet {
            key: Some((*key).to_string()),
        },
        ["config", "set", key, value] => Action::ConfigSet {
            key: (*key).to_string(),
            value: (*value).to_string(),
        },
        ["config", "preview", rest @ ..] if !rest.is_empty() && rest.len() % 2 == 0 => {
            Action::ConfigPreview {
                pairs: rest
                    .chunks(2)
                    .map(|pair| (pair[0].to_string(), pair[1].to_string()))
                    .collect(),
                count,
            }
        }
        ["config", "propose", rest @ ..] if !rest.is_empty() && rest.len() % 2 == 0 => {
            Action::ConfigPropose {
                pairs: rest
                    .chunks(2)
                    .map(|pair| (pair[0].to_string(), pair[1].to_string()))
                    .collect(),
            }
        }
        ["budget", "set", name] => {
            project.get_or_insert_with(|| (*name).to_string());
            Action::BudgetSet {
                pairs: budget_pairs(&scanned)?,
            }
        }
        ["budget", name] => {
            project.get_or_insert_with(|| (*name).to_string());
            Action::Budget
        }
        ["budget"] => Action::Budget,
        ["gate", "status"] => Action::GateStatus,
        ["shadow"] => Action::Shadow,
        ["merge", "status"] => Action::MergeStatus,
        ["merge", "ask"] => Action::MergeAsk {
            reason: scanned.flags.reason.clone().unwrap_or_default(),
        },
        ["merge", "off"] => Action::MergeOff,
        ["quarantine", "list"] => Action::QuarantineList,
        ["quarantine", "remove", test] => Action::QuarantineRemove {
            test: (*test).to_string(),
            reason: scanned.flags.reason.clone().unwrap_or_default(),
        },
        ["train", "status"] => Action::TrainStatus,
        ["train", "run"] => Action::TrainRun { off },
        ["train", "hold"] => Action::TrainHold {
            pr: None,
            reason: scanned.flags.reason.clone().unwrap_or_default(),
        },
        ["train", "hold", pr] => Action::TrainHold {
            pr: Some(pr_of(pr)?),
            reason: scanned.flags.reason.clone().unwrap_or_default(),
        },
        ["train", "ask"] => Action::TrainAsk {
            reason: scanned.flags.reason.clone().unwrap_or_default(),
        },
        ["train", "log"] => Action::TrainLog { limit },
        ["train", "resume"] => Action::TrainResume { pr: None },
        ["train", "resume", pr] => Action::TrainResume {
            pr: Some(pr_of(pr)?),
        },
        ["autonomy", "revert", pr] => Action::AutonomyRevert {
            pr: pr_of(pr)?,
            dry_run: scanned.flags.dry_run,
        },
        _ => return Err(USAGE.to_string()),
    };
    if off && !matches!(action, Action::TrainRun { .. }) {
        return Err(format!("--off goes only with train run.\n{USAGE}"));
    }
    if scanned.flags.reason.is_some()
        && !matches!(
            action,
            Action::TrainHold { .. }
                | Action::TrainAsk { .. }
                | Action::MergeAsk { .. }
                | Action::QuarantineRemove { .. }
        )
    {
        return Err(format!(
            "--reason goes only with train hold, train ask, merge ask and quarantine remove.\n{USAGE}"
        ));
    }
    if matches!(
        action,
        Action::MergeStatus | Action::MergeAsk { .. } | Action::MergeOff
    ) && project.is_none()
    {
        return Err(format!("merge commands need --project.\n{USAGE}"));
    }
    if let Action::MergeAsk { reason } = &action {
        if reason.trim().is_empty() {
            return Err(format!("merge ask needs --reason.\n{USAGE}"));
        }
    }
    if let Action::TrainAsk { reason } = &action {
        if reason.trim().is_empty() {
            return Err(format!("train ask needs --reason.\n{USAGE}"));
        }
    }
    if !matches!(action, Action::BudgetSet { .. })
        && BUDGET_FLAGS
            .iter()
            .any(|(flag, _)| scanned.one(flag).is_some())
    {
        return Err(format!("budget amounts go only with budget set.\n{USAGE}"));
    }
    if limit.is_some() && !matches!(action, Action::TrainLog { .. }) {
        return Err(format!("--limit goes only with train log.\n{USAGE}"));
    }
    if let Action::TrainHold { reason, .. } | Action::QuarantineRemove { reason, .. } = &action {
        if reason.trim().is_empty() {
            return Err(format!(
                "train hold and quarantine remove need --reason.\n{USAGE}"
            ));
        }
    }
    if count.is_some() && !matches!(action, Action::ConfigPreview { .. }) {
        return Err(format!("--count goes only with config preview.\n{USAGE}"));
    }
    if days.is_some() && !matches!(action, Action::Metrics { .. }) {
        return Err(format!("--days goes only with metrics.\n{USAGE}"));
    }
    let needs_project = matches!(
        action,
        Action::ConfigGet { .. }
            | Action::ConfigSet { .. }
            | Action::ConfigPreview { .. }
            | Action::ConfigPropose { .. }
            | Action::Budget
            | Action::BudgetSet { .. }
            | Action::QuarantineList
            | Action::QuarantineRemove { .. }
            | Action::TrainHold { .. }
            | Action::TrainResume { .. }
            | Action::AutonomyRevert { .. }
    );
    if needs_project && project.is_none() {
        return Err(format!("--project is needed.\n{USAGE}"));
    }
    Ok(Args {
        action,
        project,
        json: scanned.json,
        socket: scanned.socket,
    })
}

pub fn request(args: &Args) -> (&'static str, Value) {
    let mut body = json!({});
    if let Some(project) = &args.project {
        body["project"] = json!(project);
    }
    match &args.action {
        Action::Metrics { days } => {
            if let Some(days) = days {
                body["days"] = json!(days);
            }
            (ops::DELIVERY_METRICS, body)
        }
        Action::Status => (ops::DELIVERY_STATUS, body),
        Action::ConfigGet { key } => {
            if let Some(key) = key {
                body["key"] = json!(key);
            }
            (ops::DELIVERY_CONFIG_GET, body)
        }
        Action::ConfigSet { key, value } => {
            body["set"] = json!([{"key": key, "value": value}]);
            (ops::DELIVERY_CONFIG_GET, body)
        }
        Action::ConfigPreview { pairs, count } => {
            if let Some(count) = count {
                body["count"] = json!(count);
            }
            body["changes"] = json!(pairs
                .iter()
                .map(|(key, value)| json!({"key": key, "value": value}))
                .collect::<Vec<_>>());
            (ops::DELIVERY_CONFIG_PREVIEW, body)
        }
        Action::ConfigPropose { pairs } => {
            body["changes"] = json!(pairs
                .iter()
                .map(|(key, value)| json!({"key": key, "value": value}))
                .collect::<Vec<_>>());
            (ops::DELIVERY_CONFIG_PROPOSE, body)
        }
        Action::Budget => (ops::DELIVERY_BUDGET_GET, body),
        Action::BudgetSet { pairs } => {
            body["changes"] = json!(pairs
                .iter()
                .map(|(key, value)| json!({"key": key, "value": value}))
                .collect::<Vec<_>>());
            (ops::DELIVERY_CONFIG_PROPOSE, body)
        }
        Action::GateStatus => (ops::DELIVERY_GATE_STATUS, body),
        Action::Shadow => (ops::DELIVERY_SHADOW, body),
        Action::MergeStatus => (ops::DELIVERY_MERGE_STATUS, body),
        Action::MergeAsk { reason } => {
            body["reason"] = json!(reason);
            (ops::DELIVERY_MERGE_ASK, body)
        }
        Action::MergeOff => (ops::DELIVERY_MERGE_OFF, body),
        Action::QuarantineList => (ops::DELIVERY_QUARANTINE_LIST, body),
        Action::QuarantineRemove { test, reason } => {
            body["test"] = json!(test);
            body["reason"] = json!(reason);
            (ops::DELIVERY_QUARANTINE_PROPOSE, body)
        }
        Action::TrainStatus => (ops::DELIVERY_TRAIN_STATUS, body),
        Action::TrainRun { off } => {
            if *off {
                body["off"] = json!(true);
            }
            (ops::DELIVERY_TRAIN_RUN, body)
        }
        Action::TrainHold { pr, reason } => {
            if let Some(pr) = pr {
                body["pr"] = json!(pr);
            }
            body["reason"] = json!(reason);
            (ops::DELIVERY_TRAIN_HOLD, body)
        }
        Action::TrainResume { pr } => {
            if let Some(pr) = pr {
                body["pr"] = json!(pr);
            }
            (ops::DELIVERY_TRAIN_RESUME, body)
        }
        Action::TrainAsk { reason } => {
            body["reason"] = json!(reason);
            (ops::DELIVERY_TRAIN_ASK, body)
        }
        Action::TrainLog { limit } => {
            if let Some(limit) = limit {
                body["limit"] = json!(limit);
            }
            (ops::DELIVERY_TRAIN_LOG, body)
        }
        Action::AutonomyRevert { pr, dry_run } => {
            body["revert"] = json!(pr);
            if *dry_run {
                body["dryRun"] = json!(true);
            }
            (ops::PROJECTS_AUTONOMY_REQUEST_SET, body)
        }
    }
}

pub fn shown(args: &Args, reply: &Value, now: u64) -> String {
    if args.json {
        return contract::pretty(reply);
    }
    match &args.action {
        Action::Metrics { .. } => delivery_text::metrics(reply),
        Action::Status => delivery_text::status(reply, now),
        Action::ConfigGet { key } => delivery_text::config_get(reply, key.as_deref()),
        Action::ConfigSet { .. } => delivery_text::config_set(reply),
        Action::ConfigPreview { .. } => delivery_text::config_preview(reply),
        Action::ConfigPropose { .. } => delivery_text::config_propose(reply),
        Action::Budget => delivery_text::budget(reply),
        Action::BudgetSet { .. } => delivery_text::config_propose(reply),
        Action::GateStatus => delivery_text::gate_status(reply),
        Action::Shadow => delivery_text::shadow(reply),
        Action::MergeStatus => delivery_text::merge_status(reply),
        Action::MergeAsk { .. } => delivery_text::train_ask(reply),
        Action::MergeOff => delivery_text::merge_off(reply),
        Action::QuarantineList => delivery_text::quarantine_list(reply),
        Action::QuarantineRemove { .. } => delivery_text::quarantine_remove(reply),
        Action::TrainStatus => delivery_text::train_status(reply),
        Action::TrainRun { .. } => delivery_text::train_run(reply),
        Action::TrainHold { .. } | Action::TrainResume { .. } => delivery_text::train_hold(reply),
        Action::TrainAsk { .. } => delivery_text::train_ask(reply),
        Action::TrainLog { .. } => delivery_text::train_log(reply, now),
        Action::AutonomyRevert { .. } => crate::delivery_ops::evidence_view::autonomy_reply(reply),
    }
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn ask(args: &[String], parsed: &Args) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan_with_flags(args, USAGE, &OWN, &["--off"]) {
        Ok(s) => s,
        Err(message) => return Failure::usage(message).report(json),
    };
    let (op, mut body) = request(parsed);
    if let (Some(map), Some(extra)) = (body.as_object_mut(), consent_of(&scanned).as_object()) {
        for (key, value) in extra {
            map.insert(key.clone(), value.clone());
        }
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    let merge = matches!(parsed.action, Action::MergeAsk { .. });
    through_card(op, body, &scanned, USAGE, move |reply, _| {
        if merge {
            return "Done: the merge switch is on (the user said yes).".to_string();
        }
        let what = reply
            .pointer("/result/action")
            .and_then(Value::as_str)
            .unwrap_or("on");
        match what {
            "resume" => "Done: the delivery train is resumed (the user said yes).".to_string(),
            _ => "Done: the delivery train is on (the user said yes).".to_string(),
        }
    })
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(message) => return Failure::usage(message).report(json),
    };
    if matches!(
        parsed.action,
        Action::TrainAsk { .. } | Action::MergeAsk { .. }
    ) {
        return ask(args, &parsed);
    }
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(wait_for(&parsed.action));
    let (op, body) = request(&parsed);
    match contract::call(&mut client, op, body) {
        Ok(reply) => {
            let _ = writeln!(std::io::stdout(), "{}", shown(&parsed, &reply, clock()));
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

#[path = "../commands/delivery.rs"]
pub mod commands;
#[path = "text.rs"]
pub mod delivery_text;

#[cfg(test)]
#[path = "cli_tests.rs"]
mod delivery_cli_tests;

#[cfg(test)]
#[path = "preview_cli_tests.rs"]
mod delivery_preview_cli_tests;

#[cfg(test)]
#[path = "budget_cli_tests.rs"]
mod delivery_budget_cli_tests;
