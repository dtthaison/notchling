use super::{budgets, check_lines, perf};
use crate::contract::{self, Failure};
use crate::jobs_cli::{scan_with_flags, Scanned};
use notchling_local_api::ops;
use notchling_locale::diagnostics as words;
use serde_json::{json, Value};
use std::io::Write;

const USAGE: &str = "Usage: notchling perf check [--results <file>] [--budgets <file>] [--json] [--socket <path>]\n       reads the latest idle, soak and cold start results (tools/perf/soak.sh writes them) and exits 1 when one is over a budget in perf-budgets.toml or the soak's memory kept growing";

pub(super) fn parse(args: &[String]) -> Result<Scanned, String> {
    let scanned = scan_with_flags(args, USAGE, &["--results", "--budgets"], &[])?;
    if scanned.words != ["check"] || scanned.flags.dry_run {
        return Err(USAGE.into());
    }
    Ok(scanned)
}

pub(super) fn body_of(scanned: &Scanned) -> Result<Value, String> {
    let mut body = json!({});
    if let Some(path) = scanned.one("results") {
        let text = std::fs::read_to_string(path).map_err(|e| words::perf_bad(&e.to_string()))?;
        let results: Value =
            serde_json::from_str(&text).map_err(|e| words::perf_bad(&e.to_string()))?;
        if !results.is_object() {
            return Err(words::perf_bad("not a JSON object"));
        }
        body["results"] = results;
    }
    if let Some(path) = scanned.one("budgets") {
        let text = std::fs::read_to_string(path).map_err(|e| words::budgets_bad(&e.to_string()))?;
        budgets::parse(&text).map_err(|why| words::budgets_bad(&why))?;
        body["budgets"] = json!(text);
    }
    Ok(body)
}

pub fn lines(report: &Value) -> Vec<String> {
    if report["found"].as_bool() != Some(true) {
        return vec![words::perf_none().to_string()];
    }
    let mut lines = check_lines(&report["check"]);
    match report["leveled"].as_bool() {
        Some(true) => lines.push(words::perf_leveled().to_string()),
        Some(false) => lines.push(words::perf_growing().to_string()),
        None => {}
    }
    lines
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match parse(args) {
        Ok(scanned) => scanned,
        Err(why) => return Failure::usage(format!("notchling: {why}")).report(json),
    };
    let body = match body_of(&scanned) {
        Ok(body) => body,
        Err(why) => return Failure::usage(format!("notchling: {why}")).report(json),
    };
    let reply = contract::connect(scanned.socket.as_deref())
        .and_then(|mut client| contract::call(&mut client, ops::PERF_CHECK, body));
    let report = match reply {
        Ok(report) => report,
        Err(failure) => return failure.with_op(ops::PERF_CHECK).report(json),
    };
    let mut out = std::io::stdout().lock();
    if json {
        let _ = writeln!(out, "{}", contract::pretty(&report));
    } else {
        for line in lines(&report) {
            let _ = writeln!(out, "{line}");
        }
    }
    match perf::failed(&report) {
        true => contract::FAILED,
        false => contract::OK,
    }
}
