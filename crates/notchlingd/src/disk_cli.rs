use crate::contract::{self, Failure};
use crate::disk;
use notchling_local_api::ops;
use serde_json::json;
use std::io::Write;
use std::path::PathBuf;

const USAGE: &str = "disk takes status, then --json or --socket <path>";

fn parse(args: &[String]) -> Result<Option<PathBuf>, String> {
    let mut rest = args.iter();
    if rest.next().map(String::as_str) != Some("status") {
        return Err(USAGE.into());
    }
    let mut socket = None;
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => {}
            "--socket" => match rest.next() {
                Some(path) if !path.is_empty() && !path.starts_with("--") => {
                    socket = Some(PathBuf::from(path))
                }
                _ => return Err("--socket needs a value".into()),
            },
            _ => return Err(USAGE.into()),
        }
    }
    Ok(socket)
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let socket = match parse(args) {
        Ok(socket) => socket,
        Err(why) => return Failure::usage(format!("notchling: {why}")).report(json),
    };
    let reply = contract::connect(socket.as_deref())
        .and_then(|mut client| contract::call(&mut client, ops::DISK_STATUS, json!({})));
    let status = match reply {
        Ok(status) => status,
        Err(failure) => return failure.with_op(ops::DISK_STATUS).report(json),
    };
    let mut out = std::io::stdout().lock();
    if json {
        let _ = writeln!(out, "{status}");
    } else {
        for line in disk::status_lines(&status) {
            let _ = writeln!(out, "{line}");
        }
    }
    contract::OK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn status_takes_json_and_a_socket() {
        assert_eq!(parse(&args(&["status", "--json"])), Ok(None));
        assert_eq!(
            parse(&args(&["status", "--socket", "/tmp/s"])),
            Ok(Some(PathBuf::from("/tmp/s")))
        );
    }

    #[test]
    fn anything_else_is_a_usage_error() {
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["clean"])).is_err());
        assert!(parse(&args(&["status", "--all"])).is_err());
        assert!(parse(&args(&["status", "--socket"])).is_err());
    }
}
