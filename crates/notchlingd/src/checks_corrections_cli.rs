use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

pub const USAGE: &str = "Usage: notchling checks corrections [<path>] [--json] [--socket <path>]\n       notchling checks corrections on|off <path> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       on asks the user on a card and needs --reason; off applies at once";

#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Read { body: Value },
    Set { on: bool, body: Value },
}

fn absolute(word: &str, cwd: &Path) -> String {
    let path = Path::new(word);
    if path.is_absolute() {
        path.display().to_string()
    } else {
        cwd.join(path).display().to_string()
    }
}

pub fn parse(args: &[String], cwd: &Path) -> Result<(Parsed, Scanned), String> {
    let scanned = scan_with_flags(args, USAGE, &[], &[])?;
    let mut words = scanned.words.iter();
    let first = words.next().map(String::as_str);
    let parsed = match first {
        Some(word @ ("on" | "off")) => {
            let on = word == "on";
            let path = words.next().ok_or_else(|| USAGE.to_string())?;
            if on && scanned.flags.reason.as_deref().is_none_or(str::is_empty) {
                return Err(USAGE.to_string());
            }
            let mut body =
                json!({"path": absolute(path, cwd), "on": on, "consent": consent_of(&scanned)});
            if scanned.flags.dry_run {
                body["dryRun"] = json!(true);
            }
            Parsed::Set { on, body }
        }
        other => Parsed::Read {
            body: json!({"path": other
                .map(|p| absolute(p, cwd))
                .unwrap_or_else(|| cwd.display().to_string())}),
        },
    };
    if words.next().is_some() {
        return Err(USAGE.to_string());
    }
    Ok((parsed, scanned))
}

fn row_text(row: &Value) -> Vec<String> {
    let num = |key: &str| row[key].as_u64().unwrap_or(0);
    let state = if row["on"] == json!(true) {
        t::settings::checks_corrections_on()
    } else {
        t::settings::checks_corrections_off()
    };
    let mut lines = vec![t::settings::checks_corrections_line(
        row["path"].as_str().unwrap_or("?"),
        state,
        num("readToday"),
        num("cap"),
        num("found"),
    )];
    lines.push(match row["reader"].as_str() {
        Some(reader) => t::settings::checks_corrections_reader(reader),
        None => t::settings::checks_corrections_no_reader().to_string(),
    });
    let unread: Vec<&str> = row["notScanned"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !unread.is_empty() {
        lines.push(t::settings::checks_corrections_not_read(&unread.join(", ")));
    }
    if row["readerChanged"] == json!(true) {
        lines.push(t::settings::checks_corrections_reader_changed(
            row["approvedReader"].as_str().unwrap_or("?"),
        ));
    }
    if let Some(error) = row["lastError"].as_str() {
        lines.push(t::settings::checks_corrections_error(error));
    }
    lines
}

pub fn text_for(reply: &Value) -> String {
    let rows = reply["corrections"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return t::settings::checks_corrections_none().to_string();
    }
    rows.iter()
        .flat_map(row_text)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn done_text(on: bool) -> &'static str {
    if on {
        t::settings::checks_corrections_done_on()
    } else {
        t::settings::checks_corrections_done_off()
    }
}

pub fn run(args: &[String]) -> i32 {
    let json_out = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (parsed, scanned) = match parse(args, &cwd) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json_out),
    };
    let body = match parsed {
        Parsed::Set { on, body } => {
            return through_card(
                ops::CHECKS_CORRECTIONS_REQUEST_SET,
                body,
                &scanned,
                USAGE,
                move |_, _| done_text(on).to_string(),
            );
        }
        Parsed::Read { body } => body,
    };
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json_out),
    };
    match contract::call(&mut client, ops::CHECKS_CORRECTIONS, body) {
        Ok(reply) => {
            let shown = if scanned.json {
                contract::pretty(&reply)
            } else {
                text_for(&reply)
            };
            let _ = writeln!(std::io::stdout(), "{shown}");
            contract::OK
        }
        Err(failure) => failure.report(json_out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Parsed, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        parse(&args, Path::new("/work")).map(|(parsed, _)| parsed)
    }

    #[test]
    fn a_bare_command_reads_the_folder_it_runs_in() {
        assert_eq!(
            p(&[]).unwrap(),
            Parsed::Read {
                body: json!({"path": "/work"})
            }
        );
        assert_eq!(
            p(&["sub", "--json"]).unwrap(),
            Parsed::Read {
                body: json!({"path": Path::new("/work").join("sub").to_string_lossy()})
            }
        );
        assert!(p(&["/a", "/b"]).is_err());
    }

    #[test]
    fn on_needs_a_path_and_a_reason() {
        assert!(p(&["on"]).is_err());
        assert!(p(&["on", "/p"]).is_err());
        let parsed = p(&[
            "on",
            "/p",
            "--reason",
            "repeats",
            "--key",
            "k1",
            "--dry-run",
        ])
        .unwrap();
        assert_eq!(
            parsed,
            Parsed::Set {
                on: true,
                body: json!({"path": "/p", "on": true, "consent": {"reason": "repeats", "key": "k1"}, "dryRun": true})
            }
        );
        let parsed = p(&["off", "rel"]).unwrap();
        assert_eq!(
            parsed,
            Parsed::Set {
                on: false,
                body: json!({"path": Path::new("/work").join("rel").to_string_lossy(), "on": false, "consent": {}})
            }
        );
        assert!(p(&["off", "/p", "/q"]).is_err());
        assert!(p(&["on", "/p", "--reason", "x", "--bogus"]).is_err());
    }

    #[test]
    fn text_comes_from_the_locale() {
        assert_eq!(
            text_for(&json!({"corrections": []})),
            t::settings::checks_corrections_none()
        );
        let row = json!({"path": "/p", "on": true, "readToday": 10, "cap": 40, "found": 2, "lastError": "no pick", "reader": "Codex (m)", "notScanned": ["Antigravity"]});
        let text = text_for(&json!({"corrections": [row]}));
        assert!(text.contains(&t::settings::checks_corrections_line(
            "/p",
            t::settings::checks_corrections_on(),
            10u64,
            40u64,
            2u64
        )));
        assert!(text.contains(&t::settings::checks_corrections_error("no pick")));
        assert!(text.contains(&t::settings::checks_corrections_reader("Codex (m)")));
        assert!(text.contains(&t::settings::checks_corrections_not_read("Antigravity")));
        let bare = json!({"corrections": [{"path": "/p", "on": false}]});
        assert!(text_for(&bare).contains(t::settings::checks_corrections_no_reader()));
        assert_ne!(done_text(true), done_text(false));
    }
}
