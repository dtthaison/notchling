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
        claude_late::waiting(&self.dir).len()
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
    let odd = claude_late::waiting(&s.dir)[0].0.with_file_name("odd.json");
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
