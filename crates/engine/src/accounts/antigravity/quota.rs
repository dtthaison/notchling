use crate::accounts::procs::Procs;
use crate::providers::usage::{GroupedGroup, GroupedUsage, UsageWindow};
use crate::providers::{HttpClient, HttpRequest, Trust};
use crate::sessions::iso::parse_iso_ms;
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SERVICE: &str = "/exa.language_server_pb.LanguageServerService/";
const PGREP: &str = "/usr/bin/pgrep";
const PS: &str = "/bin/ps";
const LSOF: &str = "/usr/sbin/lsof";
const SHELL_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub plan: Option<String>,
    pub usage: Option<GroupedUsage>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fetch {
    Got(Snapshot),
    Foreign,
    Unreachable,
}

impl Fetch {
    pub fn snapshot(self) -> Option<Snapshot> {
        match self {
            Fetch::Got(snapshot) => Some(snapshot),
            Fetch::Foreign | Fetch::Unreachable => None,
        }
    }
}

enum Tried {
    Got(Snapshot),
    Foreign,
    Down,
}

const SERVERS: [(&[&str], bool); 3] = [
    (&["-f", "bin/language_server --standalone"], true),
    (&["-f", "bin/language_server_macos"], true),
    (&["-x", "agy"], false),
];

const PER_KIND: usize = 3;

#[derive(Debug, PartialEq)]
pub struct Hub {
    pub pid: String,
    pub https_port: u16,
    pub token: String,
}

pub fn parse_hub(text: &str) -> Option<Hub> {
    let root: Value = serde_json::from_str(text).ok()?;
    let pid = root.get("pid")?.as_u64()?.to_string();
    let https_port = u16::try_from(root.get("httpsPort")?.as_u64()?)
        .ok()
        .filter(|p| *p != 0)?;
    let token = root.get("csrfToken")?.as_str()?;
    valid_token(token).then(|| Hub {
        pid,
        https_port,
        token: token.to_string(),
    })
}

fn hubs(procs: &dyn Procs, dir: &Path) -> Vec<Hub> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("hub_") && name.ends_with(".json")
        })
        .filter_map(|e| {
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, e.path()))
        })
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files
        .into_iter()
        .filter_map(|(_, path)| parse_hub(&std::fs::read_to_string(path).ok()?))
        .filter(|hub| is_language_server(procs, &hub.pid))
        .take(PER_KIND)
        .collect()
}

fn is_language_server(procs: &dyn Procs, pid: &str) -> bool {
    procs
        .capture(PS, &["-o", "command=", "-p", pid], SHELL_TIMEOUT)
        .is_some_and(|command| command.contains("language_server"))
}

pub fn fetch(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    hub_dir: &Path,
    expected_email: Option<&str>,
    now: f64,
) -> Fetch {
    let mut foreign = false;
    let mut tried: Vec<String> = vec![];
    for hub in hubs(procs, hub_dir) {
        match fetch_ports(
            http,
            &[hub.https_port],
            Some(&hub.token),
            expected_email,
            now,
        ) {
            Tried::Got(snapshot) => return Fetch::Got(snapshot),
            Tried::Foreign => foreign = true,
            Tried::Down => {}
        }
        tried.push(hub.pid);
    }
    for (pgrep, wants_token) in SERVERS {
        let Some(out) = procs.capture(PGREP, pgrep, SHELL_TIMEOUT) else {
            continue;
        };
        for pid in parse_pids(&out).into_iter().take(PER_KIND) {
            if tried.contains(&pid) {
                continue;
            }
            let csrf = if wants_token {
                match csrf_token(procs, &pid) {
                    Some(t) => Some(t),
                    None => continue,
                }
            } else {
                None
            };
            match fetch_from(procs, http, &pid, csrf.as_deref(), expected_email, now) {
                Tried::Got(snapshot) => return Fetch::Got(snapshot),
                Tried::Foreign => foreign = true,
                Tried::Down => {}
            }
        }
    }
    if foreign {
        Fetch::Foreign
    } else {
        Fetch::Unreachable
    }
}

fn fetch_from(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    pid: &str,
    csrf: Option<&str>,
    expected_email: Option<&str>,
    now: f64,
) -> Tried {
    fetch_ports(http, &ports(procs, pid), csrf, expected_email, now)
}

fn fetch_ports(
    http: &dyn HttpClient,
    ports: &[u16],
    csrf: Option<&str>,
    expected_email: Option<&str>,
    now: f64,
) -> Tried {
    for &port in ports {
        let Some(status_data) = post(http, "GetUserStatus", port, csrf) else {
            continue;
        };
        let (email, plan) = parse_status(&status_data);
        if let Some(expected) = expected_email {
            if !email
                .as_deref()
                .is_some_and(|email| email.eq_ignore_ascii_case(expected))
            {
                return Tried::Foreign;
            }
        }
        let usage =
            post(http, "RetrieveUserQuotaSummary", port, csrf).and_then(|d| parse_usage(&d, now));
        return Tried::Got(Snapshot { plan, usage });
    }
    Tried::Down
}

pub fn parse_pid(out: &str) -> Option<String> {
    parse_pids(out).into_iter().next()
}

pub fn parse_pids(out: &str) -> Vec<String> {
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()))
        .map(String::from)
        .collect()
}

fn csrf_token(procs: &dyn Procs, pid: &str) -> Option<String> {
    let args = procs.capture(PS, &["-o", "command=", "-p", pid], SHELL_TIMEOUT)?;
    csrf_from_args(&args)
}

pub fn csrf_from_args(args: &str) -> Option<String> {
    let re = Regex::new(r"--csrf_token\s+(\S+)").ok()?;
    let token = re.captures(args)?.get(1)?.as_str();
    valid_token(token).then(|| token.to_string())
}

fn valid_token(token: &str) -> bool {
    !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn lsof_args(pid: &str) -> Vec<&str> {
    vec!["-nP", "-a", "-p", pid, "-iTCP", "-sTCP:LISTEN"]
}

fn ports(procs: &dyn Procs, pid: &str) -> Vec<u16> {
    procs
        .capture(LSOF, &lsof_args(pid), SHELL_TIMEOUT)
        .map(|out| ports_from_lsof(&out))
        .unwrap_or_default()
}

pub fn ports_from_lsof(out: &str) -> Vec<u16> {
    let Ok(re) = Regex::new(r":(\d+) \(LISTEN\)") else {
        return vec![];
    };
    let mut seen: Vec<u16> = vec![];
    for caps in re.captures_iter(out) {
        if let Some(port) = caps.get(1).and_then(|m| m.as_str().parse::<u16>().ok()) {
            if port != 0 && !seen.contains(&port) {
                seen.push(port);
            }
        }
    }
    seen.sort_unstable();
    seen
}

fn post(http: &dyn HttpClient, method: &str, port: u16, csrf: Option<&str>) -> Option<Vec<u8>> {
    let mut headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Connect-Protocol-Version".into(), "1".into()),
    ];
    if let Some(csrf) = csrf {
        headers.push(("x-codeium-csrf-token".into(), csrf.to_string()));
    }
    let request = HttpRequest {
        method: "POST",
        url: format!("https://127.0.0.1:{port}{SERVICE}{method}"),
        headers,
        body: Some(b"{}".to_vec()),
        timeout: CALL_TIMEOUT,
        trust: Trust::LoopbackSelfSigned,
    };
    let reply = http.send(&request).ok()?;
    (reply.status == 200).then_some(reply.body)
}

pub fn parse_status(data: &[u8]) -> (Option<String>, Option<String>) {
    let Ok(root) = serde_json::from_slice::<Value>(data) else {
        return (None, None);
    };
    let Some(status) = root.get("userStatus") else {
        return (None, None);
    };
    let email = status
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_string);
    let plan = status
        .get("userTier")
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .map(|n| n.replace("Antigravity ", "").replace(" Quota", ""))
        .filter(|p| !p.is_empty());
    (email, plan)
}

pub fn parse_usage(data: &[u8], now: f64) -> Option<GroupedUsage> {
    let root: Value = serde_json::from_slice(data).ok()?;
    let groups = root.get("response")?.get("groups")?.as_array()?;
    let out: Vec<GroupedGroup> = groups
        .iter()
        .filter_map(|group| {
            let name = group.get("displayName")?.as_str()?.to_string();
            let buckets = group.get("buckets")?.as_array()?;
            let bars = buckets
                .iter()
                .filter_map(|bucket| {
                    let remaining = bucket.get("remainingFraction").and_then(Value::as_f64)?;
                    let percent = ((1.0 - remaining) * 100.0).clamp(0.0, 100.0);
                    let label = if bucket.get("window").and_then(Value::as_str) == Some("weekly") {
                        "Week"
                    } else {
                        "5h"
                    };
                    let resets_at = bucket
                        .get("resetTime")
                        .and_then(Value::as_str)
                        .and_then(parse_iso_ms)
                        .map(|ms| ms as f64 / 1000.0);
                    Some((label.to_string(), UsageWindow { percent, resets_at }))
                })
                .collect::<Vec<_>>();
            (!bars.is_empty()).then_some(GroupedGroup { name, bars })
        })
        .collect();
    (!out.is_empty()).then_some(GroupedUsage {
        groups: out,
        fetched: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::procs::FakeProcs;
    use crate::providers::FakeHttp;

    const LSOF_OUT: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nlanguage_ 4242 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:50731 (LISTEN)\nlanguage_ 4242 me 13u IPv4 0x2 0t0 TCP 127.0.0.1:50730 (LISTEN)\nlanguage_ 4242 me 14u IPv6 0x3 0t0 TCP [::1]:50730 (LISTEN)\n";

    fn none() -> PathBuf {
        std::env::temp_dir().join(format!("nl-agy-no-hubs-{}", std::process::id()))
    }

    fn hub_dir(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nl-agy-hub-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        dir
    }

    const HUB: &str = r#"{"pid":7001,"httpsPort":50706,"httpPort":50707,"lsVersion":"2.38.0","csrfToken":"hub-token-1"}"#;
    const LS_NEW: &str = "/Applications/Antigravity.app/Contents/Resources/bin/language_server --standalone --subclient_type hub --https_server_port 0 --read_host_bridge_token_from_stdin\n";

    fn rig() -> FakeProcs {
        FakeProcs::new()
            .answer(
                "/usr/bin/pgrep -f bin/language_server --standalone",
                "4242\n4343\n",
            )
            .answer(
                "/bin/ps -o command= -p 4242",
                "/Applications/Antigravity.app/bin/language_server --standalone --csrf_token abc-123 --x y\n",
            )
            .answer("/usr/sbin/lsof -nP -a -p 4242 -iTCP -sTCP:LISTEN", LSOF_OUT)
    }

    const STATUS: &str = r#"{"userStatus":{"email":"a@example.com","userTier":{"name":"Antigravity Starter Quota"},"planInfo":{"planName":"Pro"}}}"#;
    const QUOTA: &str = r#"{"response":{"groups":[{"displayName":"Gemini","buckets":[
      {"window":"weekly","remainingFraction":0.75,"resetTime":"2026-11-10T00:00:00Z"},
      {"window":"fiveHour","remainingFraction":1.5},{"remainingFraction":-1}]}]}}"#;

    #[test]
    fn parses_the_pid_the_csrf_token_and_the_ports() {
        assert_eq!(parse_pid("4242\n4343\n").as_deref(), Some("4242"));
        assert_eq!(parse_pid("").as_deref(), None);
        assert_eq!(parse_pid("12 34").as_deref(), None);
        assert_eq!(
            csrf_from_args("a --csrf_token  abc-123 --b").as_deref(),
            Some("abc-123")
        );
        assert_eq!(csrf_from_args("a --csrf_token bad;token"), None);
        assert_eq!(csrf_from_args("no token here"), None);
        assert_eq!(ports_from_lsof(LSOF_OUT), vec![50730, 50731]);
        assert!(ports_from_lsof("nothing").is_empty());
    }

    #[test]
    fn lsof_is_asked_for_one_process_with_a_and_nothing_else() {
        let args = lsof_args("4242");
        assert!(
            args.contains(&"-a"),
            "without -a lsof ORs its filters and lists every listener"
        );
        let at = |s: &str| args.iter().position(|a| *a == s).unwrap();
        assert!(at("-a") < at("-p") && at("-a") < at("-iTCP"));
        assert_eq!(args[at("-p") + 1], "4242");
    }

    #[test]
    fn status_and_usage() {
        let (email, plan) = parse_status(STATUS.as_bytes());
        assert_eq!(email.as_deref(), Some("a@example.com"));
        assert_eq!(plan.as_deref(), Some("Starter"));
        assert_eq!(parse_status(b"{}"), (None, None));
        let usage = parse_usage(QUOTA.as_bytes(), 5.0).unwrap();
        let bars = &usage.groups[0].bars;
        assert_eq!(usage.groups[0].name, "Gemini");
        assert_eq!(
            (bars[0].0.as_str(), bars[0].1.percent, bars[0].1.resets_at),
            ("Week", 25.0, Some(1_794_268_800.0))
        );
        assert_eq!(
            (bars[1].0.as_str(), bars[1].1.percent),
            ("5h", 0.0),
            "clamped"
        );
        assert_eq!(bars[2].1.percent, 100.0, "clamped");
        assert!(parse_usage(b"{}", 0.0).is_none());
        assert!(parse_usage(br#"{"response":{"groups":[]}}"#, 0.0).is_none());
    }

    #[test]
    fn a_bucket_without_remaining_fraction_has_no_bar() {
        let data = br#"{"response":{"groups":[
          {"displayName":"A","buckets":[{"window":"5h"},{"window":"weekly","remainingFraction":0.5}]},
          {"displayName":"B","buckets":[{"window":"5h"}]}]}}"#;
        let usage = parse_usage(data, 5.0).unwrap();
        assert_eq!(usage.groups.len(), 1);
        assert_eq!(usage.groups[0].name, "A");
        assert_eq!(usage.groups[0].bars.len(), 1);
        assert_eq!(usage.groups[0].bars[0].0, "Week");
        let only = br#"{"response":{"groups":[{"displayName":"B","buckets":[{"window":"5h"}]}]}}"#;
        assert!(parse_usage(only, 5.0).is_none());
    }

    #[test]
    fn a_status_without_an_email_is_refused_when_one_is_expected() {
        let procs = rig();
        let http = FakeHttp::new();
        http.ok(200, r#"{"userStatus":{}}"#);
        http.ok(200, QUOTA);
        assert_eq!(
            fetch(&procs, &http, &none(), Some("a@example.com"), 9.0),
            Fetch::Foreign
        );
    }

    #[test]
    fn no_server_is_unreachable_not_foreign() {
        let procs = FakeProcs::new();
        let http = FakeHttp::new();
        assert_eq!(
            fetch(&procs, &http, &none(), Some("a@example.com"), 9.0),
            Fetch::Unreachable
        );
    }

    #[test]
    fn the_email_compare_ignores_case() {
        let procs = rig();
        let http = FakeHttp::new();
        http.ok(200, STATUS);
        http.ok(200, QUOTA);
        assert!(fetch(&procs, &http, &none(), Some("A@Example.COM"), 9.0)
            .snapshot()
            .is_some());
    }

    #[test]
    fn fetch_calls_each_port_with_the_csrf_header_over_loopback_only() {
        let procs = rig();
        let http = FakeHttp::new();
        http.push(Err("closed".into()));
        http.ok(200, STATUS);
        http.ok(200, QUOTA);
        let snap = fetch(&procs, &http, &none(), Some("a@example.com"), 9.0)
            .snapshot()
            .unwrap();
        assert_eq!(snap.plan.as_deref(), Some("Starter"));
        assert_eq!(snap.usage.unwrap().fetched, 9.0);
        let reqs = http.requests();
        assert_eq!(reqs.len(), 3);
        assert_eq!(
            reqs[0].url,
            "https://127.0.0.1:50730/exa.language_server_pb.LanguageServerService/GetUserStatus"
        );
        assert!(
            reqs[1].url.starts_with("https://127.0.0.1:50731/")
                && reqs[1].url.ends_with("GetUserStatus")
        );
        assert!(reqs[2].url.ends_with("RetrieveUserQuotaSummary"));
        for r in &reqs {
            assert_eq!(r.trust, Trust::LoopbackSelfSigned);
            assert_eq!(r.method, "POST");
            assert_eq!(r.body.as_deref(), Some(&b"{}"[..]));
            assert!(r
                .headers
                .contains(&("x-codeium-csrf-token".into(), "abc-123".into())));
            assert!(r
                .headers
                .contains(&("Connect-Protocol-Version".into(), "1".into())));
        }
        assert!(!format!("{reqs:?}").contains("abc-123"));
    }

    #[test]
    fn it_skips_the_round_while_antigravity_is_on_another_account() {
        let procs = rig();
        let http = FakeHttp::new();
        http.ok(200, STATUS);
        assert_eq!(
            fetch(
                &procs,
                &http,
                &none(),
                Some("someone-else@example.com"),
                0.0
            ),
            Fetch::Foreign
        );
        assert_eq!(http.calls(), 1, "no usage call after the mismatch");
    }

    const AGY_QUOTA: &str = include_str!("testdata/agy-quota.json");
    const IDE_PGREP: &str = "/usr/bin/pgrep -f bin/language_server_macos";
    const AGY_PGREP: &str = "/usr/bin/pgrep -x agy";
    const AGY_LSOF: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nagy 777 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:55483 (LISTEN)\nagy 777 me 13u IPv4 0x2 0t0 TCP 127.0.0.1:55484 (LISTEN)\n";

    fn agy_only() -> FakeProcs {
        FakeProcs::new()
            .answer(AGY_PGREP, "777\n778\n")
            .answer("/usr/sbin/lsof -nP -a -p 777 -iTCP -sTCP:LISTEN", AGY_LSOF)
    }

    #[test]
    fn the_agy_cli_answers_without_a_token() {
        let procs = agy_only();
        let http = FakeHttp::new();
        http.ok(200, STATUS);
        http.ok(200, AGY_QUOTA);
        let snap = fetch(&procs, &http, &none(), Some("a@example.com"), 1.0)
            .snapshot()
            .unwrap();
        let usage = snap.usage.unwrap();
        let names: Vec<&str> = usage.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            names,
            ["Gemini Models", "Claude and GPT models", "Gemini 4 Argon"]
        );
        let bars: Vec<&str> = usage.groups[0].bars.iter().map(|b| b.0.as_str()).collect();
        assert_eq!(bars, ["Week", "5h"]);
        assert_eq!(usage.groups[0].bars[0].1.percent, 0.0);
        let reqs = http.requests();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].url.starts_with("https://127.0.0.1:55483/"));
        for r in &reqs {
            assert_eq!(r.trust, Trust::LoopbackSelfSigned);
            assert!(
                !r.headers.iter().any(|(k, _)| k == "x-codeium-csrf-token"),
                "agy takes no token, and no other server's goes to it"
            );
        }
        assert!(
            !procs
                .calls()
                .iter()
                .any(|c| format!("{c:?}").contains("/bin/ps")),
            "agy's command line isn't read for a token"
        );
    }

    #[test]
    fn the_ide_server_is_found_with_its_token() {
        let procs = FakeProcs::new()
            .answer(IDE_PGREP, "28025\n")
            .answer(
                "/bin/ps -o command= -p 28025",
                "/Applications/Antigravity IDE.app/Contents/Resources/app/extensions/antigravity/bin/language_server_macos_arm --csrf_token ide-1 --subclient_type ide\n",
            )
            .answer("/usr/sbin/lsof -nP -a -p 28025 -iTCP -sTCP:LISTEN", LSOF_OUT);
        let http = FakeHttp::new();
        http.ok(200, STATUS);
        http.ok(200, QUOTA);
        assert!(fetch(&procs, &http, &none(), None, 0.0)
            .snapshot()
            .unwrap()
            .usage
            .is_some());
        assert!(http.requests()[0]
            .headers
            .contains(&("x-codeium-csrf-token".into(), "ide-1".into())));
    }

    #[test]
    fn a_server_not_signed_in_or_on_another_account_falls_through_to_agy() {
        let procs = FakeProcs::new()
            .answer(IDE_PGREP, "28025\n")
            .answer("/bin/ps -o command= -p 28025", "x --csrf_token ide-1\n")
            .answer(
                "/usr/sbin/lsof -nP -a -p 28025 -iTCP -sTCP:LISTEN",
                LSOF_OUT,
            )
            .answer(AGY_PGREP, "777\n")
            .answer("/usr/sbin/lsof -nP -a -p 777 -iTCP -sTCP:LISTEN", AGY_LSOF);
        let http = FakeHttp::new();
        http.ok(500, r#"{"code":"unknown"}"#);
        http.ok(200, r#"{"userStatus":{"email":"other@example.com"}}"#);
        http.ok(200, STATUS);
        http.ok(200, AGY_QUOTA);
        let snap = fetch(&procs, &http, &none(), Some("a@example.com"), 0.0)
            .snapshot()
            .unwrap();
        assert_eq!(snap.usage.unwrap().groups.len(), 3);
        let reqs = http.requests();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[2].url.contains(":55483/"));
    }

    #[test]
    fn several_pids_are_read_in_order() {
        assert_eq!(parse_pids("1\n\n22\nnope\n333\n"), ["1", "22", "333"]);
        assert!(parse_pids("").is_empty());
    }

    #[test]
    fn no_server_no_token_or_no_port_means_no_limits_and_no_request() {
        let http = FakeHttp::new();
        assert!(fetch(&FakeProcs::new(), &http, &none(), None, 0.0) == Fetch::Unreachable);
        let no_token = FakeProcs::new()
            .answer(
                "/usr/bin/pgrep -f bin/language_server --standalone",
                "4242\n",
            )
            .answer(
                "/bin/ps -o command= -p 4242",
                "language_server --standalone\n",
            );
        assert!(fetch(&no_token, &http, &none(), None, 0.0) == Fetch::Unreachable);
        let no_ports = FakeProcs::new()
            .answer(
                "/usr/bin/pgrep -f bin/language_server --standalone",
                "4242\n",
            )
            .answer("/bin/ps -o command= -p 4242", "x --csrf_token t1\n");
        assert!(fetch(&no_ports, &http, &none(), None, 0.0) == Fetch::Unreachable);
        assert_eq!(http.calls(), 0);
    }

    #[test]
    fn a_hub_file_gives_the_port_and_token_of_a_server_with_no_token_in_its_arguments() {
        let dir = hub_dir("ok", &[("hub_50707.json", HUB)]);
        let procs = FakeProcs::new().answer("/bin/ps -o command= -p 7001", LS_NEW);
        let http = FakeHttp::new();
        http.ok(200, STATUS);
        http.ok(200, QUOTA);
        let snap = fetch(&procs, &http, &dir, Some("a@example.com"), 9.0)
            .snapshot()
            .unwrap();
        assert_eq!(snap.plan.as_deref(), Some("Starter"));
        assert_eq!(snap.usage.unwrap().fetched, 9.0);
        let reqs = http.requests();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].url.starts_with("https://127.0.0.1:50706/"));
        assert!(reqs[0].url.ends_with("GetUserStatus"));
        assert!(reqs[1].url.ends_with("RetrieveUserQuotaSummary"));
        for r in &reqs {
            assert_eq!(r.trust, Trust::LoopbackSelfSigned);
            assert!(r
                .headers
                .contains(&("x-codeium-csrf-token".into(), "hub-token-1".into())));
        }
        assert!(!format!("{reqs:?}").contains("hub-token-1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hub_file_of_a_process_that_is_gone_or_not_a_language_server_is_not_used() {
        let dir = hub_dir("dead", &[("hub_50707.json", HUB)]);
        let http = FakeHttp::new();
        assert_eq!(
            fetch(&FakeProcs::new(), &http, &dir, None, 0.0),
            Fetch::Unreachable
        );
        let reused = FakeProcs::new().answer("/bin/ps -o command= -p 7001", "/bin/zsh -l\n");
        assert_eq!(fetch(&reused, &http, &dir, None, 0.0), Fetch::Unreachable);
        assert_eq!(http.calls(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_hub_file_is_skipped() {
        for bad in [
            "",
            "{}",
            r#"{"pid":7001,"httpsPort":0,"csrfToken":"t"}"#,
            r#"{"pid":7001,"httpsPort":70000,"csrfToken":"t"}"#,
            r#"{"pid":7001,"httpsPort":5,"csrfToken":"bad token;"}"#,
            r#"{"pid":7001,"httpsPort":5,"csrfToken":""}"#,
            r#"{"pid":"7001","httpsPort":5,"csrfToken":"t"}"#,
        ] {
            assert_eq!(parse_hub(bad), None, "{bad}");
        }
        assert_eq!(
            parse_hub(HUB),
            Some(Hub {
                pid: "7001".into(),
                https_port: 50706,
                token: "hub-token-1".into()
            })
        );
    }

    #[test]
    fn a_hub_server_on_another_account_is_foreign_and_is_not_asked_twice() {
        let dir = hub_dir("foreign", &[("hub_50707.json", HUB), ("notes.txt", "x")]);
        let procs = FakeProcs::new()
            .answer("/bin/ps -o command= -p 7001", LS_NEW)
            .answer(
                "/usr/bin/pgrep -f bin/language_server --standalone",
                "7001\n",
            );
        let http = FakeHttp::new();
        http.ok(200, r#"{"userStatus":{"email":"other@example.com"}}"#);
        assert_eq!(
            fetch(&procs, &http, &dir, Some("a@example.com"), 0.0),
            Fetch::Foreign
        );
        assert_eq!(http.calls(), 1);
        assert!(
            !procs
                .calls()
                .iter()
                .any(|c| format!("{c:?}").contains("lsof")),
            "the pid the hub file named is not found a second way"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_newest_hub_file_is_asked_first() {
        let old = r#"{"pid":7002,"httpsPort":50001,"csrfToken":"old-token"}"#;
        let dir = hub_dir("order", &[("hub_1.json", old)]);
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(dir.join("hub_50707.json"), HUB).unwrap();
        let procs = FakeProcs::new()
            .answer("/bin/ps -o command= -p 7001", LS_NEW)
            .answer("/bin/ps -o command= -p 7002", LS_NEW);
        let http = FakeHttp::new();
        http.ok(200, STATUS);
        http.ok(200, QUOTA);
        assert!(fetch(&procs, &http, &dir, None, 0.0).snapshot().is_some());
        assert!(http.requests()[0].url.contains(":50706/"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_remaining_fraction_is_zero_percent_used() {
        let data = br#"{"response":{"groups":[
          {"displayName":"Gemini Models","buckets":[
            {"window":"weekly","remainingFraction":1,"resetTime":"2026-11-18T12:55:01Z"},
            {"window":"5h","remainingFraction":1}]},
          {"displayName":"Claude and GPT models","buckets":[
            {"window":"weekly","remainingFraction":0},
            {"window":"5h","remainingFraction":0.25}]}]}}"#;
        let usage = parse_usage(data, 5.0).unwrap();
        let percent = |g: usize, b: usize| usage.groups[g].bars[b].1.percent;
        assert_eq!((percent(0, 0), percent(0, 1)), (0.0, 0.0));
        assert_eq!((percent(1, 0), percent(1, 1)), (100.0, 75.0));
    }
}
