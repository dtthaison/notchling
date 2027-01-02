use super::setup_parts_review_tests::{FakeBuilder, Gate, Rig};
use super::setup_queue::{QueuedJob, SetupQueue, FILE};
use super::setup_queue_tests::{allow, git, mark_started, real_rig};
use crate::checks_mistakes_build::folder_for;
use crate::checks_upgrades::project_key;
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_local_api::ops;
use notchling_work::checks::upgrades::{JobState, Jobs, Row};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";

struct Lane {
    r: Rig,
    main: String,
    lane: String,
    consent: String,
    builder: Arc<FakeBuilder>,
}

fn ticked_in_a_worktree(tag: &str, jobs: &[&str]) -> Lane {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = real_rig(tag, &[], &builder, false);
    let main = r.project.clone();
    let lane = main.with_file_name("lane");
    let at = lane.display().to_string();
    git(&main, &["worktree", "add", "-q", "-b", "lane", &at]);
    let lane = std::fs::canonicalize(lane).unwrap();
    let (link, aside) = (lane.join(".git"), lane.join("git-link"));
    std::fs::rename(&link, &aside).unwrap();
    r.project = lane;
    let (consent, _) = allow(&r, jobs);
    std::fs::rename(&aside, &link).unwrap();
    let lane = r.path();
    r.project = main;
    Lane {
        main: r.path(),
        r,
        lane,
        consent,
        builder,
    }
}

impl Lane {
    fn waiting(&self) -> Vec<QueuedJob> {
        SetupQueue::new(&self.r.data).waiting(None).unwrap()
    }

    fn places(&self) -> Vec<(String, String)> {
        let rows = self.waiting().into_iter();
        rows.map(|q| (q.job, q.project)).collect()
    }

    fn edit_queue(&self, change: impl FnOnce(&mut Vec<Value>)) {
        let file = self.r.data.join(FILE);
        let mut rows = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        change(&mut rows);
        std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
    }

    fn fold(&self) {
        self.r.asks.offer_tick(&[]);
    }

    fn rows(&self) -> Vec<Row> {
        Jobs::new(&self.r.data).rows(None)
    }

    fn until(&self, what: &str, ready: impl Fn(&[Row]) -> bool) -> Vec<Row> {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            self.r.wait_builder();
            let rows = self.rows();
            if ready(&rows) {
                return rows;
            }
            assert!(Instant::now() < until, "{what}: {rows:?}");
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }

    fn setup(&self) -> Value {
        let args = json!({"path": self.main});
        let list = self
            .r
            .checks
            .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
            .unwrap();
        let setups = list["setups"].as_array().cloned().unwrap_or_default();
        let own = setups.into_iter().find(|s| s["consentId"] == self.consent);
        own.unwrap_or_else(|| panic!("{list}"))
    }
}

#[test]
fn a_ticked_upgrade_waiting_in_a_worktree_moves_to_the_project_once_and_runs() {
    let l = ticked_in_a_worktree("lane-moves", &[FMT, DENY]);
    let (own, _) = allow(&l.r, &[FMT]);
    assert_eq!(l.waiting().len(), 3);
    l.fold();
    let of = |job: &str| (job.to_string(), l.main.clone());
    assert_eq!(l.places(), [of(FMT), of(DENY)]);
    assert_eq!(l.waiting()[0].consent_id, own);
    assert_eq!(l.waiting()[1].consent_id, l.consent);
    let setup = l.setup();
    assert_eq!(setup["project"], l.main.as_str(), "{setup}");
    assert_eq!(setup["jobs"][1]["state"], "waiting", "{setup}");
    l.fold();
    assert_eq!(l.places().len(), 2);

    l.r.acting.store(true, Ordering::SeqCst);
    l.r.checks.resume_setup_queues();
    let ended = |rows: &[Row]| {
        let over = |r: &Row| r.builder.is_some() && !r.busy();
        rows.len() == 2 && rows.iter().all(over) && l.waiting().is_empty()
    };
    let rows = l.until("both ran", ended);
    assert!(rows.iter().all(|row| row.project == l.main), "{rows:?}");
    assert_eq!(l.builder.briefs().len(), 2);
    let briefs = l.builder.briefs();
    assert!(briefs.iter().all(|brief| !brief.contains(&l.lane)));
}

#[test]
fn an_upgrade_the_user_did_not_see_like_this_is_refused_after_the_move_too() {
    let l = ticked_in_a_worktree("lane-unseen", &[FMT]);
    l.edit_queue(|rows| rows[0]["briefHash"] = json!("0".repeat(64)));
    l.fold();
    l.r.acting.store(true, Ordering::SeqCst);
    l.r.checks.resume_setup_queues();
    let refused = |rows: &[Row]| rows.iter().any(|r| r.state == JobState::Failed);
    let rows = l.until("refused", refused);
    assert!(rows[0].builder.is_none(), "{rows:?}");
    assert!(l.builder.briefs().is_empty());
}

#[test]
fn nothing_moves_while_the_worktrees_own_queue_is_at_work() {
    let l = ticked_in_a_worktree("lane-busy", &[FMT, DENY]);
    mark_started(&l.r);
    l.fold();
    assert!(l.places().iter().all(|(_, project)| *project == l.lane));
}

#[test]
fn a_leftover_of_a_waiting_upgrade_goes_when_empty_and_is_named_when_not() {
    let l = ticked_in_a_worktree("lane-leftover", &[FMT, DENY]);
    let place = |branch: &str| -> PathBuf {
        folder_for(&l.r.data, &format!("{}-{branch}", project_key(&l.lane)))
    };
    for branch in ["agent/empty", "agent/full"] {
        let at = place(branch);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let at = at.display().to_string();
        git(&l.r.project, &["worktree", "add", "-q", "-b", branch, &at]);
    }
    std::fs::write(place("agent/full").join("new.txt"), "x").unwrap();
    l.edit_queue(|rows| {
        rows[0]["leftover"] = json!("agent/empty");
        rows[1]["leftover"] = json!("agent/full");
    });
    l.fold();
    assert!(!place("agent/empty").exists());
    assert!(place("agent/full").join("new.txt").is_file());
    let waiting = l.waiting();
    assert!(waiting[0].kept.is_empty() && waiting[0].leftover.is_none());
    assert_eq!(waiting[1].kept[0].branch, "agent/full");
    let named = PathBuf::from(&waiting[1].kept[0].folder);
    assert_eq!(named, place("agent/full"));
}
