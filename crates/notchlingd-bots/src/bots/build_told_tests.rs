use super::*;
use notchling_work::bots::outputs::{NewOutput, Trust};
use notchling_work::bots::Actor;

const NOTICE_ROW: &str = "CREATE TRIGGER no_notice BEFORE UPDATE OF notice_ms ON work_items
     WHEN NEW.notice_ms IS NOT NULL BEGIN SELECT RAISE(FAIL, 'no room'); END;";
const BUILD_ROW: &str = "CREATE TRIGGER no_room BEFORE UPDATE OF writer_runs ON work_items
     BEGIN SELECT RAISE(FAIL, 'no room'); END;";

impl Rig {
    fn short_of(&self, checks: ChecksResult) {
        self.fakes.checks.enqueue(Ok(checks));
        assert_eq!(self.run(Flavor::Feature), RecipeOutcome::Pass);
        self.wake_up();
    }

    fn budget_left(&self) {
        self.fakes.budget.enqueue(Ok(BudgetResult {
            five_hour_share: 0.1,
            week_share: 0.2,
            bot_week_share: 0.05,
            resets_at: None,
        }));
    }

    fn spent_budget(&self) {
        self.fakes.budget.enqueue(Ok(BudgetResult {
            five_hour_share: 1.0,
            week_share: 1.0,
            bot_week_share: 1.0,
            resets_at: None,
        }));
    }
}

#[test]
fn a_cause_is_told_once_with_the_note_or_the_row_unwritable() {
    for unwritable in ["note", "row"] {
        let mut r = rig(&format!("told-{unwritable}"));
        let db = r.on_disk();
        if unwritable == "row" {
            db.execute_batch(NOTICE_ROW).unwrap();
        } else {
            r.no_notes();
        }
        r.wrote("h1", false);
        for _ in 0..3 {
            r.short_of(ChecksResult::NoMachine);
        }
        assert_eq!(r.told(), [Told::Parked(Detail::NoMachine)], "{unwritable}");
    }
}

#[test]
fn a_read_outside_and_a_used_budget_are_told_once_when_the_row_cannot_say_so() {
    let mut r = rig("told-row-outside");
    r.on_disk().execute_batch(NOTICE_ROW).unwrap();
    r.pre.enqueue(Gate0::Outside("github_down"));
    r.pre.enqueue(Gate0::Outside("github_down"));
    r.pre.enqueue(Gate0::Ready);
    for _ in 0..2 {
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        r.wake_up();
    }
    for _ in 0..2 {
        r.spent_budget();
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        r.wake_up();
    }
    let want = [Detail::NeedsNetwork, Detail::Budget].map(Told::Parked);
    assert_eq!(r.told(), want);
}

#[test]
fn a_new_cause_or_a_success_is_told_again() {
    let r = rig("told-again");
    r.wrote("h1", false);
    for short in [
        ChecksResult::NoMachine,
        ChecksResult::NoMachine,
        ChecksResult::Short(Short::Disk),
        ChecksResult::Short(Short::Disk),
        ChecksResult::NoMachine,
    ] {
        r.short_of(short);
    }
    r.full(Some("clippy"));
    r.wrote("h2", false);
    r.short_of(ChecksResult::NoMachine);
    r.full(None);
    r.fakes
        .review
        .enqueue(Err(BuildFailure { reason: "limit" }));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    r.wake_up();
    r.reviewed(ReviewVerdict::Changes);
    r.spent_budget();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let want = [
        Detail::NoMachine,
        Detail::LowDisk,
        Detail::NoMachine,
        Detail::NoMachine,
        Detail::Budget,
        Detail::Budget,
    ]
    .map(Told::Parked);
    assert_eq!(r.told(), want);
}

#[test]
fn a_build_whose_row_cannot_be_written_starts_no_run() {
    for notes in [false, true] {
        let mut r = rig(&format!("unsaved-row-{notes}"));
        if !notes {
            r.no_notes();
        }
        let db = r.on_disk();
        r.counted(|state| state.writer_runs = 1);
        db.execute_batch(BUILD_ROW).unwrap();
        r.ready_to_publish();
        for _ in 0..2 {
            r.budget_left();
            assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
            assert_eq!(r.item().detail.as_deref(), Some("unsaved"));
            r.wake_up();
        }
        assert!(r.fakes.write.calls().is_empty(), "{notes}");
        assert_eq!(r.told(), [Told::Parked(Detail::Unsaved)], "{notes}");

        db.execute_batch("DROP TRIGGER no_room").unwrap();
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
        assert_eq!(r.fakes.write.calls().len(), 1, "{notes}");
        assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 2);
    }
}

#[test]
fn an_item_queued_again_gets_its_limited_and_cut_runs_back() {
    let mut r = rig("requeued-counts");
    let db = r.on_disk();
    db.execute_batch("UPDATE work_items SET pinned_sha = 'pin-1', worktree = 'wt'")
        .unwrap();
    r.counted(|state| state.cut = 3);
    let parts = writes(&r, &["limit"; 9]);
    for _ in 0..4 {
        r.wrote("lost", false);
        r.run_on(Flavor::Feature, parts.clone(), CancelToken::new());
        r.wake_up();
    }
    let state = r.store.build_state(ITEM).unwrap();
    assert_eq!((state.writer_runs, state.limited, state.cut), (1, 3, 3));

    let new = NewOutput {
        kind: super::super::super::super::RESUME_KIND,
        mime: "application/json",
        run: "stopped",
        item: Some(ITEM),
        bot: "builder",
        project: "proj",
        trust: Trust::Code,
        created_ms: 1,
    };
    let mid_run = serde_json::json!({"feedback": [], "test": null, "writing": false});
    OutputStore::new(&r.dir.join("data"))
        .put(&r.store, &new, mid_run.to_string().as_bytes())
        .unwrap();
    let now = r.clock.now_ms_for_tests();
    r.store.apply(ITEM, ItemEvent::Stop, now, None).unwrap();
    assert!(r
        .store
        .queue_again(ITEM, "pin-1", now, None, &Actor::code())
        .unwrap());
    r.wrote("lost", false);
    r.run_on(Flavor::Feature, parts, CancelToken::new());
    let state = r.store.build_state(ITEM).unwrap();
    assert_eq!((state.writer_runs, state.limited, state.cut), (0, 1, 0));
}
