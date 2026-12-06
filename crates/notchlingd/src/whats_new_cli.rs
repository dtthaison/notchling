use crate::contract::{self, Failure};
use notchling_engine::whatsnew::{self, Release};
use serde_json::{json, Value};
use std::io::Write;

pub const USAGE: &str = "Usage: notchling whats-new [<version>] [--all] [--json]";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub version: Option<String>,
    pub all: bool,
    pub json: bool,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        version: None,
        all: false,
        json: false,
    };
    for arg in args {
        match arg.as_str() {
            "--json" => parsed.json = true,
            "--all" => parsed.all = true,
            "--help" | "-h" => return Err(USAGE.to_string()),
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument: {flag}.\n{USAGE}"))
            }
            word if parsed.version.is_none() => parsed.version = Some(word.to_string()),
            _ => return Err(USAGE.to_string()),
        }
    }
    if parsed.all && parsed.version.is_some() {
        return Err(format!("--all takes no version.\n{USAGE}"));
    }
    Ok(parsed)
}

fn pretty(value: &Value) -> Result<String, Failure> {
    serde_json::to_string_pretty(value)
        .map(|text| format!("{text}\n"))
        .map_err(|e| Failure::failed(format!("notchling: {e}")))
}

pub fn render(args: &Args, releases: &[Release], current: &str) -> Result<String, Failure> {
    if args.all {
        return if args.json {
            pretty(&json!({
                "current": current,
                "releases": releases.iter().map(whatsnew::json).collect::<Vec<_>>(),
            }))
        } else {
            Ok(releases
                .iter()
                .map(whatsnew::text)
                .collect::<Vec<_>>()
                .join("\n"))
        };
    }
    let release = match &args.version {
        Some(version) => whatsnew::find(releases, version).ok_or_else(|| {
            Failure::failed(format!(
                "No release notes for version {version}. Run `notchling whats-new --all` to see every version."
            ))
        })?,
        None => whatsnew::top(releases, current)
            .ok_or_else(|| Failure::failed("This build has no release notes."))?,
    };
    if args.json {
        let mut value = whatsnew::json(release);
        value["current"] = json!(current);
        pretty(&value)
    } else {
        Ok(whatsnew::text(release))
    }
}

pub fn run_to(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let json = contract::wants_json(args);
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(message) => return Failure::usage(message).emit(json, out, err),
    };
    let text = match render(&parsed, &whatsnew::builtin(), env!("CARGO_PKG_VERSION")) {
        Ok(text) => text,
        Err(failure) => return failure.emit(json, out, err),
    };
    match out.write_all(text.as_bytes()) {
        Ok(()) => contract::OK,
        Err(e) => Failure::failed(format!("notchling: {e}")).emit(json, out, err),
    }
}

pub fn run(args: &[String], out: &mut dyn Write) -> i32 {
    run_to(args, out, &mut std::io::stderr())
}
