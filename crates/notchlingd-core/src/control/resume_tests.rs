use super::*;
use crate::acting_ops::now_ms;
use notchling_engine::control::{LaunchError, PtyScript};
use notchling_engine::lanes::take_turn;
use notchling_engine::sessions::fresh;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;

pub(super) const RUNNING: &str = "That session is still running.";
const UNSURE: &str = "Notchling can't tell whether this session is still running.";
pub(super) const SLOW: &str = "Claude Code hasn't started this session yet. Try again in a minute.";
pub(super) const LOOK: Duration = Duration::from_millis(150);
pub(super) const HELD: Duration = Duration::from_secs(20);

pub(super) fn record(base: &Path, job: &str, record: &Value) {
    let dir = base.join("jobs").join(job);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.json"), record.to_string()).unwrap();
}

fn session_file(base: &Path, text: &str) {
    let dir = base.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{}.json", std::process::id())), text).unwrap();
}

pub(super) fn refused(message: &str) -> Result<Value, (ErrorCode, String)> {
    Err((ErrorCode::BadRequest, message.to_string()))
}

pub(super) fn started() -> Result<Value, (ErrorCode, String)> {
    Ok(json!({"jobId": "abcd1234"}))
}

fn resume_while(s: &Setup, meanwhile: impl FnOnce()) -> Result<Value, (ErrorCode, String)> {
    let ops = &s.ops;
    std::thread::scope(|scope| {
        let asked = scope.spawn(move || ops.resume_session(&json!({"id": "job-a"})));
        std::thread::sleep(LOOK);
        meanwhile();
        asked.join().unwrap().map_err(|e| (e.code, e.message))
    })
}

#[test]
fn a_conversation_that_is_open_somewhere_else_is_not_restarted() {
    let done = json!({
        "state": "done", "sessionId": SESSION, "resumeSessionId": "resumed-1",
        "linkScanPath": "/w/projects/file-1.jsonl"
    });
    for (tag, open) in [
        ("row", json!({"sessionId": SESSION})),
        ("resumed", json!({"sessionId": "resumed-1"})),
        ("transcript", json!({"sessionId": "file-1"})),
        (
            "parked",
            json!({"sessionId": "term", "parkedJobId": "abcd1234"}),
        ),
    ] {
        let (d, s, fake) = control(&format!("resume-open-{tag}"), true);
        let claude = d.0.join("claude");
        record(&claude, "abcd1234", &done);
        let mut open = open;
        open["pid"] = json!(std::process::id());
        session_file(&claude, &open.to_string());
        assert_eq!(resume(&s), refused(RUNNING), "{tag}");
        assert!(fake.calls().is_empty(), "{tag}");
    }
}

#[test]
fn a_resume_waits_for_a_move_and_reads_the_row_after_it() {
    let (d, s, fake) = control("resume-move", true);
    let claude = d.0.join("claude");
    job_file(&claude, "stopped");
    let turn = take_turn(&s.ops.roots.lanes_file, Duration::ZERO).unwrap();
    let answer = resume_while(&s, || {
        let moved = json!({"state": "working", "sessionId": "moved"});
        record(&claude, "moved001", &moved);
        let open = json!({"pid": std::process::id(), "jobId": "moved001", "sessionId": "moved"});
        session_file(&claude, &open.to_string());
        s.ops.sessions.lock().unwrap()[0]["target"] = json!({"job": "moved001"});
        drop(turn);
    });
    assert_eq!(answer, refused(RUNNING));
    assert!(fake.calls().is_empty());
}

#[test]
fn a_restart_out_of_time_is_not_started_a_second_time() {
    let (d, s, fake) = control("resume-slow", true);
    job_file(&d.0.join("claude"), "done");
    fake.push_output(Err(LaunchError::Timeout(60)));
    for press in ["first", "second"] {
        assert_eq!(
            resume(&s),
            Err((ErrorCode::Failed, SLOW.to_string())),
            "{press}"
        );
        assert_eq!(fake.calls().len(), 1, "{press}");
    }
}

#[test]
fn a_slash_command_to_a_session_still_starting_is_refused_and_not_typed() {
    let (d, s, _) = control("resume-command", true);
    let claude = d.0.join("claude");
    job_file(&claude, "done");
    let compact = || {
        let command = json!({"id": "job-a", "command": "/compact"});
        s.ops
            .call(&app(), ops::SESSION_COMMAND, &command)
            .map_err(|e| (e.code, e.message))
    };
    assert_eq!(resume(&s), started());
    assert_eq!(compact(), Err((ErrorCode::Failed, SLOW.to_string())));
    assert!(s.attached.lock().unwrap().is_empty());
    process_of_the_job(&claude);
    assert_eq!(compact(), Ok(json!({"sent": true})));
}

struct ComesUp(Mutex<PathBuf>);

impl Launcher for ComesUp {
    fn run(&self, _: &Command, _: Duration) -> Result<LaunchOutput, LaunchError> {
        process_of_the_job(&self.0.lock().unwrap());
        Err(LaunchError::Timeout(60))
    }

    fn run_pty(&self, _: &PtyScript) -> Result<bool, LaunchError> {
        Err(LaunchError::Unsupported)
    }
}

#[test]
fn a_restart_out_of_time_that_started_the_job_is_a_success() {
    let (d, roots) = roots("resume-slow-up");
    let claude = d.0.join("claude");
    let launcher: Arc<dyn Launcher> = Arc::new(ComesUp(Mutex::new(claude.clone())));
    let s = setup_in(true, PROMPT, sessions(), roots, Some(launcher));
    job_file(&claude, "done");
    assert_eq!(resume(&s), started());
    assert_eq!(resume(&s), refused(RUNNING));
    std::fs::remove_dir_all(claude.join("sessions")).unwrap();
    assert_eq!(resume(&s), started(), "the mark went when it came up");
}

#[test]
fn a_resume_waits_for_a_message_that_wakes_the_same_job() {
    let working = json!({"state": "working", "sessionId": SESSION});
    for (tag, woken, answer) in [
        ("woken", true, started()),
        ("unproven", false, refused(UNSURE)),
    ] {
        let (d, s, fake) = control(&format!("resume-typing-{tag}"), true);
        let claude = d.0.join("claude");
        job_file(&claude, "done");
        let typing = s.ops.typing_locks().for_job("abcd1234");
        let held = typing.lock().unwrap();
        let got = resume_while(&s, || {
            assert!(fake.calls().is_empty(), "{tag}: it waits");
            record(&claude, "abcd1234", &working);
            if woken {
                process_of_the_job(&claude);
            }
            drop(held);
        });
        assert_eq!(got, answer, "{tag}");
        assert!(fake.calls().is_empty(), "{tag}");
    }
}

#[test]
fn an_ended_shell_job_is_not_restarted() {
    let (d, s, fake) = control("resume-shell", true);
    job_file(&d.0.join("claude"), "done");
    s.ops.sessions.lock().unwrap()[0]["command"] = json!("npm test");
    assert_eq!(
        resume(&s),
        refused("Only an ended Claude Code session can be resumed.")
    );
    assert!(fake.calls().is_empty());
}

#[test]
fn a_job_nobody_can_tell_about_says_so_and_is_not_restarted() {
    for state in ["working", "blocked"] {
        let (d, s, fake) = control(&format!("resume-crashed-{state}"), true);
        job_file(&d.0.join("claude"), state);
        assert_eq!(resume(&s), refused(UNSURE), "{state}");
        assert!(fake.calls().is_empty(), "{state}");
    }
    let (d, s, fake) = control("resume-torn", true);
    let claude = d.0.join("claude");
    job_file(&claude, "done");
    session_file(&claude, "{ half a wri");
    assert_eq!(resume(&s), refused(UNSURE));
    assert!(fake.calls().is_empty());
}

fn went_on() -> Result<Value, (ErrorCode, String)> {
    refused("This conversation continued in lane copy.")
}

fn line_of(from: &str, to: &str) -> String {
    json!({"type": "continued-in", "sessionId": from, "continuedInSessionId": to}).to_string()
}

#[test]
fn a_conversation_that_went_on_under_a_new_id_is_not_restarted() {
    for (tag, moved) in [("moved", true), ("record", false)] {
        let (d, s, fake) = control(&format!("resume-went-on-{tag}"), true);
        let claude = d.0.join("claude");
        let file = claude.join(format!("projects/-w/{SESSION}.jsonl"));
        let mut newer = json!({"state": "done", "sessionId": "new-conv", "name": "lane copy"});
        if moved {
            newer["movedFromSessionId"] = json!(SESSION);
        } else {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, line_of(SESSION, "new-conv") + "\n").unwrap();
        }
        let older = json!({"state": "stopped", "sessionId": SESSION, "linkScanPath": file});
        record(&claude, "abcd1234", &older);
        record(&claude, "moved001", &newer);
        assert_eq!(resume(&s), went_on(), "{tag}");
        let elsewhere = json!({"id": "job-a", "model": "opus"});
        let e = s.ops.resume_session(&elsewhere).unwrap_err();
        assert_eq!(Err((e.code, e.message)), went_on(), "{tag}: on a model");
        assert!(fake.calls().is_empty(), "{tag}");
    }
}

#[test]
fn a_second_resume_before_the_job_shows_up_does_not_start_it_again() {
    let (d, s, fake) = control("resume-twice", true);
    let claude = d.0.join("claude");
    job_file(&claude, "stopped");
    for press in ["first", "second"] {
        assert_eq!(resume(&s), started(), "{press}");
        assert_eq!(fake.calls().len(), 1, "{press}");
    }
    let again = json!({
        "state": "stopped", "sessionId": SESSION, "updatedAt": "2026-12-27T05:00:00.000Z"
    });
    record(&claude, "abcd1234", &again);
    assert_eq!(resume(&s), started());
    assert_eq!(fake.calls().len(), 2, "it was stopped once more");
}

#[test]
fn a_job_that_died_right_after_its_start_is_started_again_soon() {
    for state in ["done", "stopped"] {
        let (d, s, fake) = control(&format!("resume-died-{state}"), true);
        job_file(&d.0.join("claude"), state);
        let stop = fresh::job_stop(&s.ops.roots, "abcd1234");
        for (ago, starts) in [(10_000, 0), (15_000, 1)] {
            s.ops.respawns.ran("abcd1234", now_ms() - ago, stop.clone());
            assert_eq!(resume(&s), started(), "{state}: {ago} ms");
            assert_eq!(fake.calls().len(), starts, "{state}: {ago} ms");
        }
    }
}

struct Held {
    asked: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
}

impl Launcher for Held {
    fn run(&self, command: &Command, _: Duration) -> Result<LaunchOutput, LaunchError> {
        if command.argv.last().is_some_and(|job| job == "abcd1234") {
            self.asked.lock().unwrap().send(()).unwrap();
            let _ = self.go.lock().unwrap().recv_timeout(HELD);
        }
        Ok(LaunchOutput::ok(""))
    }

    fn run_pty(&self, _: &PtyScript) -> Result<bool, LaunchError> {
        Err(LaunchError::Unsupported)
    }
}

#[test]
fn a_restart_holds_up_only_its_own_job() {
    let (d, roots) = roots("resume-held");
    let lanes_file = roots.lanes_file.clone();
    let claude = d.0.join("claude");
    let ((asked, asks), (go, waits)) = (channel(), channel());
    let launcher: Arc<dyn Launcher> = Arc::new(Held {
        asked: Mutex::new(asked),
        go: Mutex::new(waits),
    });
    let s = setup_in(true, PROMPT, sessions(), roots, Some(launcher));
    job_file(&claude, "done");
    record(&claude, "idle0001", &json!({"state": "done"}));
    let ops = &s.ops;
    std::thread::scope(|scope| {
        let first = scope.spawn(move || ops.resume_session(&json!({"id": "job-a"})));
        asks.recv_timeout(HELD).unwrap();
        let free = take_turn(&lanes_file, Duration::ZERO).is_some();
        let other = ops.resume_session(&json!({"id": "job-idle"}));
        let to = json!({"id": "job-a", "to_config_dir": claude, "config_dir": claude});
        let command = json!({"id": "job-a", "command": "/compact"});
        let answers = [
            ops.resume_session(&json!({"id": "job-a"})),
            ops.resume_session(&to),
            ops.call(&app(), ops::SESSION_MOVE, &to),
            ops.call(&app(), ops::SESSION_COMMAND, &command),
        ];
        go.send(()).unwrap();
        assert!(first.join().unwrap().is_ok());
        assert!(free, "the turn is free during the restart");
        assert_eq!(other.unwrap(), json!({"jobId": "idle0001"}));
        for e in answers.map(Result::unwrap_err) {
            assert_eq!((e.code, e.message.as_str()), (ErrorCode::Failed, SLOW));
            assert_eq!(e.data.unwrap()["reason"], "moving");
        }
    });
}

struct Ends(Mutex<Option<LaunchError>>);

impl Launcher for Ends {
    fn run(&self, _: &Command, _: Duration) -> Result<LaunchOutput, LaunchError> {
        let how = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        Err(how.expect("the restart broke"))
    }

    fn run_pty(&self, _: &PtyScript) -> Result<bool, LaunchError> {
        Err(LaunchError::Unsupported)
    }
}

#[test]
fn a_claim_ends_with_the_restart_however_that_ends() {
    for (tag, how) in [
        ("timeout", Some(LaunchError::Timeout(60))),
        ("error", Some(LaunchError::Unsupported)),
        ("panic", None),
    ] {
        let (d, roots) = roots(&format!("resume-claim-{tag}"));
        let lanes_file = roots.lanes_file.clone();
        let launcher: Arc<dyn Launcher> = Arc::new(Ends(Mutex::new(how)));
        let s = setup_in(true, PROMPT, sessions(), roots, Some(launcher));
        job_file(&d.0.join("claude"), "done");
        let tried = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| resume(&s)));
        assert!(!matches!(tried, Ok(Ok(_))), "{tag}: {tried:?}");
        let turn = take_turn(&lanes_file, Duration::ZERO).expect(tag);
        assert!(!turn.claimed("abcd1234"), "{tag}");
    }
}

#[test]
fn a_resume_refused_under_a_trusted_parent_names_the_repository_and_lets_it_be_trusted() {
    let (d, s, fake) = control("resume-untrusted", true);
    job_file(&d.0.join("claude"), "done");
    let base = std::fs::canonicalize(&d.0).unwrap();
    let repo = base.join("w").join("news");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let folder = repo.to_string_lossy().into_owned();
    let mut projects = serde_json::Map::new();
    let parent = base.join("w").to_string_lossy().into_owned();
    projects.insert(parent, json!({"hasTrustDialogAccepted": true}));
    projects.insert(folder.clone(), json!({"hasTrustDialogAccepted": false}));
    let login = json!({ "projects": projects });
    std::fs::write(base.join(".claude.json"), login.to_string()).unwrap();
    {
        let mut list = s.ops.sessions.lock().unwrap();
        list[0]["cwd"] = json!(folder);
        list[0]["configDir"] = json!(base);
    }
    let words = format!(
        "Workspace not trusted. Run `claude` in {folder} once and accept the trust prompt, then retry."
    );
    fake.push_output(Ok(LaunchOutput::failed(1, &words)));
    assert_eq!(resume(&s), Err((ErrorCode::Failed, words)));
    assert!(s.ops.refused_at(&folder).is_some());
}
