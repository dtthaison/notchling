use crate::accounts::procs::Procs;
use crate::providers::usage::{GroupedGroup, GroupedUsage, UsageWindow};
use crate::providers::{HttpClient, HttpRequest, Trust};
use crate::sessions::iso::parse_iso_ms;
use regex::Regex;
use serde_json::Value;
use std::io::Read;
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

pub struct Reading {
    pub fetch: Fetch,
    pub others: Vec<(String, Snapshot)>,
}

#[derive(Clone, Copy)]
pub struct Ask<'a> {
    pub expected_email: Option<&'a str>,
    pub known: &'a [String],
    pub now: f64,
}

enum Tried {
    Got(Snapshot),
    Foreign(Option<(String, Snapshot)>),
    Down,
}

fn note(
    result: Tried,
    foreign: &mut bool,
    others: &mut Vec<(String, Snapshot)>,
) -> Option<Snapshot> {
    match result {
        Tried::Got(snapshot) => Some(snapshot),
        Tried::Foreign(other) => {
            *foreign = true;
            if let Some((email, snapshot)) = other {
                if !others.iter().any(|(e, _)| e.eq_ignore_ascii_case(&email)) {
                    others.push((email, snapshot));
                }
            }
            None
        }
        Tried::Down => None,
    }
}

const SERVERS: [(&[&str], bool); 3] = [
    (&["-f", "bin/language_server --standalone"], true),
    (&["-f", "bin/language_server_macos"], true),
    (&["-x", "agy"], false),
];

const PER_KIND: usize = 3;
const HUBS_LOOKED_AT: usize = 8;
const HUB_FILE_MAX: u64 = 4096;

#[derive(PartialEq)]
pub struct Hub {
    pub pid: String,
    pub https_port: u16,
    pub token: String,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("pid", &self.pid)
            .field("https_port", &self.https_port)
            .field("token", &"<redacted>")
            .finish()
    }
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

#[cfg(unix)]
fn trusted(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0
}

#[cfg(not(unix))]
fn trusted(_: &std::fs::Metadata) -> bool {
    true
}

fn read_hub_file(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || !trusted(&meta) || meta.len() > HUB_FILE_MAX {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(HUB_FILE_MAX + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= HUB_FILE_MAX).then_some(text)
}

fn hubs(procs: &dyn Procs, dir: &Path) -> Vec<Hub> {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return vec![];
    };
    if !meta.file_type().is_dir() || !trusted(&meta) {
        return vec![];
    }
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
        .take(HUBS_LOOKED_AT)
        .filter_map(|(_, path)| parse_hub(&read_hub_file(&path)?))
        .filter(|hub| is_language_server(procs, hub))
        .take(PER_KIND)
        .collect()
}

fn is_language_server(procs: &dyn Procs, hub: &Hub) -> bool {
    let Some(command) = procs.capture(PS, &["-o", "command=", "-p", &hub.pid], SHELL_TIMEOUT)
    else {
        return false;
    };
    let exe = command.trim().split(" --").next().unwrap_or("").trim();
    let name = exe.rsplit('/').next().unwrap_or("");
    (name == "language_server" || name.starts_with("language_server_macos"))
        && ports(procs, &hub.pid).contains(&hub.https_port)
}

pub fn fetch(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    hub_dir: &Path,
    expected_email: Option<&str>,
    now: f64,
) -> Fetch {
    let ask = Ask {
        expected_email,
        known: &[],
        now,
    };
    fetch_reading(procs, http, hub_dir, ask).fetch
}

pub fn fetch_reading(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    hub_dir: &Path,
    ask: Ask,
) -> Reading {
    let mut foreign = false;
    let mut others: Vec<(String, Snapshot)> = vec![];
    let mut tried: Vec<String> = vec![];
    for hub in hubs(procs, hub_dir) {
        let result = fetch_ports(http, &[hub.https_port], Some(&hub.token), ask);
        if let Some(snapshot) = note(result, &mut foreign, &mut others) {
            return Reading {
                fetch: Fetch::Got(snapshot),
                others,
            };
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
            let result = fetch_from(procs, http, &pid, csrf.as_deref(), ask);
            if let Some(snapshot) = note(result, &mut foreign, &mut others) {
                return Reading {
                    fetch: Fetch::Got(snapshot),
                    others,
                };
            }
        }
    }
    let fetch = if foreign {
        Fetch::Foreign
    } else {
        Fetch::Unreachable
    };
    Reading { fetch, others }
}

pub(super) fn delegate_usage(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    pid: u32,
    expected: &str,
    now: f64,
) -> Option<GroupedUsage> {
    let ask = Ask {
        expected_email: Some(expected),
        known: &[],
        now,
    };
    match fetch_from(procs, http, &pid.to_string(), None, ask) {
        Tried::Got(snapshot) => snapshot.usage,
        _ => None,
    }
}

fn pid_on_other_login(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    known_hubs: &[Hub],
    pid: u32,
    wants_token: bool,
    target: &str,
) -> bool {
    let pid_str = pid.to_string();
    let check = |ports: &[u16], csrf: Option<&str>| {
        ports
            .iter()
            .find_map(|&port| {
                let status = post(http, "GetUserStatus", port, csrf)?;
                parse_status(&status).0
            })
            .is_some_and(|email| !email.is_empty() && !email.eq_ignore_ascii_case(target))
    };
    if wants_token {
        if let Some(hub) = known_hubs.iter().find(|h| h.pid == pid_str) {
            if check(&[hub.https_port], Some(&hub.token)) {
                return true;
            }
        }
        let Some(csrf) = csrf_token(procs, &pid_str) else {
            return false;
        };
        check(&ports(procs, &pid_str), Some(&csrf))
    } else {
        check(&ports(procs, &pid_str), None)
    }
}

pub(super) fn other_logins(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    hub_dir: &Path,
    target: &str,
    app_running: bool,
    suspects: &[(u32, bool)],
) -> bool {
    let has_server = suspects.iter().any(|(_, wants_token)| *wants_token);
    let need_hubs = app_running && !has_server;
    let known_hubs = if need_hubs || has_server {
        hubs(procs, hub_dir)
    } else {
        Vec::new()
    };
    if need_hubs
        && (known_hubs.is_empty()
            || !known_hubs.iter().all(|hub| {
                post(http, "GetUserStatus", hub.https_port, Some(&hub.token))
                    .and_then(|status| parse_status(&status).0)
                    .is_some_and(|email| !email.is_empty() && !email.eq_ignore_ascii_case(target))
            }))
    {
        return false;
    }
    if !app_running && suspects.is_empty() {
        return false;
    }
    suspects.iter().all(|&(pid, wants_token)| {
        pid_on_other_login(procs, http, &known_hubs, pid, wants_token, target)
    })
}

fn fetch_from(
    procs: &dyn Procs,
    http: &dyn HttpClient,
    pid: &str,
    csrf: Option<&str>,
    ask: Ask,
) -> Tried {
    fetch_ports(http, &ports(procs, pid), csrf, ask)
}

fn fetch_ports(http: &dyn HttpClient, ports: &[u16], csrf: Option<&str>, ask: Ask) -> Tried {
    for &port in ports {
        let Some(status_data) = post(http, "GetUserStatus", port, csrf) else {
            continue;
        };
        let (email, plan) = parse_status(&status_data);
        let quota = || {
            post(http, "RetrieveUserQuotaSummary", port, csrf)
                .and_then(|d| parse_usage(&d, ask.now))
        };
        if let Some(expected) = ask.expected_email {
            if !email
                .as_deref()
                .is_some_and(|email| email.eq_ignore_ascii_case(expected))
            {
                let other = email
                    .filter(|e| ask.known.iter().any(|k| k.eq_ignore_ascii_case(e)))
                    .map(|e| {
                        (
                            e,
                            Snapshot {
                                plan,
                                usage: quota(),
                            },
                        )
                    });
                return Tried::Foreign(other);
            }
        }
        return Tried::Got(Snapshot {
            plan,
            usage: quota(),
        });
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

fn plan_title(name: &str) -> String {
    let name = name.trim();
    match name.to_lowercase().as_str() {
        "pro" | "google ai pro" => "Google AI Pro".to_string(),
        "plus" | "google ai plus" => "Google AI Plus".to_string(),
        "ultra" | "google ai ultra" => "Google AI Ultra".to_string(),
        _ => name.to_string(),
    }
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
    let named = status
        .get("planInfo")
        .and_then(|p| p.get("planName"))
        .and_then(Value::as_str)
        .map(plan_title)
        .filter(|p| !p.is_empty());
    let tier = || {
        status
            .get("userTier")
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .map(|n| n.replace("Antigravity ", "").replace(" Quota", ""))
            .filter(|p| !p.is_empty())
    };
    let plan = named.or_else(tier);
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
                    let remaining = match bucket.get("remainingFraction").and_then(Value::as_f64) {
                        Some(fraction) => fraction,
                        None if bucket.get("remainingAmount").is_none()
                            && bucket.get("resetTime").and_then(Value::as_str).is_some() =>
                        {
                            0.0
                        }
                        None => return None,
                    };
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
                    Some((
                        label.to_string(),
                        UsageWindow {
                            projected: false,
                            percent,
                            resets_at,
                        },
                    ))
                })
                .collect::<Vec<_>>();
            (!bars.is_empty()).then_some(GroupedGroup { name, bars })
        })
        .collect();
    (!out.is_empty()).then_some(GroupedUsage {
        groups: out,
        fetched: now,
        source: None,
    })
}

#[cfg(test)]
#[path = "quota_tests.rs"]
mod tests;
