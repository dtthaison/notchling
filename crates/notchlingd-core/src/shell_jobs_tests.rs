#![cfg(unix)]

use super::{Reporter, ShellJobs};
use crate::cluster_testkit::Dir;
use notchling_cluster::JobState;
use notchling_local_api::ErrorCode;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Recorder {
    got: Mutex<Vec<(String, JobState, Option<String>)>>,
    cv: Condvar,
}

impl Reporter for Recorder {
    fn report(&self, job: &str, state: JobState, detail: Option<String>) {
        self.got
            .lock()
            .unwrap()
            .push((job.to_string(), state, detail));
        self.cv.notify_all();
    }
}

impl Recorder {
    fn wait(&self, job: &str) -> (JobState, Option<String>) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut got = self.got.lock().unwrap();
        loop {
            if let Some((_, state, detail)) = got.iter().find(|(j, _, _)| j == job) {
                return (*state, detail.clone());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no report for {job}");
            got = self.cv.wait_timeout(got, left).unwrap().0;
        }
    }

    fn count(&self) -> usize {
        self.got.lock().unwrap().len()
    }
}

struct Rig {
    data: Dir,
    work: Dir,
    reporter: Arc<Recorder>,
    jobs: Arc<ShellJobs>,
}

fn rig(tag: &str) -> Rig {
    let reporter = Arc::new(Recorder::default());
    let data = Dir::new(&format!("{tag}-data"));
    let work = Dir::new(&format!("{tag}-work"));
    let jobs = ShellJobs::new(data.path().to_path_buf(), reporter.clone())
        .with_grace(Duration::from_millis(300));
    Rig {
        data,
        work,
        reporter,
        jobs,
    }
}

impl Rig {
    fn run(&self, job: &str, command: &str) -> Result<Value, notchling_local_api::ApiError> {
        self.jobs.run(&json!({
            "job": job,
            "cwd": self.work.path().to_string_lossy(),
            "command": command,
        }))
    }

    fn log(&self, job: &str) -> std::path::PathBuf {
        self.data
            .path()
            .join("cluster")
            .join("jobs")
            .join(format!("{job}.log"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.jobs.close();
    }
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

fn wait_for_file(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(path) {
            if text.ends_with('\n') {
                return text;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("no {}", path.display());
}

fn wait_gone(pid: i32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(pid), "{pid} is still running");
}

#[test]
fn shell_job_runs_and_logs() {
    let rig = rig("run");
    let started = rig.run("j-1", "printf hi").unwrap();
    assert_eq!(started["session"], "shell:j-1");
    assert_eq!(started["id"], "shell:j-1");
    let (state, detail) = rig.reporter.wait("j-1");
    assert_eq!(state, JobState::Done);
    assert_eq!(detail, None);
    assert_eq!(std::fs::read_to_string(rig.log("j-1")).unwrap(), "hi");
    let mode = std::fs::metadata(rig.log("j-1"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let dir = std::fs::metadata(rig.log("j-1").parent().unwrap())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(dir & 0o077, 0, "the jobs folder is private");
    let rows = rig.jobs.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "shell:j-1");
    assert_eq!(rows[0]["tool"], "shell");
    assert_eq!(rows[0]["group"], "completed");
    assert_eq!(rows[0]["label"], "Done");
    assert_eq!(rows[0]["command"], "printf hi");
    assert_eq!(
        rows[0]["transcriptPath"],
        json!(rig.log("j-1").to_string_lossy())
    );
    assert!(serde_json::from_value::<notchling_engine::sessions::Agent>(rows[0].clone()).is_ok());
}

#[test]
fn a_failing_command_reports_its_exit_code_and_both_streams_reach_the_log() {
    let rig = rig("fail");
    rig.run("j-2", "echo out; echo err >&2; exit 3").unwrap();
    let (state, detail) = rig.reporter.wait("j-2");
    assert_eq!(state, JobState::Failed);
    assert_eq!(detail.as_deref(), Some("exit 3"));
    let log = std::fs::read_to_string(rig.log("j-2")).unwrap();
    assert!(log.contains("out") && log.contains("err"), "{log}");
    assert_eq!(rig.jobs.rows()[0]["label"], "Failed");
}

#[test]
fn shell_stop_kills_the_group() {
    let rig = rig("stop");
    let pids = rig.work.path().join("pids");
    rig.run("j-3", "sleep 60 & echo $! > pids; wait").unwrap();
    let child: i32 = wait_for_file(&pids).trim().parse().unwrap();
    assert!(alive(child));
    assert_eq!(rig.jobs.rows()[0]["group"], "working");
    let stopped = rig.jobs.stop(&json!({"id": "shell:j-3"})).unwrap();
    assert_eq!(stopped["stopped"], true);
    let (state, _) = rig.reporter.wait("j-3");
    assert_eq!(state, JobState::Interrupted);
    wait_gone(child);
    assert_eq!(rig.jobs.rows()[0]["label"], "Stopped");
    let again = rig.jobs.stop(&json!({"job": "j-3"})).unwrap();
    assert_eq!(again["stopped"], false);
    assert_eq!(rig.reporter.count(), 1, "one report per job");
}

#[test]
fn a_job_that_ignores_term_is_killed_after_the_grace() {
    let rig = rig("kill");
    let pids = rig.work.path().join("pids");
    rig.run("j-4", "trap '' TERM; sleep 60 & echo $! > pids; wait")
        .unwrap();
    let child: i32 = wait_for_file(&pids).trim().parse().unwrap();
    let began = Instant::now();
    rig.jobs.stop(&json!({"id": "shell:j-4"})).unwrap();
    let (state, _) = rig.reporter.wait("j-4");
    assert_eq!(state, JobState::Interrupted);
    assert!(began.elapsed() >= Duration::from_millis(250));
    wait_gone(child);
}

#[test]
fn the_environment_is_scrubbed_of_notchling_and_claude_code_variables() {
    let rig = rig("env");
    std::env::set_var("NOTCHLING_T13_PROBE", "leak");
    std::env::set_var("CLAUDE_CODE_T13_PROBE", "leak");
    std::env::set_var("T13_KEPT_PROBE", "kept");
    rig.run("j-5", "env").unwrap();
    rig.reporter.wait("j-5");
    let log = std::fs::read_to_string(rig.log("j-5")).unwrap();
    assert!(!log.contains("NOTCHLING_T13_PROBE"), "{log}");
    assert!(!log.contains("CLAUDE_CODE_T13_PROBE"), "{log}");
    assert!(log.contains("T13_KEPT_PROBE=kept"), "{log}");
}

#[test]
fn a_shell_job_never_sees_the_claude_code_login_token() {
    let rig = rig("login-env");
    std::env::set_var("CLAUDE_CODE_OAUTH_TOKEN", "NL-MARKER-831");
    rig.run("j-5b", "env; echo \"argv: $0 $*\"").unwrap();
    rig.reporter.wait("j-5b");
    std::env::remove_var("CLAUDE_CODE_OAUTH_TOKEN");
    let log = std::fs::read_to_string(rig.log("j-5b")).unwrap();
    assert!(!log.contains("NL-MARKER"), "a shell job saw the token");
    assert!(
        !log.contains("CLAUDE_CODE_OAUTH_TOKEN"),
        "the variable reached the job"
    );
}

#[test]
fn the_job_runs_in_the_folder_it_was_given() {
    let rig = rig("cwd");
    rig.run("j-6", "pwd").unwrap();
    rig.reporter.wait("j-6");
    let log = std::fs::read_to_string(rig.log("j-6")).unwrap();
    let real = std::fs::canonicalize(rig.work.path()).unwrap();
    assert_eq!(Path::new(log.trim()), real);
}

#[test]
fn a_bad_request_starts_nothing() {
    let rig = rig("bad");
    let missing = rig.jobs.run(&json!({
        "job": "j-7", "cwd": "/no/such/folder-t13", "command": "true"
    }));
    assert_eq!(missing.unwrap_err().code, ErrorCode::BadRequest);
    let relative = rig
        .jobs
        .run(&json!({"job": "j-7", "cwd": "rel", "command": "true"}));
    assert_eq!(
        relative.unwrap_err().message,
        "the folder must be an absolute path"
    );
    let escape = rig.run("../x", "true");
    assert_eq!(escape.unwrap_err().message, "not a job name");
    let none = rig.jobs.run(&json!({"cwd": "/tmp"}));
    assert_eq!(none.unwrap_err().code, ErrorCode::BadRequest);
    assert!(rig.jobs.rows().is_empty());
    assert_eq!(rig.reporter.count(), 0);
}

#[test]
fn a_planted_link_is_never_followed() {
    let rig = rig("link");
    let target = rig.work.path().join("victim");
    std::fs::write(&target, "keep").unwrap();
    let jobs = rig.data.path().join("cluster/jobs");
    std::fs::create_dir_all(&jobs).unwrap();
    std::os::unix::fs::symlink(&target, jobs.join("j-8.log")).unwrap();
    assert!(rig.run("j-8", "printf pwned").is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");

    let other = Dir::new("link-other");
    let rig2 = self::rig("link2");
    std::fs::create_dir_all(rig2.data.path().join("cluster")).unwrap();
    std::os::unix::fs::symlink(other.path(), rig2.data.path().join("cluster/jobs")).unwrap();
    assert!(rig2.run("j-9", "printf pwned").is_err());
    assert!(std::fs::read_dir(other.path()).unwrap().next().is_none());
}

#[test]
fn the_same_job_twice_is_one_process() {
    let rig = rig("twice");
    let first = rig.run("j-10", "sleep 60").unwrap();
    let again = rig.run("j-10", "sleep 60").unwrap();
    assert_eq!(first["session"], again["session"]);
    assert_eq!(rig.jobs.rows().len(), 1);
}

#[test]
fn stopping_an_unknown_job_is_an_error() {
    let rig = rig("unknown");
    let e = rig.jobs.stop(&json!({"id": "shell:nope"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    let e = rig.jobs.stop(&json!({})).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
}

#[test]
fn closing_stops_what_still_runs_and_reaps_it() {
    let rig = rig("close");
    let pids = rig.work.path().join("pids");
    rig.run("j-11", "sleep 60 & echo $! > pids; wait").unwrap();
    let child: i32 = wait_for_file(&pids).trim().parse().unwrap();
    rig.jobs.close();
    wait_gone(child);
    assert_eq!(rig.jobs.rows()[0]["group"], "completed");
}

#[test]
fn old_finished_jobs_are_dropped_from_the_list() {
    let rig = rig("many");
    for n in 0..(super::KEEP + 5) {
        rig.run(&format!("j-m{n}"), "true").unwrap();
        rig.reporter.wait(&format!("j-m{n}"));
    }
    assert_eq!(rig.jobs.rows().len(), super::KEEP);
}

fn the_next_daemon(old: &Rig, tag: &str) -> Rig {
    let next = rig(tag);
    let book = |rig: &Rig| rig.data.path().join("cluster/shell-jobs.json");
    std::fs::create_dir_all(next.data.path().join("cluster")).unwrap();
    std::fs::copy(book(old), book(&next)).unwrap();
    next
}

fn row_of(rig: &Rig, job: &str) -> Value {
    let id = format!("shell:{job}");
    let rows = rig.jobs.rows();
    rows.into_iter().find(|r| r["id"] == id).unwrap_or_default()
}

#[test]
fn a_job_the_last_daemon_left_running_is_ended_and_reads_interrupted() {
    let old = rig("sj-left");
    let pid = old.run("j-left", "sleep 60").unwrap()["pid"]
        .as_i64()
        .unwrap() as i32;
    assert_eq!(old.jobs.open_rows(), ["shell:j-left"]);
    let next = the_next_daemon(&old, "sj-left-next");
    let told = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let settled = told.clone();
    next.jobs.recover(Arc::new(move |_| {
        settled.load(std::sync::atomic::Ordering::SeqCst)
    }));
    let (state, why) = next.reporter.wait("j-left");
    assert_eq!(state, JobState::Interrupted);
    assert_eq!(why.as_deref(), Some("Cut off when Notchling stopped"));
    wait_gone(pid);
    assert_eq!(row_of(&next, "j-left")["label"], "Stopped");
    assert!(next.jobs.open_rows().is_empty());
    let book = next.data.path().join("cluster/shell-jobs.json");
    assert!(book.exists(), "kept until the cluster knows");
    told.store(true, std::sync::atomic::Ordering::SeqCst);
    let end = Instant::now() + Duration::from_secs(20);
    while book.exists() {
        assert!(Instant::now() < end, "the record stays");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_end_the_cluster_never_heard_is_told_again_by_the_next_daemon() {
    let old = rig("sj-end");
    old.run("j-end", "exit 3").unwrap();
    assert_eq!(old.reporter.wait("j-end").0, JobState::Failed);
    let next = the_next_daemon(&old, "sj-end-next");
    next.jobs.recover(Arc::new(|_| false));
    let (state, why) = next.reporter.wait("j-end");
    assert_eq!((state, why.as_deref()), (JobState::Failed, Some("exit 3")));
    assert!(row_of(&next, "j-end").is_null(), "it isn't listed again");
}

fn starts_and_ends_unseen(rig: &Rig, job: &str, command: &str) -> u32 {
    starts_and_ends_unseen_with(rig, job, command, |_| {})
}

fn starts_and_ends_unseen_with(
    rig: &Rig,
    job: &str,
    command: &str,
    while_it_runs: impl FnOnce(u32),
) -> u32 {
    use std::os::unix::process::CommandExt;
    let mut leader = std::process::Command::new("/bin/sh")
        .args(["-c", &format!("{command}\nread go")])
        .current_dir(rig.work.path())
        .stdin(std::process::Stdio::piped())
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = leader.id();
    let start = crate::process_facts::start_time(pid).unwrap();
    let (_, session) = crate::process_facts::places(std::process::id()).unwrap();
    while_it_runs(pid);
    drop(leader.stdin.take());
    leader.wait().unwrap();
    let log = rig.data.path().join("cluster/jobs/unseen.log");
    let process = json!({"pid": pid, "start": start});
    let kept = json!({"command": command, "cwd": rig.work.path(), "log": log,
        "process": process, "session": session, "started_ms": crate::acting_ops::now_ms()});
    let folder = rig.data.path().join("cluster");
    std::fs::create_dir_all(&folder).unwrap();
    let mut book = serde_json::Map::new();
    book.insert(job.to_string(), kept);
    std::fs::write(
        folder.join("shell-jobs.json"),
        Value::Object(book).to_string(),
    )
    .unwrap();
    pid
}

const UNSEEN: &str = "Ended while Notchling wasn't running, result unknown";

#[test]
fn a_job_that_ended_on_its_own_is_not_said_to_be_cut_off() {
    let next = rig("sj-unseen");
    starts_and_ends_unseen(&next, "j-unseen", "true");
    next.jobs.recover(Arc::new(|_| false));
    let (state, why) = next.reporter.wait("j-unseen");
    assert_eq!(state, JobState::Interrupted);
    assert_eq!(why.as_deref(), Some(UNSEEN));
    assert_eq!(row_of(&next, "j-unseen")["detail"], UNSEEN);
}

#[test]
fn what_a_job_left_in_its_group_is_ended_when_only_the_leader_is_gone() {
    let next = rig("sj-orphan");
    let command = "(trap '' TERM; sleep 60 & echo $! > pids; wait) &";
    starts_and_ends_unseen(&next, "j-orphan", command);
    let pids = next.work.path().join("pids");
    let child: i32 = wait_for_file(&pids).trim().parse().unwrap();
    next.jobs.recover(Arc::new(|_| false));
    let (_, why) = next.reporter.wait("j-orphan");
    assert_eq!(why.as_deref(), Some("Cut off when Notchling stopped"));
    wait_gone(child);
}

#[test]
fn a_group_whose_member_still_has_its_own_parent_is_left_alone() {
    use std::os::unix::process::CommandExt;
    let next = rig("sj-pipe");
    let mut second = None;
    starts_and_ends_unseen_with(&next, "j-pipe", "true", |leader| {
        let group = i32::try_from(leader).unwrap();
        let mut piped = std::process::Command::new("/bin/sleep");
        second = Some(piped.arg("60").process_group(group).spawn().unwrap());
    });
    let mut second = second.unwrap();
    next.jobs.recover(Arc::new(|_| false));
    let (_, why) = next.reporter.wait("j-pipe");
    let still_runs = second.try_wait().unwrap().is_none();
    second.kill().unwrap();
    second.wait().unwrap();
    assert!(still_runs);
    assert_eq!(why.as_deref(), Some(UNSEEN));
}

#[test]
fn only_init_and_a_user_systemd_take_in_orphans() {
    let adopts = super::kept::adopts_orphans;
    assert!(adopts(1, None));
    assert!(adopts(900, Some("systemd\n")));
    assert!(!adopts(900, Some("zsh\n")));
    assert!(!adopts(900, None));
}

fn left_alone_when_the_book_says(tag: &str, field: &str, value: Value) {
    let next = rig(tag);
    let pid = starts_and_ends_unseen(&next, "j-other", "sleep 60 &");
    let file = next.data.path().join("cluster/shell-jobs.json");
    let mut book: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    book["j-other"][field] = value;
    std::fs::write(&file, book.to_string()).unwrap();
    next.jobs.recover(Arc::new(|_| false));
    let (_, why) = next.reporter.wait("j-other");
    let still_runs = crate::process_facts::group_alive(pid);
    super::signal_group(pid, super::KILL);
    assert!(still_runs);
    assert_eq!(why.as_deref(), Some(UNSEEN));
}

#[test]
fn a_group_of_another_login_session_is_left_alone() {
    let (_, own) = crate::process_facts::places(std::process::id()).unwrap();
    left_alone_when_the_book_says("sj-other", "session", json!(own + 1));
}

#[test]
fn a_group_kept_from_before_this_boot_is_left_alone() {
    let booted = crate::process_facts::booted_ms().unwrap();
    left_alone_when_the_book_says("sj-reboot", "started_ms", json!(booted - 1_000));
}
