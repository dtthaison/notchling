use super::*;
use crate::accounts::procs::FakeProcs;
use crate::providers::FakeHttp;

const LSOF_OUT: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nlanguage_ 4242 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:50731 (LISTEN)\nlanguage_ 4242 me 13u IPv4 0x2 0t0 TCP 127.0.0.1:50730 (LISTEN)\nlanguage_ 4242 me 14u IPv6 0x3 0t0 TCP [::1]:50730 (LISTEN)\n";

fn none() -> PathBuf {
    PathBuf::from("/nonexistent/nl-agy-no-hubs")
}

struct Dir(PathBuf);

impl Dir {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_mode(_: &std::path::Path, _: u32) {}

fn hub_dir(tag: &str, files: &[(&str, &str)]) -> Dir {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-agy-hub-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    set_mode(&dir, 0o700);
    let dir = Dir(dir);
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        set_mode(&path, 0o600);
    }
    dir
}

const HUB: &str = r#"{"pid":7001,"httpsPort":50706,"httpPort":50707,"lsVersion":"2.38.0","csrfToken":"hub-token-1"}"#;
const LSOF_HUB: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nlanguage_ 7001 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:50706 (LISTEN)\n";
const LSOF_HUB_CMD: &str = "/usr/sbin/lsof -nP -a -p 7001 -iTCP -sTCP:LISTEN";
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
    assert_eq!(plan.as_deref(), Some("Google AI Pro"));
    assert_eq!(parse_status(b"{}"), (None, None));
    let plan_of = |json: &str| parse_status(json.as_bytes()).1;
    assert_eq!(
        plan_of(r#"{"userStatus":{"userTier":{"name":"Antigravity Starter Quota"}}}"#).as_deref(),
        Some("Starter")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"userTier":{"name":"Antigravity Starter Quota"},"planInfo":{"planName":""}}}"#).as_deref(),
        Some("Starter")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"planInfo":{"planName":"Google AI Ultra"}}}"#).as_deref(),
        Some("Google AI Ultra")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"planInfo":{"planName":"Ultra"}}}"#).as_deref(),
        Some("Google AI Ultra")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"planInfo":{"planName":"Teams"}}}"#).as_deref(),
        Some("Teams")
    );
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
    assert_eq!(snap.plan.as_deref(), Some("Google AI Pro"));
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
    let procs = FakeProcs::new()
        .answer("/bin/ps -o command= -p 7001", LS_NEW)
        .answer(LSOF_HUB_CMD, LSOF_HUB);
    let http = FakeHttp::new();
    http.ok(200, STATUS);
    http.ok(200, QUOTA);
    let snap = fetch(&procs, &http, dir.path(), Some("a@example.com"), 9.0)
        .snapshot()
        .unwrap();
    assert_eq!(snap.plan.as_deref(), Some("Google AI Pro"));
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
}

#[test]
fn a_hub_file_of_a_process_that_is_gone_or_not_a_language_server_is_not_used() {
    let dir = hub_dir("dead", &[("hub_50707.json", HUB)]);
    let http = FakeHttp::new();
    assert_eq!(
        fetch(&FakeProcs::new(), &http, dir.path(), None, 0.0),
        Fetch::Unreachable
    );
    let reused = FakeProcs::new()
        .answer("/bin/ps -o command= -p 7001", "/bin/zsh -l\n")
        .answer(LSOF_HUB_CMD, LSOF_HUB);
    assert_eq!(
        fetch(&reused, &http, dir.path(), None, 0.0),
        Fetch::Unreachable
    );
    assert_eq!(http.calls(), 0);
}

fn live() -> FakeProcs {
    FakeProcs::new()
        .answer("/bin/ps -o command= -p 7001", LS_NEW)
        .answer(LSOF_HUB_CMD, LSOF_HUB)
}

#[test]
fn only_the_server_executable_counts_not_a_word_in_the_command_line() {
    let dir = hub_dir("name", &[("hub_50707.json", HUB)]);
    for command in [
        "/usr/bin/vim /tmp/language_server.txt\n",
        "/bin/zsh -c language_server\n",
        "/opt/language_server_tools/bin/helper --standalone\n",
    ] {
        let procs = FakeProcs::new()
            .answer("/bin/ps -o command= -p 7001", command)
            .answer(LSOF_HUB_CMD, LSOF_HUB);
        assert!(hubs(&procs, dir.path()).is_empty(), "{command}");
    }
    for command in [
        "/Applications/Antigravity.app/bin/language_server_macos --standalone\n",
        "/Applications/My Apps/Antigravity.app/bin/language_server\n",
    ] {
        let procs = FakeProcs::new()
            .answer("/bin/ps -o command= -p 7001", command)
            .answer(LSOF_HUB_CMD, LSOF_HUB);
        assert_eq!(hubs(&procs, dir.path()).len(), 1, "{command}");
    }
}

#[test]
fn a_port_the_pid_does_not_listen_on_gets_no_token() {
    let dir = hub_dir("port", &[("hub_50707.json", HUB)]);
    let http = FakeHttp::new();
    let elsewhere = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nlanguage_ 7001 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:50999 (LISTEN)\n";
    for lsof in [elsewhere, ""] {
        let procs = FakeProcs::new()
            .answer("/bin/ps -o command= -p 7001", LS_NEW)
            .answer(LSOF_HUB_CMD, lsof);
        assert_eq!(
            fetch(&procs, &http, dir.path(), None, 0.0),
            Fetch::Unreachable
        );
    }
    let no_lsof = FakeProcs::new().answer("/bin/ps -o command= -p 7001", LS_NEW);
    assert_eq!(
        fetch(&no_lsof, &http, dir.path(), None, 0.0),
        Fetch::Unreachable
    );
    assert_eq!(http.calls(), 0);
}

#[cfg(unix)]
#[test]
fn a_hub_file_that_is_a_symlink_is_not_read() {
    use std::os::unix::fs::symlink;
    let dir = hub_dir("link", &[("real.txt", HUB)]);
    symlink(
        dir.path().join("real.txt"),
        dir.path().join("hub_50707.json"),
    )
    .unwrap();
    assert!(hubs(&live(), dir.path()).is_empty());
}

#[cfg(unix)]
#[test]
fn a_hub_file_others_can_write_is_not_read() {
    let dir = hub_dir("writable", &[("hub_50707.json", HUB)]);
    let path = dir.path().join("hub_50707.json");
    assert_eq!(hubs(&live(), dir.path()).len(), 1);
    for mode in [0o620, 0o602, 0o666] {
        set_mode(&path, mode);
        assert!(hubs(&live(), dir.path()).is_empty(), "{mode:o}");
    }
}

#[test]
fn an_oversize_hub_file_is_skipped() {
    let big = format!(
        "{},\"pad\":\"{}\"}}",
        HUB.trim_end_matches('}'),
        "x".repeat(5000)
    );
    let dir = hub_dir("big", &[("hub_50707.json", &big)]);
    assert!(hubs(&live(), dir.path()).is_empty());
    assert!(parse_hub(&big).is_some());
}

#[cfg(unix)]
#[test]
fn a_hub_directory_others_can_write_or_that_is_a_link_is_not_used() {
    use std::os::unix::fs::symlink;
    let dir = hub_dir("dir", &[("hub_50707.json", HUB)]);
    assert_eq!(hubs(&live(), dir.path()).len(), 1);
    set_mode(dir.path(), 0o770);
    assert!(hubs(&live(), dir.path()).is_empty());
    set_mode(dir.path(), 0o700);
    let outer = hub_dir("outer", &[]);
    let link = outer.path().join("daemon");
    symlink(dir.path(), &link).unwrap();
    assert!(hubs(&live(), &link).is_empty());
}

#[test]
fn only_the_newest_eight_hub_files_are_looked_at() {
    let dir = hub_dir("many", &[]);
    let old = r#"{"pid":7002,"httpsPort":50001,"csrfToken":"old-token"}"#;
    std::fs::write(dir.path().join("hub_1.json"), old).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    for n in 0..8 {
        let dead = format!(
            r#"{{"pid":{},"httpsPort":50002,"csrfToken":"t"}}"#,
            8000 + n
        );
        std::fs::write(dir.path().join(format!("hub_dead{n}.json")), dead).unwrap();
    }
    let procs = FakeProcs::new()
        .answer("/bin/ps -o command= -p 7002", LS_NEW)
        .answer(
            "/usr/sbin/lsof -nP -a -p 7002 -iTCP -sTCP:LISTEN",
            ":50001 (LISTEN)",
        );
    assert!(hubs(&procs, dir.path()).is_empty());
    let asked = procs
        .calls()
        .iter()
        .filter(|c| format!("{c:?}").contains("/bin/ps"))
        .count();
    assert_eq!(asked, 8);
}

#[test]
fn a_hub_prints_without_its_token() {
    let hub = parse_hub(HUB).unwrap();
    let shown = format!("{hub:?}");
    assert!(!shown.contains("hub-token-1"), "{shown}");
    assert!(shown.contains("7001"));
}

#[test]
fn a_used_up_bucket_has_no_fraction_but_still_a_bar_at_full() {
    let data = br#"{"response":{"groups":[{"displayName":"Gemini","buckets":[
      {"bucketId":"a","window":"weekly","resetTime":"2026-11-18T12:55:01Z"},
      {"bucketId":"b","window":"5h","remainingFraction":0.5,"resetTime":"2026-11-18T05:00:00Z"},
      {"bucketId":"c","window":"5h","remainingAmount":3}]}]}}"#;
    let usage = parse_usage(data, 5.0).unwrap();
    let bars = &usage.groups[0].bars;
    assert_eq!(bars.len(), 2);
    assert_eq!(bars[0].0, "Week");
    assert_eq!(bars[0].1.percent, 100.0);
    assert!(bars[0].1.resets_at.is_some());
    assert_eq!(bars[1].1.percent, 50.0);
}

#[test]
fn a_reset_time_that_is_not_a_string_or_a_remaining_amount_is_no_bar() {
    let data = br#"{"response":{"groups":[{"displayName":"Gemini","buckets":[
      {"window":"weekly","resetTime":null},
      {"window":"5h","resetTime":"2026-11-18T05:00:00Z","remainingAmount":0},
      {"window":"5h","resetTime":7}]}]}}"#;
    assert!(parse_usage(data, 5.0).is_none());
}

#[test]
fn a_disabled_bucket_is_skipped_unless_it_has_a_fraction_or_a_reset_time_and_no_value() {
    let data = br#"{"response":{"groups":[{"displayName":"Gemini","buckets":[
      {"window":"weekly","disabled":true},
      {"window":"5h","disabled":true,"remainingFraction":0.9},
      {"window":"5h","disabled":false}]}]}}"#;
    let usage = parse_usage(data, 5.0).unwrap();
    let bars = &usage.groups[0].bars;
    assert_eq!(bars.len(), 1);
    assert!((bars[0].1.percent - 10.0).abs() < 1e-9);
    let only = br#"{"response":{"groups":[{"displayName":"B","buckets":[{"window":"weekly","disabled":true}]}]}}"#;
    assert!(parse_usage(only, 5.0).is_none());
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
        .answer(LSOF_HUB_CMD, LSOF_HUB)
        .answer(
            "/usr/bin/pgrep -f bin/language_server --standalone",
            "7001\n",
        );
    let http = FakeHttp::new();
    http.ok(200, r#"{"userStatus":{"email":"other@example.com"}}"#);
    assert_eq!(
        fetch(&procs, &http, dir.path(), Some("a@example.com"), 0.0),
        Fetch::Foreign
    );
    assert_eq!(http.calls(), 1);
    let lsofs = procs
        .calls()
        .iter()
        .filter(|c| format!("{c:?}").contains("lsof"))
        .count();
    assert_eq!(
        lsofs, 1,
        "the pid the hub file named is not found a second way"
    );
}

#[test]
fn the_newest_hub_file_is_asked_first() {
    let old = r#"{"pid":7002,"httpsPort":50001,"csrfToken":"old-token"}"#;
    let dir = hub_dir("order", &[("hub_1.json", old)]);
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(dir.path().join("hub_50707.json"), HUB).unwrap();
    let procs = FakeProcs::new()
        .answer("/bin/ps -o command= -p 7001", LS_NEW)
        .answer(LSOF_HUB_CMD, LSOF_HUB)
        .answer("/bin/ps -o command= -p 7002", LS_NEW)
        .answer(
            "/usr/sbin/lsof -nP -a -p 7002 -iTCP -sTCP:LISTEN",
            ":50001 (LISTEN)",
        );
    let http = FakeHttp::new();
    http.ok(200, STATUS);
    http.ok(200, QUOTA);
    assert!(fetch(&procs, &http, dir.path(), None, 0.0)
        .snapshot()
        .is_some());
    assert!(http.requests()[0].url.contains(":50706/"));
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

#[test]
fn plan_names_are_canonical_whatever_the_case_or_padding() {
    let plan_of = |name: &str| {
        let json = serde_json::json!({"userStatus": {"planInfo": {"planName": name}}});
        parse_status(json.to_string().as_bytes()).1
    };
    for (input, want) in [
        ("Pro", "Google AI Pro"),
        ("pro", "Google AI Pro"),
        ("PRO", "Google AI Pro"),
        ("  Pro  ", "Google AI Pro"),
        ("Plus", "Google AI Plus"),
        ("plus", "Google AI Plus"),
        ("PLUS", "Google AI Plus"),
        (" Plus ", "Google AI Plus"),
        ("Ultra", "Google AI Ultra"),
        ("ultra", "Google AI Ultra"),
        ("ULTRA", "Google AI Ultra"),
        ("  ultra", "Google AI Ultra"),
        ("google ai pro", "Google AI Pro"),
        ("GOOGLE AI ULTRA", "Google AI Ultra"),
        ("Teams", "Teams"),
    ] {
        assert_eq!(plan_of(input).as_deref(), Some(want), "{input:?}");
    }
}

#[test]
fn the_plan_info_name_wins_over_the_user_tier_name() {
    let plan_of = |json: &str| parse_status(json.as_bytes()).1;
    assert_eq!(
        plan_of(r#"{"userStatus":{"userTier":{"name":"Antigravity Starter Quota"},"planInfo":{"planName":"Plus"}}}"#).as_deref(),
        Some("Google AI Plus")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"userTier":{"name":"Antigravity Pro Quota"},"planInfo":{"planName":"Ultra"}}}"#).as_deref(),
        Some("Google AI Ultra")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"userTier":{"name":"Antigravity Starter Quota"},"planInfo":{"planName":"Pro"}}}"#).as_deref(),
        Some("Google AI Pro")
    );
    assert_eq!(
        plan_of(r#"{"userStatus":{"userTier":{"name":"Antigravity Starter Quota"}}}"#).as_deref(),
        Some("Starter")
    );
}

#[test]
fn the_status_email_is_compared_to_the_expected_one_ignoring_case() {
    let http = FakeHttp::new();
    http.push(Err("closed".into()));
    http.ok(200, STATUS);
    http.ok(200, QUOTA);
    let snap = fetch(&rig(), &http, &none(), Some("A@EXAMPLE.com"), 9.0)
        .snapshot()
        .unwrap();
    assert_eq!(snap.plan.as_deref(), Some("Google AI Pro"));
}

#[test]
fn an_agy_that_pgrep_does_not_list_keeps_the_login_in_use() {
    let procs = FakeProcs::new()
        .answer(AGY_PGREP, "777\n779\n")
        .answer("/usr/sbin/lsof -nP -a -p 777 -iTCP -sTCP:LISTEN", AGY_LSOF)
        .answer("/usr/sbin/lsof -nP -a -p 779 -iTCP -sTCP:LISTEN", AGY_LSOF);
    for (suspects, want) in [
        (&[(777u32, false)][..], true),
        (&[(777u32, false), (778u32, false)][..], false),
    ] {
        let http = FakeHttp::new();
        http.ok(200, r#"{"userStatus":{"email":"other@example.com"}}"#);
        http.ok(200, r#"{"userStatus":{"email":"other@example.com"}}"#);
        assert_eq!(
            super::other_logins(&procs, &http, &none(), "a@example.com", false, suspects),
            want
        );
    }
}
