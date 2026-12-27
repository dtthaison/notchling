use super::*;
use notchling_engine::control::{LaunchError, PtyScript};
use notchling_engine::lanes::take_turn;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

const RUNNING: &str = "That session is still running.";
const UNSURE: &str = "Notchling can't tell whether this session is still running.";
const SLOW: &str = "Claude Code hasn't started this session yet. Try again in a minute.";
const LOOK: Duration = Duration::from_millis(150);

fn record(base: &Path, job: &str, record: &Value) {
    let dir = base.join("jobs").join(job);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.json"), record.to_string()).unwrap();
}

fn session_file(base: &Path, text: &str) {
    let dir = base.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{}.json", std::process::id())), text).unwrap();
}

fn refused(message: &str) -> Result<Value, (ErrorCode, String)> {
    Err((ErrorCode::BadRequest, message.to_string()))
}

fn started() -> Result<Value, (ErrorCode, String)> {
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
