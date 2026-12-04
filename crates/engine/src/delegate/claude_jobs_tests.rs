use super::*;

fn file(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-claude-jobs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    path(&dir)
}

fn job(id: &str, lane: Option<&str>, opened: bool, started: f64, secs: f64) -> Job {
    Job {
        id: id.into(),
        account: "b".into(),
        email: "b@x.com".into(),
        lane: lane.map(String::from),
        opened,
        started,
        deadline: started + secs,
    }
}

fn clean(file: &Path) {
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_lane_the_job_opened_is_closed_when_its_last_job_finishes() {
    let f = file("last");
    begin(&f, job("j1", Some("lane-b"), true, 100.0, 60.0)).unwrap();
    begin(&f, job("j2", Some("lane-b"), true, 110.0, 60.0)).unwrap();
    let (_, close) = finish(&f, "j1").unwrap().unwrap();
    assert!(close.is_empty());
    let (done, close) = finish(&f, "j2").unwrap().unwrap();
    assert_eq!(done.id, "j2");
    assert_eq!(close, vec!["lane-b".to_string()]);
    assert!(load(&f).is_empty());
    clean(&f);
}

#[test]
fn a_lane_that_was_there_before_is_never_closed() {
    let f = file("own");
    begin(&f, job("j1", Some("lane-b"), false, 100.0, 60.0)).unwrap();
    begin(&f, job("j2", None, false, 100.0, 60.0)).unwrap();
    assert!(finish(&f, "j1").unwrap().unwrap().1.is_empty());
    assert!(finish(&f, "j2").unwrap().unwrap().1.is_empty());
    clean(&f);
}

#[test]
fn an_unknown_or_finished_job_is_none() {
    let f = file("unknown");
    assert!(finish(&f, "nope").unwrap().is_none());
    begin(&f, job("j1", None, false, 100.0, 60.0)).unwrap();
    assert!(finish(&f, "j1").unwrap().is_some());
    assert!(finish(&f, "j1").unwrap().is_none());
    clean(&f);
}

#[test]
fn only_jobs_past_their_deadline_and_margin_are_swept() {
    let f = file("sweep");
    begin(&f, job("old", Some("lane-b"), true, 100.0, 60.0)).unwrap();
    begin(&f, job("live", Some("lane-c"), true, 100.0, 6000.0)).unwrap();
    let now = 100.0 + 60.0 + MARGIN_SECS;
    assert!(sweep(&f, now).unwrap().jobs.is_empty());
    let ended = sweep(&f, now + 1.0).unwrap();
    assert_eq!(ended.jobs.len(), 1);
    assert_eq!(ended.close, vec!["lane-b".to_string()]);
    assert_eq!(load(&f).len(), 1);
    clean(&f);
}

#[test]
fn a_swept_lane_stays_when_a_live_job_still_uses_it() {
    let f = file("shared");
    begin(&f, job("old", Some("lane-b"), true, 100.0, 60.0)).unwrap();
    begin(&f, job("live", Some("lane-b"), true, 100.0, 6000.0)).unwrap();
    let ended = sweep(&f, 1000.0).unwrap();
    assert_eq!(ended.jobs.len(), 1);
    assert!(ended.close.is_empty());
    clean(&f);
}

#[test]
fn the_main_login_is_busy_only_while_a_job_on_it_is_in_time() {
    let f = file("main");
    assert!(!main_login_busy(&f, 100.0));
    begin(&f, job("lane", Some("lane-b"), true, 100.0, 60.0)).unwrap();
    assert!(!main_login_busy(&f, 120.0));
    begin(&f, job("main", None, false, 100.0, 60.0)).unwrap();
    assert!(main_login_busy(&f, 120.0));
    assert!(!main_login_busy(&f, 100.0 + 60.0 + MARGIN_SECS + 1.0));
    finish(&f, "main").unwrap();
    assert!(!main_login_busy(&f, 120.0));
    clean(&f);
}

#[test]
fn a_delegation_owned_lane_is_known_by_its_name() {
    let f = file("owns");
    begin(&f, job("j1", Some("lane-b"), true, 100.0, 60.0)).unwrap();
    begin(&f, job("j2", Some("lane-c"), false, 100.0, 60.0)).unwrap();
    assert!(owns_lane(&f, "lane-b"));
    assert!(!owns_lane(&f, "lane-c"));
    clean(&f);
}

#[test]
fn job_ids_differ() {
    assert_ne!(new_id(1.0), new_id(1.0));
}
