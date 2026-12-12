use crate::contract::{self, Failure};
use notchling_engine::checks::nightly::Window;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const USAGE:&str="notchling checks nightly status|run-now|window [HH:MM-HH:MM] [<path>] [--json] [--socket <path>]";

fn parse(args: &[String], cwd: &Path) -> Option<(&'static str, Value, Option<PathBuf>)> {
    let mut rest = args.iter();
    let mut socket = None;
    let mut words = vec![];
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => (),
            "--socket" => socket = Some(PathBuf::from(rest.next()?)),
            flag if flag.starts_with('-') => return None,
            word => words.push(word),
        }
    }
    let mut words = words.into_iter();
    let mut body = json!({});
    let op = match words.next().unwrap_or("status") {
        "status" => ops::CHECKS_NIGHTLY_STATUS,
        "run-now" => ops::CHECKS_NIGHTLY_RUN_NOW,
        "window" => {
            let Some(range) = words.next() else {
                return Some((ops::CHECKS_NIGHTLY_STATUS, json!({"path":cwd}), socket));
            };
            let (start, end) = match range.split_once('-') {
                Some(pair) => pair,
                None => (range, words.next()?),
            };
            body = Window::parse(start, end)?.times();
            ops::CHECKS_NIGHTLY_WINDOW
        }
        _ => return None,
    };
    body["path"] = json!(words
        .next()
        .map(|p| cwd.join(p))
        .unwrap_or_else(|| cwd.to_owned()));
    words.next().is_none().then_some((op, body, socket))
}

pub(crate) fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let Some((op, body, socket)) = parse(args, &cwd) else {
        return Failure::usage(USAGE).report(json);
    };
    let mut client = match contract::connect(socket.as_deref()) {
        Ok(c) => c,
        Err(f) => return f.report(json),
    };
    client.set_timeout(Duration::from_secs(120));
    match contract::call(&mut client, op, body) {
        Ok(reply) => {
            let _ = writeln!(std::io::stdout(), "{}", contract::pretty(&reply));
            contract::OK
        }
        Err(f) => f.report(json),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_accept_json_and_never_a_ref() {
        let read = |args: &str| {
            parse(
                &args
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                Path::new("/work"),
            )
        };
        assert_eq!(read("status --json").unwrap().0, ops::CHECKS_NIGHTLY_STATUS);
        assert_eq!(
            read("run-now app --json").unwrap().1["path"],
            json!(Path::new("/work").join("app"))
        );
        let (_, args, socket) = read("window 22:00-04:30 --json --socket sock").unwrap();
        assert_eq!(args["end"], "04:30");
        assert_eq!(socket, Some("sock".into()));
        assert!(read("run-now --ref topic").is_none());
        assert!(read("window 23:00-23:00").is_none());
    }
}
