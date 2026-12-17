use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};

pub const USAGE: &str = "Usage: notchling outbox [--json]\n       notchling outbox edit <id> <text> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling outbox remove <id> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling outbox hold <id> on|off --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling outbox resend <id> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling outbox discard <session> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Edit,
    Remove,
    Hold,
    Resend,
    Discard,
}

impl Verb {
    pub fn of(word: &str) -> Option<Verb> {
        match word {
            "edit" => Some(Verb::Edit),
            "remove" => Some(Verb::Remove),
            "hold" => Some(Verb::Hold),
            "resend" => Some(Verb::Resend),
            "discard" => Some(Verb::Discard),
            _ => None,
        }
    }

    pub fn op(self) -> &'static str {
        match self {
            Verb::Edit => ops::OUTBOX_EDIT,
            Verb::Remove => ops::OUTBOX_REMOVE,
            Verb::Hold => ops::OUTBOX_HOLD,
            Verb::Resend => ops::OUTBOX_RESEND,
            Verb::Discard => ops::OUTBOX_DISCARD,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub verb: Verb,
    pub target: String,
    pub on: bool,
    pub body: Value,
}

pub fn wants(args: &[String]) -> bool {
    args.first().and_then(|w| Verb::of(w)).is_some()
}

pub fn change_of(scanned: &Scanned) -> Result<Change, String> {
    let (word, rest) = scanned
        .words
        .split_first()
        .ok_or_else(|| USAGE.to_string())?;
    let verb = Verb::of(word).ok_or_else(|| USAGE.to_string())?;
    let (target, on, mut body) = match (verb, rest) {
        (Verb::Edit, [id, text]) if !text.trim().is_empty() => {
            (id.clone(), false, json!({"id": id, "text": text}))
        }
        (Verb::Remove | Verb::Resend, [id]) => (id.clone(), false, json!({"id": id})),
        (Verb::Hold, [id, state]) if state == "on" || state == "off" => {
            let on = state == "on";
            (id.clone(), on, json!({"id": id, "on": on}))
        }
        (Verb::Discard, [session]) => (session.clone(), false, json!({"session": session})),
        _ => return Err(USAGE.to_string()),
    };
    if target.is_empty() {
        return Err(USAGE.to_string());
    }
    let reason = scanned.flags.reason.as_deref().unwrap_or_default();
    if reason.trim().is_empty() {
        return Err(format!("--reason is needed.\n{USAGE}"));
    }
    body["consent"] = consent_of(scanned);
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(Change {
        verb,
        target,
        on,
        body,
    })
}

fn what(verb: Verb, on: bool) -> &'static str {
    match (verb, on) {
        (Verb::Edit, _) => "Changed the queued message",
        (Verb::Remove, _) => "Removed the queued message",
        (Verb::Hold, true) => "Held the queued message",
        (Verb::Hold, false) => "Released the queued message",
        (Verb::Resend, _) => "Queued the message to send again",
        (Verb::Discard, _) => "Discarded the messages queued for",
    }
}

pub fn done_line(change: &Change, free: bool) -> String {
    let tail = if free { "" } else { " (the user said yes)" };
    format!("{} {}{tail}.", what(change.verb, change.on), change.target)
}

pub fn dry_line(reply: &Value) -> String {
    if reply.get("free").and_then(Value::as_bool) == Some(true) {
        "Nothing changed (dry run): this is your own session's, so it would apply at once."
            .to_string()
    } else {
        "Nothing changed (dry run): this is another session's, so the user would be asked on a card."
            .to_string()
    }
}

fn dry(change: &Change, scanned: &Scanned) -> i32 {
    let json = scanned.json;
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    let reply = match contract::call(&mut client, change.verb.op(), change.body.clone()) {
        Ok(reply) => reply,
        Err(failure) => return failure.report(json),
    };
    if json {
        crate::machines_cli::print_help(&contract::pretty(&reply))
    } else {
        crate::machines_cli::print_help(&dry_line(&reply))
    }
}

pub fn run(raw: &[String]) -> i32 {
    let json = contract::wants_json(raw);
    let scanned = match scan(raw, USAGE, &[]) {
        Ok(s) => s,
        Err(m) if m == USAGE && raw.iter().any(|a| a == "--help" || a == "-h") => {
            return crate::machines_cli::print_help(&m);
        }
        Err(m) => return Failure::usage(m).report(json),
    };
    let change = match change_of(&scanned) {
        Ok(c) => c,
        Err(m) => return Failure::usage(m).report(json),
    };
    if scanned.flags.dry_run {
        return dry(&change, &scanned);
    }
    through_card(
        change.verb.op(),
        change.body.clone(),
        &scanned,
        USAGE,
        |_, free| done_line(&change, free),
    )
}

#[cfg(test)]
#[path = "outbox_cli_tests.rs"]
mod tests;
