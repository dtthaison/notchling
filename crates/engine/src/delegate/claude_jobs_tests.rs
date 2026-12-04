use super::*;
use std::collections::{HashMap, HashSet};

fn file(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-claude-jobs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    path(&dir)
}

fn clean(file: &Path) {
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[derive(Default)]
pub struct FakePids {
    pub starts: Mutex<HashMap<u32, u64>>,
    pub groups: Mutex<HashSet<u32>>,
    pub seen: Mutex<Vec<Seen>>,
    pub scans: std::sync::atomic::AtomicUsize,
}

impl FakePids {
    fn run(&self, pid: u32, start: u64) {
        self.starts.lock().unwrap().insert(pid, start);
    }
    fn stop(&self, pid: u32) {
        self.starts.lock().unwrap().remove(&pid);
    }
}

impl Pids for FakePids {
    fn start_of(&self, pid: u32) -> Option<u64> {
        self.starts.lock().unwrap().get(&pid).copied()
    }
    fn group_alive(&self, pgid: u32) -> bool {
        self.groups.lock().unwrap().contains(&pgid)
    }
    fn parent_of(&self, _pid: u32) -> Option<u32> {
        None
    }
    fn scan(&self) -> Vec<Seen> {
        self.scans.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.seen.lock().unwrap().clone()
    }
}

fn job(id: &str, lane: Option<&str>, started: f64, secs: f64) -> Job {
    Job {
        id: id.into(),
        account: "b".into(),
        email: "b@x.com".into(),
        lane: lane.map(String::from),
        started,
        deadline: started + secs,
        cli: Some(Proc {
            pid: 10,
            start: Some(1),
        }),
        child: None,
        finished: false,
        opened: false,
        format: FORMAT,
    }
}

fn lanes(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn a_job_past_its_deadline_is_kept_while_its_cli_runs() {
    let pids = FakePids::default();
    pids.run(10, 1);
    let j = job("j", Some("lane-b"), 100.0, 60.0);
    assert!(!j.ended(1e9, &pids));
    assert!(plan(&[j], &lanes(&["lane-b"]), 1e9, &pids).close.is_empty());
}

#[test]
fn a_job_past_its_deadline_is_kept_while_its_child_runs() {
    let pids = FakePids::default();
    pids.run(20, 5);
    let mut j = job("j", Some("lane-b"), 100.0, 60.0);
    j.child = Some(Proc {
        pid: 20,
        start: Some(5),
    });
    assert!(!j.ended(1e9, &pids));
    pids.stop(20);
    pids.groups.lock().unwrap().insert(20);
    assert!(!j.ended(1e9, &pids), "the child's group still runs");
    pids.groups.lock().unwrap().clear();
    assert!(j.ended(101.0, &pids));
}

#[test]
fn a_reused_pid_is_not_the_job() {
    let pids = FakePids::default();
    pids.run(10, 999);
    pids.run(20, 999);
    let mut j = job("j", None, 100.0, 60.0);
    j.child = Some(Proc {
        pid: 20,
        start: Some(5),
    });
    assert!(!j.live(&pids));
}

#[test]
fn without_a_child_pid_the_deadline_covers_a_child_that_may_run() {
    let pids = FakePids::default();
    let j = job("j", Some("lane-b"), 100.0, 60.0);
    assert!(!j.ended(200.0, &pids));
    assert!(j.ended(100.0 + 60.0 + MARGIN_SECS + 1.0, &pids));
}

#[test]
fn a_finished_job_ends_once_its_child_group_is_gone() {
    let pids = FakePids::default();
    pids.run(10, 1);
    let mut j = job("j", Some("lane-b"), 100.0, 60.0);
    j.finished = true;
    assert!(j.ended(101.0, &pids), "the cli itself said it was done");
}

#[test]
fn a_temporary_lane_closes_only_when_every_job_on_it_ended() {
    let pids = FakePids::default();
    pids.run(10, 1);
    let mut gone = job("j1", Some("lane-b"), 100.0, 60.0);
    gone.finished = true;
    let running = job("j2", Some("lane-b"), 100.0, 60.0);
    let p = plan(&[gone.clone(), running], &lanes(&["lane-b"]), 1e9, &pids);
    assert!(p.close.is_empty());
    assert!(p.drop.is_empty());
    let p = plan(&[gone], &lanes(&["lane-b"]), 1e9, &pids);
    assert_eq!(
        p.close,
        vec![("lane-b".to_string(), vec!["j1".to_string()])]
    );
}

#[test]
fn a_temporary_lane_with_no_job_is_closed() {
    let pids = FakePids::default();
    let p = plan(&[], &lanes(&["lane-b"]), 0.0, &pids);
    assert_eq!(p.close, vec![("lane-b".to_string(), Vec::new())]);
}

#[test]
fn a_job_on_a_lane_that_is_not_temporary_is_only_dropped() {
    let pids = FakePids::default();
    let mut j = job("j", Some("mine"), 100.0, 60.0);
    j.finished = true;
    let p = plan(&[j], &[], 0.0, &pids);
    assert!(p.close.is_empty());
    assert_eq!(p.drop, vec!["j".to_string()]);
}

#[test]
fn the_main_login_is_busy_while_a_main_job_lives() {
    let f = file("main");
    let pids = FakePids::default();
    pids.run(10, 1);
    begin(&f, job("j", None, 100.0, 60.0)).unwrap();
    assert!(main_login_busy(&f, 1e9, &pids));
    pids.stop(10);
    assert!(!main_login_busy(&f, 1e9, &pids));
    clean(&f);
}

#[test]
fn change_and_remove_keep_the_other_jobs() {
    let f = file("change");
    begin(&f, job("j1", None, 100.0, 60.0)).unwrap();
    begin(&f, job("j2", None, 100.0, 60.0)).unwrap();
    let changed = change(&f, "j1", |j| j.finished = true).unwrap().unwrap();
    assert!(changed.finished);
    assert!(change(&f, "nope", |_| {}).unwrap().is_none());
    remove(&f, &["j1".to_string()]).unwrap();
    let left: Vec<String> = load(&f).into_iter().map(|j| j.id).collect();
    assert_eq!(left, vec!["j2".to_string()]);
    clean(&f);
}

#[test]
fn only_the_cli_that_got_the_job_may_report_it() {
    let j = job("j", None, 100.0, 60.0);
    assert!(j.from_caller(Some(10)));
    assert!(!j.from_caller(Some(11)));
    assert!(!j.from_caller(None));
}

#[test]
fn job_ids_are_128_bit_random() {
    let a = new_id().unwrap();
    let b = new_id().unwrap();
    assert_ne!(a, b);
    assert_eq!(a.len(), "dj-".len() + 32);
}

fn carrying(pid: u32, dir: Option<&str>, job: Option<&str>) -> Seen {
    Seen {
        pid,
        config_dir: dir.map(String::from),
        job: job.map(String::from),
    }
}

#[test]
fn a_job_without_a_child_lives_while_a_process_carries_its_id() {
    let pids = FakePids::default();
    let j = job("dj-1", Some("lane-b"), 100.0, 60.0);
    pids.seen
        .lock()
        .unwrap()
        .push(carrying(77, None, Some("dj-1")));
    assert!(!j.ended(1e9, &pids));
    assert!(
        plan(std::slice::from_ref(&j), &lanes(&["lane-b"]), 1e9, &pids)
            .close
            .is_empty()
    );
    pids.seen.lock().unwrap().clear();
    assert!(j.ended(1e9, &pids));
    let mut other = j.clone();
    other.id = "dj-2".into();
    pids.seen
        .lock()
        .unwrap()
        .push(carrying(77, None, Some("dj-1")));
    assert!(other.ended(1e9, &pids));
}

#[test]
fn the_process_scan_runs_only_when_nothing_else_tells() {
    let pids = FakePids::default();
    pids.run(10, 1);
    let j = job("dj-1", None, 100.0, 60.0);
    assert!(j.live(&pids));
    let scan = Scan::new(&pids);
    let mut done = j.clone();
    done.finished = true;
    let mut gone = j.clone();
    gone.id = "dj-2".into();
    gone.cli = None;
    assert!(done.ended_in(1e9, &scan));
    assert!(gone.ended_in(1e9, &scan));
    assert!(!scan.uses("/lanes/b"));
    assert_eq!(pids.scans.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_lane_is_in_use_while_a_process_runs_on_its_folder_or_a_session_lives_there() {
    let pids = FakePids::default();
    let root = std::env::temp_dir().join(format!("nl-lane-in-use-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let lane = root.join("lane-b");
    std::fs::create_dir_all(lane.join("sessions")).unwrap();
    let path = lane.to_string_lossy().to_string();
    assert!(!lane_in_use(&Scan::new(&pids), &path));
    pids.seen
        .lock()
        .unwrap()
        .push(carrying(5, Some(&format!("{path}/")), None));
    assert!(lane_in_use(&Scan::new(&pids), &path));
    assert!(!lane_in_use(&Scan::new(&pids), &format!("{path}-other")));
    assert!(!lane_in_use(&Scan::new(&pids), ""));
    pids.seen.lock().unwrap().clear();
    std::fs::write(lane.join("sessions").join("42.json"), r#"{"pid":42}"#).unwrap();
    assert!(!lane_in_use(&Scan::new(&pids), &path), "pid 42 is gone");
    pids.run(42, 9);
    assert!(lane_in_use(&Scan::new(&pids), &path));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_environment_names_the_lane_folder_and_the_job() {
    let seen = Seen::from_env(
        3,
        [
            "HOME=/x",
            "CLAUDE_CONFIG_DIR=/lanes/b",
            "NOTCHLING_DELEGATE_JOB=dj-9",
            "BROKEN",
        ],
    );
    assert_eq!(seen, carrying(3, Some("/lanes/b"), Some("dj-9")));
    assert!(seen.matters());
    assert!(!Seen::from_env(3, ["HOME=/x"]).matters());
}

#[test]
fn an_old_record_that_opened_its_lane_is_read_and_new_records_still_say_opened() {
    let file = file("old-format");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        r#"[{"id":"dj-1","account":"b","email":"b@x.com","lane":"lane-b","opened":true,"started":1.0,"deadline":2.0},
           {"id":"dj-2","account":"b","email":"b@x.com","lane":"lane-c","opened":false,"started":1.0,"deadline":2.0}]"#,
    )
    .unwrap();
    let jobs = load(&file);
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].legacy_owner(), Some("lane-b"));
    assert_eq!(jobs[1].legacy_owner(), None);
    let mut new = job("dj-3", Some("lane-b"), 1.0, 1.0);
    new.opened = true;
    assert_eq!(new.legacy_owner(), None);
    let text = serde_json::to_value(&new).unwrap();
    assert_eq!(text["opened"], true);
    assert_eq!(text["format"], FORMAT);
    clean(&file);
}
