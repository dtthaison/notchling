#![cfg(unix)]

use crate::common;

use common::SpawnRetrying;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Dir {
    let dir =
        notchling_platform::files::short_temp().join(format!("nl-dg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".local/bin")).unwrap();
    std::fs::create_dir_all(dir.join("work")).unwrap();
    Dir(dir)
}

fn fake_codex(home: &Path, script: &str) {
    let path = home.join(".local/bin/codex");
    std::fs::write(
        &path,
        format!("#!/bin/sh\n[ -n \"$NL_PROBE\" ] && exit 0\n{script}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    common::spawn_retrying(Command::new(&path).env("NL_PROBE", "1"))
        .wait()
        .unwrap();
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_notchling"));
    c.args(args)
        .current_dir(home.join("work"))
        .env("HOME", home)
        .env("NOTCHLING_DATA_ROOT", home.join("root"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("NOTCHLING_DELEGATE_DEPTH")
        .env_remove("CODEX_HOME")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

fn run(home: &Path, args: &[&str]) -> Output {
    command(home, args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const THREAD: &str = r#"{"type":"thread.started","thread_id":"019e-s1"}"#;
const MESSAGE: &str =
    r#"{"type":"item.completed","item":{"type":"agent_message","text":"Looks fine."}}"#;

#[test]
fn a_codex_job_runs_read_only_prints_the_reply_and_copies_its_images() {
    let dir = scratch("job");
    let home = &dir.0;
    fake_codex(
        home,
        &format!(
            "echo \"$NOTCHLING_DELEGATE_DEPTH|$@\" > \"$HOME/seen.txt\"\n\
             mkdir -p \"$NOTCHLING_DATA_ROOT/codex/generated_images/019e-s1\"\n\
             echo img > \"$NOTCHLING_DATA_ROOT/codex/generated_images/019e-s1/cup.png\"\n\
             echo '{THREAD}'\n\
             echo '{MESSAGE}'"
        ),
    );
    let out = run(
        home,
        &[
            "delegate", "codex", "--out", "assets", "--model", "m1", "--", "draw", "a cup",
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(stdout.starts_with("Codex (m1): done in "), "{stdout}");
    assert!(
        stdout.contains("Session: 019e-s1\nFollow up with: notchling delegate followup 019e-s1 --tool codex -- \"<text>\"\nGenerated:\n  "),
        "{stdout}"
    );
    assert!(
        stdout.contains("Copied to:\n  /") && stdout.contains("/work/assets/cup.png\n"),
        "{stdout}"
    );
    assert!(stdout.ends_with("\n\nLooks fine.\n"), "{stdout}");
    assert_eq!(
        std::fs::read_to_string(home.join("work/assets/cup.png")).unwrap(),
        "img\n"
    );

    let seen = std::fs::read_to_string(home.join("seen.txt")).unwrap();
    assert!(
        seen.starts_with("1|exec --json --skip-git-repo-check -c sandbox_mode=\"read-only\""),
        "{seen}"
    );
    assert!(seen.contains("draw a cup\n\nNotchling deadline:"), "{seen}");
    assert!(!seen.contains("network_access"), "{seen}");
}

fn only_json(out: &Output) -> serde_json::Value {
    serde_json::from_str(&text(&out.stdout))
        .unwrap_or_else(|e| panic!("not one JSON value ({e}): {}", text(&out.stdout)))
}

#[test]
fn a_failed_job_under_json_is_one_error_object_with_the_outcome_as_its_result() {
    let dir = scratch("fail-json");
    fake_codex(
        &dir.0,
        "echo '{\"type\":\"error\",\"message\":\"usage limit\"}'\nexit 1",
    );
    let out = run(&dir.0, &["delegate", "codex", "--json", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stderr), "");
    let v = only_json(&out);
    assert_eq!(v["error"]["exit"], 1, "{v}");
    assert_eq!(v["error"]["code"], "failed");
    assert_eq!(v["error"]["reason"], "failed");
    assert!(v["error"]["message"].is_string());
    assert_eq!(v["result"]["ok"], false);
    assert_eq!(v["result"]["error"], "usage limit");
    assert_eq!(v["result"]["tool"], "codex");
}

#[test]
fn a_job_that_runs_out_of_time_under_json_exits_124_as_expired() {
    let dir = scratch("late-json");
    fake_codex(&dir.0, &format!("echo '{THREAD}'\nexec sleep 30"));
    let out = run(
        &dir.0,
        &["delegate", "codex", "--json", "--timeout", "0.3", "x"],
    );
    assert_eq!(out.status.code(), Some(124), "{}", text(&out.stderr));
    assert_eq!(text(&out.stderr), "");
    let v = only_json(&out);
    assert_eq!(v["error"]["exit"], 124, "{v}");
    assert_eq!(v["error"]["code"], "expired");
    assert_eq!(v["error"]["reason"], "expired");
    assert_eq!(v["result"]["timedOut"], true);
}

#[test]
fn a_failed_job_without_json_keeps_its_text_and_names_the_code_on_stderr() {
    let dir = scratch("fail-text");
    fake_codex(
        &dir.0,
        "echo '{\"type\":\"error\",\"message\":\"usage limit\"}'\nexit 1",
    );
    let out = run(&dir.0, &["delegate", "codex", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stdout).starts_with("Codex: failed in "),
        "{}",
        text(&out.stdout)
    );
    assert!(
        text(&out.stderr).trim_end().ends_with("(failed)"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_bad_command_line_under_json_is_one_usage_error_and_nothing_on_stderr() {
    let dir = scratch("usage-json");
    for args in [
        &["delegate", "--json"][..],
        &["delegate", "codex", "--json"],
        &["delegate", "gemini", "--json", "x"],
    ] {
        let out = run(&dir.0, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(text(&out.stderr), "", "{args:?}");
        let v = only_json(&out);
        assert_eq!(v["error"]["exit"], 2, "{args:?}: {v}");
        assert_eq!(v["error"]["reason"], "usage");
    }
}

#[test]
fn a_third_level_of_delegation_is_refused_without_starting_anything() {
    let dir = scratch("depth");
    fake_codex(&dir.0, "touch \"$HOME/ran\"");
    let out = command(&dir.0, &["delegate", "codex", "x"])
        .env("NOTCHLING_DELEGATE_DEPTH", "2")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        text(&out.stderr),
        "This job was itself delegated 2 times; do it yourself instead of delegating again. (bad_request)\n"
    );
    assert_eq!(text(&out.stdout), "");
    assert!(!dir.0.join("ran").exists());
}

#[test]
fn a_bad_command_line_prints_the_usage_and_exits_2() {
    let dir = scratch("usage");
    for args in [
        &["delegate"][..],
        &["delegate", "gemini", "x"],
        &["delegate", "codex"],
    ] {
        let out = run(&dir.0, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            text(&out.stderr).contains("Usage: notchling delegate"),
            "{args:?}"
        );
        assert!(
            text(&out.stderr).trim_end().ends_with("(bad_request)"),
            "{args:?}"
        );
    }
}

#[test]
fn delegate_models_lists_codexs_cached_models() {
    let dir = scratch("models");
    let codex = dir.0.join("root/codex");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(
        codex.join("models_cache.json"),
        r#"{"models":[{"slug":"gpt-a","visibility":"list","default_reasoning_level":"medium",
            "supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"}]}]}"#,
    )
    .unwrap();
    let out = run(&dir.0, &["delegate-models", "codex"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        text(&out.stdout),
        "codex (--model <slug> --effort <level>):\n  gpt-a  efforts: low, medium (default medium)\n"
    );
}

#[test]
fn a_stop_signal_stops_the_tool_and_reports_it() {
    let dir = scratch("stop");
    fake_codex(
        &dir.0,
        &format!("echo '{THREAD}'\necho started > \"$HOME/started\"\nexec sleep 30"),
    );
    let child = command(&dir.0, &["delegate", "codex", "--json", "slow"]).spawn_retrying();
    let begin = Instant::now();
    while !dir.0.join("started").exists() {
        assert!(
            begin.elapsed() < Duration::from_secs(20),
            "the fake tool never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let v: serde_json::Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    assert_eq!(v["error"]["exit"], 1);
    assert_eq!(v["result"]["error"], "Codex was stopped.");
    assert_eq!(v["result"]["session"], "019e-s1");
    assert!(v["result"].get("timedOut").is_none());
    assert!(begin.elapsed() < Duration::from_secs(25));
}

fn codex_says_ok(home: &Path) {
    fake_codex(
        home,
        &format!("echo \"$@\" > \"$HOME/seen.txt\"\necho '{THREAD}'\necho '{MESSAGE}'"),
    );
}

#[test]
fn a_followup_without_a_record_needs_a_tool_and_says_so_as_one_usage_error() {
    let dir = scratch("followup-usage");
    for args in [
        &["delegate", "followup", "019e-s1", "--json", "--", "more"][..],
        &["delegate", "followup", "--json", "--", "more"],
        &["delegate", "followup", "019e-s1", "--json"],
        &[
            "delegate", "followup", "019e-s1", "--bogus", "--json", "--", "x",
        ],
    ] {
        let out = run(&dir.0, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(text(&out.stderr), "", "{args:?}");
        let v = only_json(&out);
        assert_eq!(v["error"]["exit"], 2, "{args:?}: {v}");
        assert_eq!(v["error"]["reason"], "usage");
    }
}

#[test]
fn a_followup_with_a_tool_continues_the_session_and_prints_the_outcome_as_json() {
    let dir = scratch("followup-json");
    codex_says_ok(&dir.0);
    let out = run(
        &dir.0,
        &[
            "delegate",
            "followup",
            "019e-s1",
            "--tool",
            "codex",
            "--json",
            "--",
            "now fix it",
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let v = only_json(&out);
    assert_eq!(v["tool"], "codex", "{v}");
    assert_eq!(v["session"], "019e-s1");
    assert_eq!(v["ok"], true);
    let seen = std::fs::read_to_string(dir.0.join("seen.txt")).unwrap();
    assert!(seen.contains("resume"), "{seen}");
    assert!(seen.contains("019e-s1"), "{seen}");
    assert!(seen.contains("now fix it"), "{seen}");
}

#[test]
fn a_followup_asks_the_daemon_to_resolve_the_job_record() {
    use notchling_engine::delegate::options::{Options, Tool};
    use notchling_engine::delegate::record::{self, Delegation};
    let dir = scratch("followup-daemon");
    let home = &dir.0;
    codex_says_ok(home);
    let root = home.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let _daemon = common::Daemon::start(&root, home);
    let options = Options {
        tool: Tool::Codex,
        prompt: "Review".into(),
        model: Some("m-record".into()),
        effort: None,
        folder: home.join("work").to_string_lossy().into_owned(),
        out: None,
        write: false,
        map: false,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    };
    let mut saved = Delegation::new("parent", &options.folder, &options, 1.0, 7);
    saved.session = Some("019e-s1".into());
    let folder = root.join("notchling").join(record::FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    record::write(&folder, &saved).unwrap();
    let mut client = common::connect(&root, notchling_local_api::ClientKind::Cli);
    let resolved = client
        .call(
            "delegate.followup",
            serde_json::json!({"job": "019e-s1", "text": "again", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(resolved["would"], "run", "{resolved}");
    assert_eq!(resolved["args"][0], "codex", "{resolved}");
    assert_eq!(resolved["args"][3], "--model", "{resolved}");
    let refused = client
        .call(
            "delegate.followup",
            serde_json::json!({"job": "nope", "text": "x"}),
        )
        .unwrap_err();
    assert!(refused.to_string().contains("--tool"), "{refused}");
    let out = run(
        home,
        &["delegate", "followup", "019e-s1", "--json", "--", "again"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let v = only_json(&out);
    assert_eq!(v["session"], "019e-s1", "{v}");
    let seen = std::fs::read_to_string(home.join("seen.txt")).unwrap();
    assert!(
        seen.contains("m-record"),
        "the record's model was used: {seen}"
    );
}

fn detached_followup(home: &Path, session: Option<&str>) -> String {
    let (said, done) = (home.join("said.txt"), home.join("done.txt"));
    let _ = std::fs::remove_file(&done);
    let mut c = Command::new("/bin/sh");
    c.arg("-c")
        .arg(r#"(sleep 1; "$BIN" delegate followup s1 -- again > "$SAID" 2>&1; echo > "$DONE") &"#)
        .current_dir(home.join("work"))
        .env("BIN", env!("CARGO_BIN_EXE_notchling"))
        .env("SAID", &said)
        .env("DONE", &done)
        .env("HOME", home)
        .env("NOTCHLING_DATA_ROOT", home.join("root"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("NOTCHLING_DELEGATE_DEPTH")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CLAUDE_CONFIG_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(id) = session {
        c.env("CLAUDE_CODE_SESSION_ID", id);
    }
    assert!(common::spawn_retrying(&mut c).wait().unwrap().success());
    let end = Instant::now() + Duration::from_secs(60);
    while !done.exists() {
        assert!(Instant::now() < end, "the detached command never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::read_to_string(&said).unwrap()
}

#[test]
fn a_detached_command_is_an_agent_only_when_a_session_started_it() {
    use notchling_engine::delegate::options::{Options, Tool};
    use notchling_engine::delegate::record::{self, Delegation};
    let dir = scratch("detached");
    let home = &dir.0;
    let root = home.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let _daemon = common::Daemon::start(&root, home);
    let options = Options {
        tool: Tool::Claude,
        prompt: "Review".into(),
        model: None,
        effort: None,
        folder: home.join("work").to_string_lossy().into_owned(),
        out: None,
        write: false,
        map: false,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    };
    let mut saved = Delegation::new("parent", &options.folder, &options, 1.0, 7);
    saved.session = Some("s1".into());
    saved.account = Some("ana@example.com".into());
    let folder = root.join("notchling").join(record::FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    record::write(&folder, &saved).unwrap();
    let gone = notchling_locale::delegate::FOLLOWUP_ACCOUNT_GONE.get();
    let agent = detached_followup(home, Some("s-agent"));
    assert!(agent.contains(gone), "{agent}");
    let user = detached_followup(home, None);
    assert!(!user.is_empty() && !user.contains(gone), "{user}");
}
