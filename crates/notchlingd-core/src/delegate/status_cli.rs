use crate::contract::{self, Failure};
use crate::jobs_cli::scan_with_flags;
use notchling_engine::delegate::deps::Escalated;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

const CALL_WAIT: Duration = Duration::from_secs(10);
pub const STATUS_USAGE: &str =
    "Usage: notchling delegate status [--job <session>] [--needs-person] [--json] [--socket <path>]";
pub const ESCALATE_USAGE: &str = "Usage: notchling delegate escalate --folder <path> [--escalated-to <model>] [--rounds <n>] [--findings <text>] [--person] [--json] [--socket <path>]";

pub fn wants(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some("status") | Some("escalate")
    )
}

pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("status") => status(&args[1..]),
        _ => escalate(&args[1..]),
    }
}

fn status(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan_with_flags(args, STATUS_USAGE, &["--job"], &["--needs-person"]) {
        Ok(s) if s.words.is_empty() => s,
        Ok(_) => return Failure::usage(STATUS_USAGE.to_string()).report(json),
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut body = json!({});
    if let Some(job) = scanned.one("job") {
        body["job"] = json!(job);
    }
    if scanned.one("needs-person").is_some() {
        body["needsPerson"] = json!(true);
    }
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    match contract::call(&mut client, ops::DELEGATE_STATUS, body) {
        Ok(reply) if json => {
            say(&contract::pretty(&reply));
            contract::OK
        }
        Ok(reply) => {
            let jobs = reply["jobs"].as_array().cloned().unwrap_or_default();
            if jobs.is_empty() {
                say(notchling_locale::delegate::status_none());
            }
            for job in &jobs {
                say(&job_line(job));
            }
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

fn job_line(job: &Value) -> String {
    let text = |key: &str| job[key].as_str().unwrap_or("-").to_string();
    let mut line = format!(
        "{} {} {} {}",
        text("session"),
        text("tool"),
        text("state"),
        text("folder")
    );
    if job["state"] == crate::disk::queue::STATE {
        line.push_str(&format!(
            " {}",
            job["description"].as_str().unwrap_or_default()
        ));
    }
    let review = &job["review"];
    if review.is_object() {
        line.push_str(&format!(
            " rounds={} escalatedTo={} needsPerson={}",
            review["rounds"].as_u64().unwrap_or(0),
            review["escalatedTo"].as_str().unwrap_or("-"),
            review["needsPerson"].as_bool().unwrap_or(false)
        ));
    }
    line
}

fn escalate(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let own = ["--folder", "--escalated-to", "--rounds", "--findings"];
    let scanned = match scan_with_flags(args, ESCALATE_USAGE, &own, &["--person"]) {
        Ok(s) if s.words.is_empty() => s,
        Ok(_) => return Failure::usage(ESCALATE_USAGE.to_string()).report(json),
        Err(m) => return Failure::usage(m).report(json),
    };
    let Some(folder) = scanned.one("folder") else {
        return Failure::usage(format!("--folder is needed.\n{ESCALATE_USAGE}")).report(json);
    };
    let rounds = match scanned.one("rounds").map(str::parse::<u64>) {
        None => 0,
        Some(Ok(n)) => n,
        Some(Err(_)) => {
            return Failure::usage(format!("--rounds takes a number.\n{ESCALATE_USAGE}"))
                .report(json)
        }
    };
    let body = body_of(
        folder,
        rounds,
        scanned.one("escalated-to"),
        scanned.one("findings").unwrap_or_default(),
        scanned.one("person").is_some(),
    );
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    match contract::call(&mut client, ops::DELEGATE_ESCALATE, body) {
        Ok(reply) if json => {
            say(&contract::pretty(&reply));
            contract::OK
        }
        Ok(reply) => {
            say(reply["card"].as_str().unwrap_or("noted"));
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

fn body_of(
    folder: &str,
    rounds: u64,
    escalated_to: Option<&str>,
    findings: &str,
    needs_person: bool,
) -> Value {
    json!({
        "folder": folder,
        "rounds": rounds,
        "escalatedTo": escalated_to,
        "findings": findings,
        "needsPerson": needs_person,
    })
}

pub fn on_escalated(socket: PathBuf) -> Escalated {
    Arc::new(move |folder: &Path, note| {
        let body = body_of(
            &folder.to_string_lossy(),
            u64::from(note.rounds),
            note.escalated_to.as_deref(),
            &note.findings,
            note.needs_person,
        );
        if let Ok(mut client) = contract::connect(Some(&socket)) {
            client.set_timeout(CALL_WAIT);
            let _ = contract::call(&mut client, ops::DELEGATE_ESCALATE, body);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_status_and_escalate_are_taken_here() {
        assert!(wants(&words(&["status", "--json"])));
        assert!(wants(&words(&["escalate", "--folder", "/w"])));
        assert!(!wants(&words(&["codex", "--", "status"])));
        assert!(!wants(&words(&["followup", "s1"])));
    }

    #[test]
    fn escalate_without_a_folder_is_a_usage_error() {
        assert_eq!(escalate(&words(&["--person"])), contract::BAD_REQUEST);
        assert_eq!(
            escalate(&words(&["--folder", "/w", "--rounds", "x"])),
            contract::BAD_REQUEST
        );
    }

    #[test]
    fn the_body_carries_what_the_job_note_says() {
        let body = body_of("/w", 3, Some("gpt-6-terra"), "a fails", true);
        assert_eq!(body["folder"], "/w");
        assert_eq!(body["rounds"], 3);
        assert_eq!(body["escalatedTo"], "gpt-6-terra");
        assert_eq!(body["needsPerson"], true);
        assert!(body_of("/w", 0, None, "", false)["escalatedTo"].is_null());
    }

    #[test]
    fn a_job_line_names_the_stronger_model_and_whether_a_person_is_needed() {
        let line = job_line(&json!({
            "session": "s1", "tool": "codex", "state": "failed", "folder": "/w",
            "review": {"rounds": 3, "escalatedTo": "gpt-6-terra", "needsPerson": true}
        }));
        assert_eq!(
            line,
            "s1 codex failed /w rounds=3 escalatedTo=gpt-6-terra needsPerson=true"
        );
        let bare = job_line(&json!({"session": "s2", "tool": "agy", "state": "ok"}));
        assert_eq!(bare, "s2 agy ok -");
    }
}
