use super::*;
use crate::bots_build_ci::log_unread;
use notchling_work::bots::build_state::BuildState;

const REFUSED: &str = "protected_path .github/workflows/x.yml";
const TOO_LARGE: &str = "17 files and 423 lines";

impl Rig {
    fn no_notes(&self) {
        std::fs::create_dir_all(self.dir.join("data")).unwrap();
        std::fs::write(self.dir.join("data/bots"), "in the way").unwrap();
    }

    fn on_disk(&mut self) -> rusqlite::Connection {
        let (item, dir) = (self.item(), self.dir.join("db"));
        let store = BotStore::open(&dir).unwrap();
        let repo = self.store.project_repo("proj").unwrap().unwrap();
        store.set_project_repo(&repo).unwrap();
        store.insert_item(&item).unwrap();
        store.upsert_instance(&the_builder()).unwrap();
        self.store = Arc::new(store);
        rusqlite::Connection::open(dir.join(notchling_engine::store::DB_NAME)).unwrap()
    }

    fn counted(&self, change: impl FnOnce(&mut BuildState)) {
        let mut state = self.store.build_state(ITEM).unwrap();
        change(&mut state);
        self.store.save_build_state(ITEM, &state).unwrap();
    }

    fn note(&self, n: u32) -> Option<String> {
        self.store.run_note(&format!("run-{n}")).unwrap()
    }

    fn checked(&self, steps: Vec<CheckStep>, repro: Option<Repro<CheckResult>>) {
        self.fakes.checks.enqueue(Ok(ChecksResult::Completed {
            node: "m1".into(),
            result: ResultV1 {
                job: "j".into(),
                sha: "h".into(),
                steps,
                repro,
            },
            outputs: vec![],
        }));
    }
}

struct Writes {
    fakes: Arc<BuildFakes>,
    script: Mutex<Vec<&'static str>>,
}

impl Write for Writes {
    fn write(&self, request: WriteRequest) -> Result<WriteResult, BuildFailure> {
        self.fakes.write(request)
    }

    fn write_run(
        &self,
        request: WriteRequest,
        ctl: &WriteCtl<'_>,
    ) -> Result<WriteResult, BuildFailure> {
        let done = self.write(request);
        match self.script.lock().unwrap().pop() {
            Some("") | None => done,
            Some(reason) => {
                match reason {
                    "refused" => (ctl.refused)(REFUSED.to_string()),
                    "too_large" => (ctl.refused)(TOO_LARGE.to_string()),
                    _ => {}
                }
                Err(BuildFailure { reason })
            }
        }
    }
}

fn writes(r: &Rig, script: &[&'static str]) -> Arc<BuildParts> {
    let mut parts = r.parts(None);
    Arc::get_mut(&mut parts).unwrap().write = Arc::new(Writes {
        fakes: r.fakes.clone(),
        script: Mutex::new(script.iter().rev().copied().collect()),
    });
    parts
}

#[test]
fn a_refused_writer_run_keeps_the_notes_and_names_the_refused_files() {
    let r = rig("write-refused");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Changes);
    r.wrote("lost", false);
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    let parts = writes(&r, &["", "refused", ""]);
    let out = r.run_on(Flavor::Feature, parts, CancelToken::new());
    assert_eq!(out, RecipeOutcome::Pass);
    let calls = r.fakes.write.calls();
    assert_eq!(calls[1].feedback, ["rename the helper"]);
    assert_eq!(calls[2].feedback[0], "rename the helper");
    let said = &calls[2].feedback[1];
    assert!(said.contains("refused"), "{said}");
    assert!(said.contains(REFUSED), "{said}");
    assert!(!said.contains("put back"), "{said}");
    assert_eq!(calls[2].feedback.len(), 2);
}

#[test]
fn a_change_too_large_twice_goes_to_the_user() {
    let r = rig("too-large");
    for _ in 0..3 {
        r.wrote("lost", false);
    }
    let parts = writes(&r, &["too_large"; 3]);
    let out = r.run_on(Flavor::Feature, parts, CancelToken::new());
    assert_eq!(out, RecipeOutcome::Blocked);
    let calls = r.fakes.write.calls();
    assert_eq!(calls.len(), 2);
    let said = &calls[1].feedback[0];
    assert!(said.contains(TOO_LARGE), "{said}");
    assert!(!said.contains("put back"), "{said}");
    assert_eq!(r.item().state, State::Stuck);
    assert_eq!(r.told(), [Told::StuckOn(Lasting::Large)]);
    assert_eq!(r.note(1).as_deref(), Some("too_large"));
}

#[test]
fn limited_runs_are_counted_when_only_the_row_can_be_written() {
    let r = rig("limited-row");
    r.no_notes();
    let parts = writes(&r, &["limit"; 9]);
    for _ in 0..9 {
        r.wrote("lost", false);
        r.run_on(Flavor::Feature, parts.clone(), CancelToken::new());
        r.wake_up();
    }
    assert_eq!(r.fakes.write.calls().len(), 6);
    assert_eq!(r.item().state, State::Stuck);
}

#[test]
fn a_slow_check_is_counted_when_only_the_row_can_be_written() {
    let r = rig("slow-row");
    r.no_notes();
    let slow = || r.checked(vec![step("clippy", CheckResult::Timeout)], None);
    r.wrote("h1", false);
    slow();
    r.wrote("h2", false);
    r.fakes.checks.enqueue(Ok(ChecksResult::NoMachine));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    r.wake_up();
    slow();
    r.wrote("h3", false);
    r.full(None);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert_eq!(r.fakes.write.calls().len(), 2);
    assert_eq!(r.told().last(), Some(&Told::StuckOn(Lasting::Slow)));
}

#[test]
fn a_cut_run_is_counted_in_the_row_too() {
    let r = rig("cut-row");
    for (cut, runs, counted) in [(0, 0, 1), (3, 1, 3)] {
        r.counted(|state| {
            state.writer_runs = 1;
            state.cut = cut;
        });
        let new = notchling_work::bots::outputs::NewOutput {
            kind: super::super::super::RESUME_KIND,
            mime: "application/json",
            run: &format!("cut-{cut}"),
            item: Some(ITEM),
            bot: "builder",
            project: "proj",
            trust: notchling_work::bots::outputs::Trust::Code,
            created_ms: 1,
        };
        let saved = serde_json::json!({"feedback": [], "test": null, "writing": false});
        OutputStore::new(&r.dir.join("data"))
            .put(&r.store, &new, saved.to_string().as_bytes())
            .unwrap();
        r.pre.enqueue(Gate0::Outside("github_down"));
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        let state = r.store.build_state(ITEM).unwrap();
        assert_eq!((state.writer_runs, state.cut), (runs, counted), "{cut}");
        r.wake_up();
    }
}

#[test]
fn a_build_that_can_save_nothing_waits_and_starts_no_run() {
    let mut r = rig("unsaved");
    r.no_notes();
    let db = r.on_disk();
    db.execute_batch(
        "CREATE TRIGGER no_room BEFORE UPDATE OF writer_runs ON work_items
         BEGIN SELECT RAISE(FAIL, 'no room'); END;",
    )
    .unwrap();
    r.ready_to_publish();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert!(r.fakes.write.calls().is_empty());
    assert_eq!(r.item().state, State::Parked(Resume::Building));
    assert_eq!(r.item().detail.as_deref(), Some("unsaved"));
    assert_eq!(r.note(1).as_deref(), Some("unsaved"));
    assert_eq!(r.told(), [Told::Parked(Detail::Unsaved)]);

    db.execute_batch("DROP TRIGGER no_room").unwrap();
    r.wake_up();
    r.wrote("h1", false);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.fakes.write.calls().len(), 1);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn a_writer_that_never_finishes_leaves_the_reason_of_its_last_run() {
    let r = rig("write-session");
    for _ in 0..4 {
        r.wrote("lost", false);
    }
    let parts = writes(&r, &["session", "gone", "timeout", "no_change"]);
    let out = r.run_on(Flavor::Feature, parts, CancelToken::new());
    assert_eq!(out, RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert_eq!(r.told(), [Told::Stuck]);
    assert_eq!(r.note(1).as_deref(), Some("no_change"));
    let last = &r.fakes.write.calls()[3].feedback;
    assert_eq!(last.len(), 3, "{last:?}");
    assert!(last[0].contains("session") && last[2].contains("timeout"));
}

#[test]
fn a_check_out_of_time_gives_the_writer_one_round_and_then_goes_to_the_user() {
    let ran_out = |name: &str| step(name, CheckResult::Timeout);
    let failed = |name: &str| step(name, CheckResult::Fail);
    for at in ["full", "job", "repro-main", "repro-branch"] {
        let r = rig(&format!("slow-{at}"));
        let flavor = if at.starts_with("repro") {
            Flavor::Bug
        } else {
            Flavor::Feature
        };
        for head in ["h1", "h2"] {
            r.wrote(head, true);
            match at {
                "full" => r.checked(vec![ran_out("clippy")], None),
                "job" => r.fakes.checks.enqueue(Err(BuildFailure {
                    reason: "check_timeout",
                })),
                "repro-main" => r.checked(vec![ran_out("repro_main")], None),
                _ => r.checked(
                    vec![failed("repro_main"), ran_out("repro_branch")],
                    Some(Repro {
                        main: CheckResult::Fail,
                        branch: CheckResult::Timeout,
                    }),
                ),
            }
        }
        assert_eq!(r.run(flavor), RecipeOutcome::Blocked, "{at}");
        let calls = r.fakes.write.calls();
        assert_eq!(calls.len(), 2, "{at}");
        assert_eq!(calls[1].feedback.len(), 1, "{at}");
        assert_eq!(r.item().state, State::Stuck, "{at}");
        assert_eq!(r.told(), [Told::StuckOn(Lasting::Slow)], "{at}");
        assert_eq!(r.note(1).as_deref(), Some("check_timeout"), "{at}");
    }
}

#[test]
fn the_writer_reads_the_end_of_the_output_of_a_check_that_ran_out_of_time() {
    let r = rig("slow-log");
    r.wrote("h1", false);
    r.checked(vec![step("clippy", CheckResult::Timeout)], None);
    r.ready_to_publish();
    let mut parts = r.parts(None);
    let outputs = parts.outputs.clone();
    Arc::get_mut(&mut parts).unwrap().checks = Arc::new(Logged {
        fakes: r.fakes.clone(),
        store: r.store.clone(),
        outputs,
    });
    let out = r.run_on(Flavor::Feature, parts, CancelToken::new());
    assert_eq!(out, RecipeOutcome::Pass);
    let note = &r.fakes.write.calls()[1].feedback[0];
    assert!(note.starts_with("clippy\n"), "{note}");
    assert!(note.ends_with("error: aborting"), "{note}");
}

#[test]
fn an_issue_that_stops_the_build_raises_one_notice_unless_nobody_wants_it() {
    for (reason, told) in [
        (Reason::Edited, vec![Told::Edited]),
        (Reason::Renamed, vec![Told::Edited]),
        (Reason::NotMaintainer, vec![Told::Blocked]),
        (Reason::NotQueued, vec![]),
    ] {
        for ready in 0..3 {
            let r = rig(&format!("notice-{}-{ready}", reason.code()));
            r.ready_to_publish();
            for _ in 0..ready {
                r.pre.enqueue(Gate0::Ready);
            }
            r.pre.enqueue(Gate0::Refused(reason));
            assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
            assert_eq!(r.told(), told, "{reason:?} {ready}");
        }
    }
    let r = rig_issue("notice-no-issue", SPEC, None);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert_eq!(r.told(), [Told::Blocked]);
}

#[test]
fn a_pull_request_the_user_closed_goes_to_the_user_at_once() {
    for (at, actions) in [
        (1, vec!["push", "draft_pr", "label:notchling:stuck"]),
        (
            2,
            vec!["push", "draft_pr", "ready", "label:notchling:stuck"],
        ),
    ] {
        let r = rig(&format!("pull-closed-{at}"));
        r.wrote("h1", false);
        r.full(None);
        r.reviewed(ReviewVerdict::Merge);
        r.published(at);
        r.fakes.publish.enqueue(Err(BuildFailure {
            reason: "pull_closed",
        }));
        r.ci.enqueue(Ok(Ci::Green));
        assert_eq!(r.run_and_end(), RecipeOutcome::Blocked, "{at}");
        assert_eq!(r.item().state, State::Stuck, "{at}");
        assert_eq!(r.told(), [Told::StuckOn(Lasting::Closed)], "{at}");
        assert_eq!(r.note(1).as_deref(), Some("pull_closed"), "{at}");
        assert_eq!(r.actions(), actions, "{at}");
    }
}

#[test]
fn a_new_failure_takes_the_place_of_the_reason_an_older_run_left() {
    let r = rig("old-reason");
    r.pre.enqueue(Gate0::Outside("key_denied"));
    assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
    r.pre.enqueue(Gate0::Failed);
    for _ in 0..2 {
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.told(), [Told::Stuck]);

    let r = rig("old-reason-diff");
    r.wrote("h1", false);
    r.fakes.checks.enqueue(Err(BuildFailure {
        reason: "git_denied",
    }));
    assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
    r.diffs.set(Err(BuildFailure { reason: "diff" }));
    for n in 2..=3 {
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
        assert_eq!(r.note(n).as_deref(), Some("diff"));
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.told(), [Told::Stuck]);

    let r = rig("old-reason-rounds");
    for head in ["h1", "h2", "h3"] {
        r.wrote(head, false);
        r.full(Some("clippy"));
    }
    r.wrote("h4", false);
    r.fakes.checks.enqueue(Err(BuildFailure {
        reason: "git_denied",
    }));
    assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
    r.full(Some("clippy"));
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.told(), [Told::Stuck]);
    assert_eq!(r.note(2).as_deref(), Some("check_failed"));
}

#[test]
fn a_review_that_broke_or_a_pull_request_without_a_number_leaves_a_reason() {
    let r = rig("review-broke");
    r.wrote("h1", false);
    r.full(None);
    r.fakes
        .review
        .enqueue(Err(BuildFailure { reason: "failed" }));
    assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
    assert_eq!(r.note(1).as_deref(), Some("review_failed"));

    let r = rig("no-number");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    for _ in 0..2 {
        r.fakes.publish.enqueue(Ok(PublishResult::default()));
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Failed);
    assert_eq!(r.note(1).as_deref(), Some("pull_number"));
}

#[test]
fn a_save_that_fails_leaves_a_reason() {
    let r = rig("save-fails");
    std::fs::create_dir_all(r.dir.join("data")).unwrap();
    std::fs::write(r.dir.join("data/bots"), "in the way").unwrap();
    r.ready_to_publish();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let note = r.note(1).unwrap_or_default();
    assert!(note.ends_with("_save"), "{note:?}");
}

#[test]
fn a_log_nobody_could_read_leaves_a_note_on_the_run() {
    let r = rig("ci-log");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(2);
    r.ci.enqueue(Ok(Ci::Red(vec![log_unread("lint")])));
    r.wrote("h2", false);
    r.fakes.checks.enqueue(Ok(ChecksResult::NoMachine));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.note(1).as_deref(), Some("ci_log_unread"));
    assert_eq!(r.fakes.write.calls()[1].feedback, [log_unread("lint")]);
}

struct Hands {
    fakes: Arc<BuildFakes>,
    stop: Option<CancelToken>,
    handed: Mutex<u32>,
}

impl StepReview for Hands {
    fn review(&self, request: StepReviewRequest) -> Result<StepReviewResult, BuildFailure> {
        if let Some(stop) = &self.stop {
            stop.cancel();
        }
        self.fakes.review(request)
    }

    fn handed_over(&self, _item: &BuildItem) {
        *self.handed.lock().unwrap() += 1;
    }
}

#[test]
fn a_build_that_was_stopped_is_not_handed_over() {
    for (stopped, handed) in [(false, 1), (true, 0)] {
        let r = rig(&format!("handed-{stopped}"));
        r.wrote("h1", false);
        r.full(None);
        r.fakes
            .review
            .enqueue(Err(BuildFailure { reason: "walled" }));
        let cancel = CancelToken::new();
        let hands = Arc::new(Hands {
            fakes: r.fakes.clone(),
            stop: stopped.then(|| cancel.clone()),
            handed: Mutex::new(0),
        });
        let mut parts = r.parts(None);
        Arc::get_mut(&mut parts).unwrap().review = hands.clone();
        r.run_on(Flavor::Feature, parts, cancel);
        assert_eq!(*hands.handed.lock().unwrap(), handed, "{stopped}");
        assert_eq!(r.told().len(), handed as usize, "{stopped}");
    }
}

#[path = "build_told_tests.rs"]
mod told_tests;

#[path = "build_branch_tests.rs"]
mod branch_tests;
