use super::*;

impl Setup {
    fn new_daemon(&mut self) {
        self.ops = ClaudeDelegate::open(self.dir.clone()).with_pids(self.pids.clone());
        self.ops.set_source(self.fake.clone());
    }

    fn leaves(&self, args: Value, at: f64) {
        claude_late::save(&self.dir, &claude_late::Late { at, args }).unwrap();
    }

    fn left(&self) -> usize {
        claude_late::files(&self.dir).len()
    }

    fn logged(&self) -> Vec<Value> {
        std::fs::read_to_string(claude_log::path(&self.dir))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

#[test]
fn a_job_that_ended_while_no_daemon_ran_is_recorded_by_the_next_one() {
    let mut s = setup("late", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.run(CHILD, 2, CLI);
    s.started(&job, CHILD).unwrap();
    s.new_daemon();
    assert!(s.ops.late(T0 + 5.0).is_empty());
    s.ops.sweep(T0 + 5.0);
    assert_eq!(s.jobs().len(), 1, "it still runs, so it still counts");

    s.pids.stop(CHILD);
    s.leaves(
        json!({"job": job, "ok": true, "tokens": 42, "session": "s1"}),
        T0 + 9.0,
    );
    assert!(s.ops.late(T0 + 10.0).is_empty(), "its command is still up");
    assert_eq!(s.left(), 1);
    s.exits();
    assert_eq!(s.ops.late(T0 + 60.0).len(), 1);
    assert_eq!(s.left(), 0);
    let logged = s.logged();
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["tokens"], 42);
    assert_eq!(logged[0]["at"], T0 + 9.0);
    assert!(s.jobs().is_empty());
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.ops.late(T0 + 70.0).is_empty());
}

#[test]
fn a_limit_a_late_report_names_is_recorded_too() {
    let mut s = setup("late-limit", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.exits();
    s.new_daemon();
    s.leaves(json!({"job": job, "ok": false, "error": LIMIT}), T0 + 5.0);
    assert_eq!(s.ops.late(T0 + 6.0).len(), 1);
    let hits = s.ops.quota.hits(T0 + 7.0);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].account, "b");
}

#[test]
fn a_late_report_of_no_known_job_and_a_broken_one_are_thrown_away() {
    let s = setup("late-odd", vec![], &["b"]);
    s.leaves(json!({"job": "dj-nobody", "ok": true}), T0);
    let odd = claude_late::files(&s.dir)[0].with_file_name("odd.json");
    std::fs::write(odd, "not json").unwrap();
    assert_eq!(s.left(), 2);
    assert!(s.ops.late(T0 + 1.0).is_empty());
    assert_eq!(s.left(), 0);
    assert!(s.logged().is_empty());
    let outside = claude_late::Late {
        at: T0,
        args: json!({"job": "../settings"}),
    };
    assert!(claude_late::save(&s.dir, &outside).is_err());
}

#[test]
fn two_jobs_that_ended_together_are_both_recorded_whatever_runs_first() {
    let mut s = setup("late-two", vec![], &["b"]);
    let ids = [s.job(json!({}), T0), s.job(json!({}), T0 + 1.0)];
    for (id, child) in ids.iter().zip([CHILD, CHILD + 1]) {
        s.pids.run(child, 2, CLI);
        s.started(id, child).unwrap();
        s.pids.stop(child);
        s.leaves(json!({"job": id, "ok": true, "tokens": 5}), T0 + 9.0);
    }
    s.exits();
    s.new_daemon();
    s.ops.sweep(T0 + 20.0);
    assert_eq!(s.jobs().len(), 2);
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.ops.late(T0 + 21.0).len(), 2);
    assert_eq!(s.logged().len(), 2);
    s.ops.sweep(T0 + 22.0);
    assert!(s.jobs().is_empty());
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn a_child_that_is_already_gone_still_counts_as_started() {
    let s = setup("late-start", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.started(&job, CHILD).unwrap();
    s.done(&job, T0 + 5.0).unwrap();
    assert_eq!(s.logged().len(), 1);
    let waiting = s.job(json!({}), T0 + 5.5);
    s.pids.parents.lock().unwrap().insert(CHILD + 5, CLI);
    s.started(&waiting, CHILD + 5)
        .expect("it ended and nobody has collected it yet");
    let other = s.job(json!({}), T0 + 6.0);
    s.pids.run(CHILD, 2, 1);
    assert!(
        s.started(&other, CHILD).is_err(),
        "somebody else's process is still refused"
    );
}

#[test]
fn a_report_is_kept_while_the_jobs_cannot_be_read() {
    let s = setup("late-unread", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.exits();
    s.leaves(json!({"job": job, "ok": true}), T0 + 5.0);
    let file = claude_jobs::path(&s.dir);
    let good = std::fs::read(&file).unwrap();
    std::fs::write(&file, "half a fi").unwrap();
    assert!(s.ops.late(T0 + 6.0).is_empty());
    assert_eq!(s.left(), 1);
    std::fs::write(&file, good).unwrap();
    assert_eq!(s.ops.late(T0 + 7.0).len(), 1);
}

#[test]
fn a_late_report_is_recorded_while_account_switching_is_off_and_the_login_waits() {
    let mut s = setup("late-off", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.exits();
    s.leaves(
        json!({"job": job, "ok": false, "error": "You have hit your weekly limit"}),
        T0 + 5.0,
    );
    s.fake.acting.store(false, Ordering::SeqCst);
    s.new_daemon();
    assert_eq!(s.ops.late(T0 + 6.0).len(), 1);
    assert_eq!(s.left(), 0);
    assert_eq!(s.logged().len(), 1);
    assert!(s.jobs().iter().all(|job| job.finished));
    assert!(
        s.fake.closed().is_empty(),
        "no lane changes while it is off"
    );
    assert!(s.fake.synced.lock().unwrap().is_empty());

    s.fake.acting.store(true, Ordering::SeqCst);
    s.ops.sweep(T0 + 7.0);
    s.ops.sweep(T0 + 8.0);
    assert_eq!(s.fake.synced.lock().unwrap().len(), 1, "synced once");
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
}

#[test]
fn the_log_line_is_written_before_any_lane_or_login_work() {
    let s = setup("late-first", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    *s.fake.log.lock().unwrap() = Some(claude_log::path(&s.dir));
    s.done(&job, T0 + 5.0).unwrap();
    assert_eq!(*s.fake.logged_at_work.lock().unwrap(), [1]);
    assert_eq!(s.logged().len(), 1, "counted once");
}
