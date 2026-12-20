use super::{ClaudePlanSession, Messenger, MessengerError, SETTINGS_FILE};
use crate::bots_plan_session::{Opened, PlanError, PlanSession, PlanStart};
use crate::bots_recipe::CancelToken;
use notchling_engine::control::{Call, FakeLauncher, LaunchError, LaunchOutput};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const FIXTURE: &str = include_str!("../../../engine/tests/fixtures/bots/plan-reader.json");
const SESSION: &str = "0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a6b";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nl-psr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project")).unwrap();
        std::fs::create_dir_all(dir.join("claude/jobs/6ce4c19c")).unwrap();
        std::fs::create_dir_all(dir.join("claude/sessions")).unwrap();
        std::fs::write(dir.join("notchling-bin"), b"x").unwrap();
        Scratch(dir)
    }

    fn hook_base(&self) -> String {
        format!("{} hook", self.0.join("notchling-bin").display())
    }

    fn start(&self) -> PlanStart {
        PlanStart {
            run: "run-1".into(),
            item: "item-1".into(),
            folder: self.0.join("project"),
            model: "opus".into(),
            effort: "xhigh".into(),
            tools: ["Read", "Grep", "Glob", "Bash"].map(String::from).to_vec(),
            commands: [
                "git log",
                "rg",
                "notchling work task",
                "notchling work note",
                "notchling work report",
                "notchling work propose",
            ]
            .map(String::from)
            .to_vec(),
            hook_command: self.hook_base(),
            expires_at: 9_000,
            write: false,
        }
    }

    fn job_state(&self, body: Value) {
        std::fs::write(
            self.0.join("claude/jobs/6ce4c19c/state.json"),
            body.to_string(),
        )
        .unwrap();
    }

    fn session_file(&self, pid: u32) {
        std::fs::write(
            self.0.join(format!("claude/sessions/{pid}.json")),
            json!({"sessionId": SESSION, "pid": pid}).to_string(),
        )
        .unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct FakeMessenger {
    script: Mutex<VecDeque<Result<(), MessengerError>>>,
    sent: Mutex<Vec<(String, String)>>,
}

impl Messenger for FakeMessenger {
    fn send(&self, job: &str, text: &str) -> Result<(), MessengerError> {
        self.sent
            .lock()
            .unwrap()
            .push((job.to_string(), text.to_string()));
        self.script.lock().unwrap().pop_front().unwrap_or(Ok(()))
    }
}

fn session(
    s: &Scratch,
    launcher: &Arc<FakeLauncher>,
    messenger: &Arc<FakeMessenger>,
) -> ClaudePlanSession {
    ClaudePlanSession::with_pause(
        launcher.clone(),
        messenger.clone(),
        s.0.join("claude"),
        s.0.join("runs"),
        Arc::new(|_| {}),
    )
}

fn backgrounded() -> LaunchOutput {
    LaunchOutput::ok("backgrounded · 6ce4c19c · plan-item-1 (idle — send a prompt to start)\n")
}

fn parts() -> (Arc<FakeLauncher>, Arc<FakeMessenger>) {
    (
        Arc::new(FakeLauncher::new()),
        Arc::new(FakeMessenger::default()),
    )
}

#[cfg(unix)]
#[test]
fn the_start_command_is_the_fixture_with_the_run_s_settings_file_and_bg() {
    let s = Scratch::new("command");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(backgrounded()));
    s.job_state(json!({"sessionId": SESSION}));
    s.session_file(4242);
    let port = session(&s, &launcher, &messenger);
    let opened = port.open(&s.start(), &CancelToken::new()).unwrap();
    assert_eq!(
        opened,
        Opened {
            job: "6ce4c19c".into(),
            session: SESSION.into(),
            pid: Some(4242)
        }
    );
    let commands = launcher.commands();
    assert_eq!(commands.len(), 1);
    let settings_path = s.0.join("runs").join("run-1").join(SETTINGS_FILE);
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut want: Vec<String> = fixture["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect();
    let at = want.iter().position(|a| a == "--settings").unwrap();
    want[at + 1] = settings_path.to_string_lossy().into_owned();
    want.push("--bg".to_string());
    assert_eq!(commands[0].argv[0], "claude");
    assert_eq!(commands[0].argv[1..], want[..]);
    let folder = s.0.join("project").to_string_lossy().into_owned();
    assert_eq!(commands[0].cwd.as_deref(), Some(folder.as_str()));
}

#[cfg(unix)]
#[test]
fn the_settings_file_is_written_from_the_grant_and_is_private() {
    let s = Scratch::new("settings");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(backgrounded()));
    s.job_state(json!({"sessionId": SESSION}));
    let port = session(&s, &launcher, &messenger);
    port.open(&s.start(), &CancelToken::new()).unwrap();
    let path = s.0.join("runs").join("run-1").join(SETTINGS_FILE);
    let got: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut got = got;
    let command = format!("{} --bot-run run-1", s.hook_base());
    assert_eq!(
        got["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        command
    );
    got["hooks"]["PreToolUse"][0]["hooks"][0]["command"] =
        fixture["settings"]["hooks"]["PreToolUse"][0]["hooks"][0]["command"].clone();
    assert_eq!(got, fixture["settings"]);
    assert!(got["permissions"].get("allow").is_none());
    assert_eq!(got["disableAllHooks"], false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
}

#[test]
fn a_run_name_that_is_not_a_folder_name_starts_nothing() {
    let s = Scratch::new("badrun");
    let (launcher, messenger) = parts();
    let mut start = s.start();
    start.run = "../x".into();
    let port = session(&s, &launcher, &messenger);
    assert_eq!(
        port.open(&start, &CancelToken::new()),
        Err(PlanError::FAILED)
    );
    assert!(launcher.calls().is_empty());
}

#[test]
fn a_hook_binary_that_is_empty_missing_or_not_a_file_starts_nothing() {
    let s = Scratch::new("nohook");
    let (launcher, messenger) = parts();
    let port = session(&s, &launcher, &messenger);
    for command in [
        String::new(),
        "'' hook".to_string(),
        "notchling hook".to_string(),
        format!("{} hook", s.0.join("gone").display()),
        format!("{} hook", s.0.join("project").display()),
    ] {
        let mut start = s.start();
        start.hook_command = command.clone();
        assert_eq!(
            port.open(&start, &CancelToken::new()),
            Err(PlanError::FAILED),
            "{command}"
        );
    }
    assert!(launcher.calls().is_empty());
    assert!(!s.0.join("runs/run-1").join(SETTINGS_FILE).exists());
}

#[cfg(unix)]
#[test]
fn rereview_project_settings_with_unattended_effects_prevent_launch() {
    let s = Scratch::new("unsafe-project-settings");
    let (launcher, messenger) = parts();
    s.job_state(json!({"sessionId": SESSION}));
    let port = session(&s, &launcher, &messenger);
    let dir = s.0.join("project/.claude");
    std::fs::create_dir(&dir).unwrap();
    for name in [SETTINGS_FILE, "settings.local.json"] {
        let path = dir.join(name);
        for (key, settings) in [
            ("permissions.allow", json!({"permissions": {"allow": []}})),
            ("hooks", json!({"hooks": {}})),
            ("disableAllHooks", json!({"disableAllHooks": false})),
            ("env", json!({"env": {}})),
            ("enabledPlugins", json!({"enabledPlugins": {}})),
        ] {
            std::fs::write(&path, settings.to_string()).unwrap();
            launcher.push_output(Ok(backgrounded()));
            let Err(PlanError::Failed {
                reason: Some(reason),
            }) = port.open(&s.start(), &CancelToken::new())
            else {
                panic!("expected a settings failure for {name}: {key}");
            };
            assert!(reason.contains(name) && reason.contains(key), "{reason}");
            assert!(launcher.calls().is_empty());
        }
        std::fs::write(path, json!({"permissions": {"deny": ["Bash"]}}).to_string()).unwrap();
    }
    assert!(port.open(&s.start(), &CancelToken::new()).is_ok());
    assert_eq!(launcher.calls().len(), 1);
}

#[test]
fn a_launch_that_fails_or_names_no_job_is_a_failure() {
    let s = Scratch::new("nolaunch");
    let (launcher, messenger) = parts();
    launcher.push_output(Err(LaunchError::Timeout(60)));
    launcher.push_output(Ok(LaunchOutput::failed(1, "error: nope")));
    let port = session(&s, &launcher, &messenger);
    assert_eq!(
        port.open(&s.start(), &CancelToken::new()),
        Err(PlanError::FAILED)
    );
    assert_eq!(
        port.open(&s.start(), &CancelToken::new()),
        Err(PlanError::FAILED)
    );
}

#[cfg(unix)]
#[test]
fn a_session_id_that_never_shows_stops_the_job() {
    let s = Scratch::new("noid");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(backgrounded()));
    launcher.push_output(Ok(LaunchOutput::ok("")));
    let port = session(&s, &launcher, &messenger);
    let cancel = CancelToken::new();
    let late = cancel.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        late.cancel();
    });
    assert_eq!(port.open(&s.start(), &cancel), Err(PlanError::Cancelled));
    stopper.join().unwrap();
    let last = launcher.commands().pop().unwrap();
    assert_eq!(last.argv, ["claude", "stop", "6ce4c19c"]);
}

#[cfg(unix)]
#[test]
fn an_unsafe_session_id_in_the_job_state_is_not_taken() {
    let s = Scratch::new("badid");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(backgrounded()));
    launcher.push_output(Ok(LaunchOutput::ok("")));
    s.job_state(json!({"sessionId": "../../x"}));
    let port = session(&s, &launcher, &messenger);
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(port.open(&s.start(), &cancel), Err(PlanError::Cancelled));
}

#[cfg(unix)]
#[test]
fn a_session_with_no_session_file_has_no_pid_but_opens() {
    let s = Scratch::new("nopid");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(backgrounded()));
    s.job_state(json!({"sessionId": SESSION}));
    let port = session(&s, &launcher, &messenger);
    let opened = port.open(&s.start(), &CancelToken::new()).unwrap();
    assert_eq!(opened.pid, None);
}

#[test]
fn the_brief_goes_to_the_job_and_retries_while_it_has_no_session() {
    let s = Scratch::new("send");
    let (launcher, messenger) = parts();
    messenger.script.lock().unwrap().extend([
        Err(MessengerError::NoSession),
        Err(MessengerError::NoSession),
        Ok(()),
    ]);
    let port = session(&s, &launcher, &messenger);
    let opened = Opened {
        job: "6ce4c19c".into(),
        session: SESSION.into(),
        pid: None,
    };
    port.send(&opened, "the brief").unwrap();
    let sent = messenger.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 3);
    assert!(sent
        .iter()
        .all(|(job, text)| job == "6ce4c19c" && text == "the brief"));
}

#[test]
fn a_send_that_never_finds_the_session_or_fails_is_an_error() {
    let s = Scratch::new("send-fail");
    let (launcher, messenger) = parts();
    let port = session(&s, &launcher, &messenger);
    let opened = Opened {
        job: "6ce4c19c".into(),
        session: SESSION.into(),
        pid: None,
    };
    messenger
        .script
        .lock()
        .unwrap()
        .push_back(Err(MessengerError::Failed));
    assert_eq!(port.send(&opened, "b"), Err(PlanError::FAILED));
    messenger
        .script
        .lock()
        .unwrap()
        .extend(std::iter::repeat_n(Err(MessengerError::NoSession), 20));
    assert_eq!(port.send(&opened, "b"), Err(PlanError::NoSession));
}

const LIMIT_LINE: &str = r#"{"type":"assistant","uuid":"u-limit","isApiErrorMessage":true,"error":"rate_limit","timestamp":"2020-11-01T10:00:01.500Z","message":{"content":[{"type":"text","text":"You've hit your session limit · resets 5pm"}]}}"#;

fn put_transcript(s: &Scratch, body: &str) {
    let dir = s.0.join("claude/projects/-work-app");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{SESSION}.jsonl")), body).unwrap();
}

fn opened_session() -> Opened {
    Opened {
        job: "6ce4c19c".into(),
        session: SESSION.into(),
        pid: None,
    }
}

#[test]
fn rereview_a_usage_reset_already_passed_is_clamped_to_the_time_checked() {
    let s = Scratch::new("limit-send");
    let (launcher, messenger) = parts();
    let port = session(&s, &launcher, &messenger);
    for line in [
        LIMIT_LINE.to_string(),
        LIMIT_LINE.replace("5pm", "Nov 2, 5pm"),
    ] {
        put_transcript(&s, &format!("{line}\n"));
        let before = crate::acting_ops::now_ms();
        let Err(PlanError::Limit { resets_at }) = port.send(&opened_session(), "the brief") else {
            panic!("expected a limit hit");
        };
        assert!(
            (before..=crate::acting_ops::now_ms()).contains(&resets_at),
            "{resets_at}"
        );
    }
    assert_eq!(messenger.sent.lock().unwrap().len(), 2);
    assert!(port.limit_hit(&opened_session()).is_some());
}

#[test]
fn a_transcript_with_no_limit_or_none_at_all_is_a_normal_send() {
    let s = Scratch::new("limit-none");
    let (launcher, messenger) = parts();
    let port = session(&s, &launcher, &messenger);
    assert_eq!(port.send(&opened_session(), "b"), Ok(()));
    assert_eq!(port.limit_hit(&opened_session()), None);
    put_transcript(
        &s,
        "{\"type\":\"assistant\",\"uuid\":\"u\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"ok\"}]}}\n",
    );
    assert_eq!(port.send(&opened_session(), "b"), Ok(()));
}

#[test]
fn stop_runs_claude_stop_for_the_job() {
    let s = Scratch::new("stop");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(LaunchOutput::ok("")));
    let port = session(&s, &launcher, &messenger);
    port.stop(&Opened {
        job: "6ce4c19c".into(),
        session: SESSION.into(),
        pid: None,
    });
    assert!(matches!(
        launcher.calls().as_slice(),
        [Call::Run(c, _)] if c.argv == ["claude", "stop", "6ce4c19c"]
    ));
}

#[test]
fn a_session_is_alive_while_its_process_or_job_state_is() {
    let s = Scratch::new("alive");
    let (launcher, messenger) = parts();
    let port = session(&s, &launcher, &messenger);
    let me = Opened {
        job: "6ce4c19c".into(),
        session: SESSION.into(),
        pid: Some(std::process::id()),
    };
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    assert!(port.alive(&me));
    let none = Opened {
        pid: None,
        ..me.clone()
    };
    assert!(!port.alive(&none));
    s.job_state(json!({"sessionId": SESSION}));
    assert!(port.alive(&none));
    assert!(port.alive(&me));
}

#[test]
fn the_real_process_never_runs_in_these_tests() {
    let (launcher, _) = parts();
    assert!(launcher.calls().is_empty());
}

#[cfg(unix)]
#[test]
fn plan_session_writer_run_allows_edit_and_write_and_keeps_the_rest_denied() {
    let s = Scratch::new("writer");
    let (launcher, messenger) = parts();
    launcher.push_output(Ok(backgrounded()));
    s.job_state(json!({"sessionId": SESSION}));
    let port = session(&s, &launcher, &messenger);
    let run = crate::bots_writer::WriterRun {
        run: "run-1",
        item: "item-1",
        folder: &s.0.join("project"),
        model: "sonnet",
        effort: "high",
        hook_command: &s.hook_base(),
        expires_at: 9_000,
    };
    let start = crate::bots_writer::fenced_start(&run);
    assert!(start.write);
    port.open(&start, &CancelToken::new()).unwrap();
    let path = s.0.join("runs").join("run-1").join(SETTINGS_FILE);
    let got: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let denied: Vec<&str> = got["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        denied,
        ["NotebookEdit", "WebFetch", "WebSearch", "Task", "Agent"]
    );
    let args = launcher.commands()[0].argv.clone();
    let after = |flag: &str| {
        let at = args.iter().position(|a| a == flag).unwrap();
        args[at + 1].clone()
    };
    assert_eq!(after("--tools"), "Read,Grep,Glob,Edit,Write,Bash");
    assert_eq!(after("--disallowedTools"), denied.join(","));
    assert_eq!(after("--name"), "build-item-1");
}
