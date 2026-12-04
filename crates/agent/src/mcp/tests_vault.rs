#![cfg(unix)]
use super::config::{Server, Wire};
use super::launch;
use super::stdio::{Launch, StdioWire};
use super::vault::Vault;
use notchling_engine::vault::{Kind, VaultEntry};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct FakeVault {
    pub list: Vec<VaultEntry>,
    pub env: BTreeMap<String, String>,
    pub asked: Mutex<Vec<(Vec<String>, String)>>,
}

impl Vault for FakeVault {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
        Ok(self
            .list
            .iter()
            .filter(|e| names.iter().any(|n| n.to_lowercase() == e.id()))
            .cloned()
            .collect())
    }

    fn values(
        &self,
        names: &[String],
        command: &str,
        _folder: &Path,
        _limit: Duration,
    ) -> Result<BTreeMap<String, String>, String> {
        self.asked
            .lock()
            .unwrap()
            .push((names.to_vec(), command.to_string()));
        Ok(self.env.clone())
    }
}

fn token(name: &str, var: &str) -> VaultEntry {
    let mut e = VaultEntry::new(name, Kind::Token);
    e.secret_var = var.into();
    e
}

fn login(name: &str, user: &str, pass: &str) -> VaultEntry {
    let mut e = VaultEntry::new(name, Kind::Login);
    e.user_var = user.into();
    e.secret_var = pass.into();
    e
}

fn stdio(env: &[(&str, &str)]) -> Server {
    let mut s = Server::stdio("gh", "/usr/bin/env", &[]);
    if let Wire::Stdio { env: map, .. } = &mut s.wire {
        for (k, v) in env {
            map.insert(k.to_string(), v.to_string());
        }
    }
    s
}

fn base() -> BTreeMap<String, String> {
    [("PATH".to_string(), "/usr/bin:/bin".to_string())].into()
}

#[test]
fn a_command_server_reads_the_entry_s_own_variable_names() {
    let vault = FakeVault {
        list: vec![token("gh-token", "GITHUB_PAT_X")],
        ..FakeVault::default()
    };
    let s = stdio(&[("GH_TOKEN", "${vault:gh-token}"), ("MODE", "fast")]);
    let launch =
        launch::stdio_launch(&s, &base(), Path::new("/opt/notchling"), Some(&vault)).unwrap();
    assert_eq!(launch.program, "/opt/notchling");
    assert_eq!(launch.args[..3], ["secret", "gh-token", "--"]);
    let script = &launch.args[5];
    assert!(script.contains("GH_TOKEN=\"${GITHUB_PAT_X:?"), "{script}");
    assert!(script.contains("LC_ALL=C"), "{script}");
    assert!(
        script.contains("command unset %s 2>/dev/null || :"),
        "{script}"
    );
    assert_eq!(launch.args[6..], ["mcp", "/usr/bin/env"]);
    assert_eq!(launch.env.get("MODE").map(String::as_str), Some("fast"));
    assert!(!launch.env.contains_key("GH_TOKEN"));
    let plain =
        launch::stdio_launch(&stdio(&[("A", "1")]), &base(), Path::new("/x"), None).unwrap();
    assert_eq!(plain.program, "/usr/bin/env");
}

#[test]
fn a_missing_entry_or_daemon_stops_the_launch_with_a_clear_message() {
    let s = stdio(&[("GH_TOKEN", "${vault:gh}")]);
    let none = launch::stdio_launch(&s, &base(), Path::new("/x"), None)
        .err()
        .unwrap();
    assert!(none.contains("Notchling isn't running"), "{none}");
    let empty = FakeVault::default();
    let missing = launch::stdio_launch(&s, &base(), Path::new("/x"), Some(&empty))
        .err()
        .unwrap();
    assert!(missing.contains("gh isn't in the Vault"), "{missing}");
}

#[test]
fn a_vault_variable_with_the_name_of_a_plain_key_refuses_the_launch() {
    let vault = FakeVault {
        list: vec![token("gh", "GH_TOKEN")],
        ..FakeVault::default()
    };
    let s = stdio(&[("GH_TOKEN", "plain"), ("OTHER", "${vault:gh}")]);
    let error = launch::stdio_launch(&s, &base(), Path::new("/x"), Some(&vault))
        .err()
        .unwrap();
    assert!(error.contains("GH_TOKEN"), "{error}");
    let s = stdio(&[("GH_TOKEN", "x-${vault:gh}"), ("OTHER", "${vault:gh}")]);
    assert!(launch::stdio_launch(&s, &base(), Path::new("/x"), Some(&vault)).is_err());
    let same = stdio(&[("GH_TOKEN", "${vault:gh}")]);
    assert!(launch::stdio_launch(&same, &base(), Path::new("/x"), Some(&vault)).is_ok());
}

fn run_script(launch: &Launch, vault_env: &[(&str, &str)]) -> (bool, String, String) {
    let at = launch.args.iter().position(|a| a == "--").unwrap();
    let out = std::process::Command::new(&launch.args[at + 1])
        .args(&launch.args[at + 2..])
        .env_clear()
        .envs(&launch.env)
        .envs(vault_env.iter().copied())
        .env("STRAY", "1")
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_script_passes_only_the_configured_keys_and_fails_loudly_on_an_empty_value() {
    let vault = FakeVault {
        list: vec![login("db", "DB_USER", "DB_PASS")],
        ..FakeVault::default()
    };
    let s = stdio(&[
        ("PASS", "${vault:db:password}"),
        ("WHO", "${vault:db:username}"),
        ("MODE", "fast"),
    ]);
    let launch = launch::stdio_launch(&s, &base(), Path::new("/x"), Some(&vault)).unwrap();
    let (ok, out, err) = run_script(&launch, &[("DB_USER", "ann"), ("DB_PASS", "pw-12345678")]);
    assert!(ok, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines.contains(&"PASS=pw-12345678"), "{out}");
    assert!(lines.contains(&"WHO=ann"), "{out}");
    assert!(lines.contains(&"MODE=fast"), "{out}");
    for gone in ["DB_USER=", "DB_PASS=", "STRAY="] {
        assert!(!lines.iter().any(|l| l.starts_with(gone)), "{out}");
    }
    let (ok, out, err) = run_script(&launch, &[("DB_USER", "ann"), ("DB_PASS", "")]);
    assert!(!ok, "{out}");
    assert!(out.is_empty(), "{out}");
    assert!(
        err.contains("DB_PASS") && err.contains("check db in the Vault"),
        "{err}"
    );
}

fn http(headers: &[(&str, &str)]) -> Server {
    let mut s = Server::http("w", "https://m.test/x");
    if let Wire::Http { headers: map, .. } = &mut s.wire {
        for (k, v) in headers {
            map.insert(k.to_string(), v.to_string());
        }
    }
    s
}

#[test]
fn http_headers_get_the_raw_values_and_mask_only_long_secrets() {
    let vault = FakeVault {
        list: vec![
            token("w", "W_KEY"),
            login("acct", "ACCT_U", "ACCT_P"),
            token("short", "SHORT_T"),
        ],
        env: [
            ("W_KEY", "tok-1234567890"),
            ("ACCT_U", "alice-the-user"),
            ("ACCT_P", "tok-1234567890"),
            ("SHORT_T", "abc"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
        ..FakeVault::default()
    };
    let s = http(&[
        ("Authorization", "Bearer ${vault:w}"),
        ("X-User", "${vault:acct:username}:${vault:acct:password}"),
        ("X-Short", "${vault:short}"),
        ("X-Plain", "1"),
    ]);
    let headers = launch::http_headers(&s, Some(&vault), Path::new("/w")).unwrap();
    let get = |name: &str| {
        headers
            .list
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    assert_eq!(get("Authorization"), "Bearer tok-1234567890");
    assert_eq!(get("X-User"), "alice-the-user:tok-1234567890");
    assert_eq!(get("X-Short"), "abc");
    assert_eq!(get("X-Plain"), "1");
    assert_eq!(headers.secrets, ["tok-1234567890"]);
    let asked = vault.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, ["w", "short", "acct"]);
    assert!(asked[0].1.contains("MCP server w"), "{}", asked[0].1);
}

#[test]
fn an_empty_or_multiline_header_value_or_no_daemon_is_an_error_without_the_value() {
    let entries = vec![token("w", "W_KEY")];
    let s = http(&[("Authorization", "Bearer ${vault:w}")]);
    let empty = FakeVault {
        list: entries.clone(),
        ..FakeVault::default()
    };
    let error = launch::http_headers(&s, Some(&empty), Path::new("/w"))
        .err()
        .unwrap();
    assert!(
        error.contains("Authorization") && error.contains("empty"),
        "{error}"
    );
    let broken = FakeVault {
        list: entries,
        env: [("W_KEY".to_string(), "line-one\nline-two".to_string())].into(),
        ..FakeVault::default()
    };
    let error = launch::http_headers(&s, Some(&broken), Path::new("/w"))
        .err()
        .unwrap();
    assert!(
        error.contains("line break") && !error.contains("line-one"),
        "{error}"
    );
    let error = launch::http_headers(&s, None, Path::new("/w"))
        .err()
        .unwrap();
    assert!(error.contains("Notchling isn't running"), "{error}");
    let plain = http(&[("X", "1")]);
    assert_eq!(
        launch::http_headers(&plain, None, Path::new("/w"))
            .unwrap()
            .list,
        [("X".to_string(), "1".to_string())]
    );
}

fn gone(pid: &str) -> bool {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout).trim().to_string();
    stat.is_empty() || stat.starts_with('Z')
}

#[test]
fn closing_a_server_stops_its_whole_process_group_after_a_normal_exit() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("child.pid");
    let launch = Launch {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            format!("sleep 30 & echo $! > '{}'; exec cat", pidfile.display()),
        ],
        env: base(),
    };
    let wire = StdioWire::spawn(&launch, dir.path()).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(&pidfile).map_or(true, |s| !s.ends_with('\n'))
        && Instant::now() < end
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .to_string();
    assert!(!gone(&pid));
    drop(wire);
    let end = Instant::now() + Duration::from_secs(3);
    while !gone(&pid) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone(&pid), "the background child outlived the server");
}
