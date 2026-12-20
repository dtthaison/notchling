use super::{budgets, lines};
use crate::contract::{self, Failure};
use crate::jobs_cli::{scan_with_flags, Scanned};
use notchling_local_api::ops;
use notchling_locale::diagnostics as words;
use serde_json::{json, Value};
use std::io::Write;

const USAGE: &str = "Usage: notchling diagnostics [--check] [--budgets <file>] [--json] [--socket <path>]\n       --check lists what is over the budgets in perf-budgets.toml (built in; --budgets <file> reads another) and exits 1 when one is";

pub(super) fn parse(args: &[String]) -> Result<Scanned, String> {
    let scanned = scan_with_flags(args, USAGE, &["--budgets"], &["--check"])?;
    let loose = !scanned.words.is_empty() || scanned.flags.dry_run;
    let alone = scanned.one("budgets").is_some() && scanned.one("check").is_none();
    if loose || alone {
        return Err(USAGE.into());
    }
    Ok(scanned)
}

pub(super) fn body_of(scanned: &Scanned) -> Result<Value, String> {
    let mut body = json!({});
    if scanned.one("check").is_some() {
        body["check"] = json!(true);
    }
    if let Some(path) = scanned.one("budgets") {
        let text = std::fs::read_to_string(path).map_err(|e| words::budgets_bad(&e.to_string()))?;
        budgets::parse(&text).map_err(|why| words::budgets_bad(&why))?;
        body["budgets"] = json!(text);
    }
    Ok(body)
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
        .and_then(|mut client| contract::call(&mut client, ops::DIAGNOSTICS_REPORT, body));
    let report = match reply {
        Ok(report) => report,
        Err(failure) => return failure.with_op(ops::DIAGNOSTICS_REPORT).report(json),
    };
    let mut out = std::io::stdout().lock();
    if json {
        let _ = writeln!(out, "{}", contract::pretty(&report));
    } else {
        for line in lines(&report) {
            let _ = writeln!(out, "{line}");
        }
    }
    match report.get("check").is_some_and(budgets::is_over) {
        true => contract::FAILED,
        false => contract::OK,
    }
}
