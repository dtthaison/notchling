use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Duration;

fn fake(tag: &str, body: &str) -> (PathBuf, PathBuf) {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-cmcp-{tag}-{}", std::process::id())),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("claude");
    std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, dir)
}

#[test]
fn a_run_records_its_arguments_and_returns_output() {
    let (script, dir) = fake(
        "args",
        "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/argv.txt\"\npwd > \"$(dirname \"$0\")/cwd.txt\"\necho 'notion: https://mcp.notion.com/mcp (HTTP) - ! Needs authentication'\necho oops >&2\nexit 3",
    );
    let work = dir.join("project");
    std::fs::create_dir_all(&work).unwrap();
    let args: Vec<String> = ["mcp", "list"].iter().map(|s| s.to_string()).collect();
    let ran = run_claude(&script, &args, Some(&work), Duration::from_secs(10)).unwrap();
    assert_eq!(ran.code, 3);
    assert!(ran.stderr.contains("oops"));
    assert_eq!(parse_list(&ran.stdout).len(), 1);
    assert_eq!(
        std::fs::read_to_string(dir.join("argv.txt")).unwrap(),
        "mcp\nlist\n"
    );
    let cwd = std::fs::read_to_string(dir.join("cwd.txt")).unwrap();
    assert!(cwd.trim().ends_with("project"));
}

#[test]
fn a_run_does_not_carry_the_callers_session() {
    for name in ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_JOB_DIR"] {
        std::env::set_var(name, "of the caller");
    }
    let (script, _dir) = fake(
        "session",
        "echo \"${CLAUDECODE-unset} ${CLAUDE_CODE_SESSION_ID-unset} ${CLAUDE_JOB_DIR-unset}\"",
    );
    let ran = run_claude(&script, &[], None, Duration::from_secs(10)).unwrap();
    assert_eq!(ran.stdout.trim(), "unset unset unset");
}

#[test]
fn a_run_past_its_limit_is_stopped() {
    let (script, _dir) = fake("slow", "sleep 30");
    let error = run_claude(&script, &[], None, Duration::from_millis(300)).unwrap_err();
    assert!(error.contains("in time"));
}

#[test]
fn a_missing_program_says_so() {
    let error = run_claude(
        std::path::Path::new("/nonexistent/claude"),
        &[],
        None,
        Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(error.contains("didn't start"));
}

const CHECKS_TTY: &str =
    "if [ ! -t 0 ]; then echo \"this isn't an interactive terminal\"; exit 2; fi\n\
echo 'Visit this URL to authorize:'\n\
echo '  https://mcp.notion.com/authorize?response_type=code&amp;client_id=abc&amp;state=1'\n\
echo\n\
echo 'Waiting for authorization... (^C to cancel)'\n\
printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/login-argv.txt\"\n";

fn run_login(script: &std::path::Path, limit: Duration) -> (LoginEnd, Vec<String>) {
    let urls = Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let on_url = |url: &str| urls.lock().unwrap().push(url.to_string());
    let end = login(&LoginRun {
        binary: script,
        name: "notion",
        folder: None,
        limit,
        cancel: &cancel,
        on_url: &on_url,
    });
    (end, urls.into_inner().unwrap())
}

#[test]
fn login_runs_in_a_terminal_hands_over_the_clean_url_and_ends_signed_in() {
    let (script, dir) = fake("login", &format!("{CHECKS_TTY}sleep 1\nexit 0"));
    let (end, urls) = run_login(&script, Duration::from_secs(20));
    assert_eq!(end, LoginEnd::SignedIn);
    assert_eq!(
        urls,
        ["https://mcp.notion.com/authorize?response_type=code&client_id=abc&state=1"]
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("login-argv.txt")).unwrap(),
        "mcp\nlogin\n--no-browser\nnotion\n"
    );
}

#[test]
fn a_failed_login_gives_the_reason() {
    let (script, _dir) = fake(
        "loginfail",
        &format!("{CHECKS_TTY}echo 'Authorization was denied'\nexit 1"),
    );
    let (end, _) = run_login(&script, Duration::from_secs(20));
    assert_eq!(
        end,
        LoginEnd::Failed("Authorization was denied".to_string())
    );
}

#[test]
fn a_login_past_its_deadline_is_killed() {
    let (script, _dir) = fake("loginslow", &format!("{CHECKS_TTY}sleep 60"));
    let started = std::time::Instant::now();
    let (end, urls) = run_login(&script, Duration::from_secs(5));
    assert_eq!(end, LoginEnd::Failed("Sign-in timed out.".to_string()));
    assert_eq!(urls.len(), 1);
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_cancelled_login_stops() {
    let (script, _dir) = fake("logincancel", &format!("{CHECKS_TTY}sleep 60"));
    let cancel = AtomicBool::new(true);
    let end = login(&LoginRun {
        binary: &script,
        name: "notion",
        folder: None,
        limit: Duration::from_secs(30),
        cancel: &cancel,
        on_url: &|_| {},
    });
    assert_eq!(end, LoginEnd::Failed("Stopped.".to_string()));
}
