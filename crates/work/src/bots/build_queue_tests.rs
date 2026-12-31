use super::build_state::{build_run_key, BuildState};
use super::publish_ledger::{Intent, ResultRef, Scope};
use super::*;

const PIN: &str = "pin-1";
const TARGET: &str = "o/r:agent/7-x";

fn built(store: &BotStore, id: &str) {
    let mut item = WorkItem::new(id, "p", "bug", "t", 1);
    item.state = State::Building;
    item.spec = Some("{}".into());
    item.pinned_sha = Some(PIN.into());
    store.insert_item(&item).unwrap();
    store
        .save_build_state(
            id,
            &BuildState {
                branch: Some("agent/7-x".into()),
                worktree: Some("wt".into()),
                base_sha: Some("base".into()),
                head_sha: Some("head".into()),
                pr: Some(42),
                writer_runs: 3,
                step_ups: 1,
                fix_rounds: 2,
                review_rounds: 1,
                ci_rounds: 1,
                check_ms: 9,
                units: 1.5,
                week_share: Some(0.2),
                limited: 3,
                cut: 2,
                ..BuildState::default()
            },
        )
        .unwrap();
}

fn failed(store: &BotStore, id: &str, item: &str, n: i64, at: i64) {
    store
        .start_run(&Run {
            id: id.into(),
            item: Some(item.into()),
            trigger: None,
            machine: "local".into(),
            tool: "claude".into(),
            model: "m".into(),
            idem_key: build_run_key(item, n),
            started: at,
            ended: None,
            outcome: None,
        })
        .unwrap();
    store.end_run(id, at + 1, Outcome::Failed).unwrap();
}

fn again(store: &BotStore, id: &str, pinned: &str, now: i64) -> bool {
    store
        .queue_again(id, pinned, now, None, &Actor::code())
        .unwrap()
}

#[test]
fn an_item_queued_again_goes_on_where_it_stopped_with_fresh_counts() {
    for (step, state) in [
        (Detail::Fixing, State::Building),
        (Detail::Checking, State::Building),
        (Detail::Publishing, State::Review),
        (Detail::Ci, State::Review),
    ] {
        let store = BotStore::in_memory_for_tests();
        built(&store, "w");
        if state == State::Review {
            store.apply("w", ItemEvent::BuildPassed, 5, None).unwrap();
        }
        store.apply("w", ItemEvent::Step(step), 6, None).unwrap();
        for n in 0..3 {
            failed(&store, &format!("r{n}"), "w", n, 10 + n);
        }
        assert_eq!(store.build_attempts("w").unwrap().failed, 3);
        store.apply("w", ItemEvent::Stop, 20, None).unwrap();
        assert_eq!(store.times_queued_again("w").unwrap(), 0);

        assert!(again(&store, "w", PIN, 30), "{step:?}");
        let item = store.get_item("w").unwrap().unwrap();
        assert_eq!(item.state, state, "{step:?}");
        assert_eq!(item.detail.as_deref(), Some(step.as_str()));
        let attempts = store.build_attempts("w").unwrap();
        assert_eq!((attempts.ended, attempts.failed), (3, 0));
        assert_eq!(store.times_queued_again("w").unwrap(), 1);
        let kept = store.build_state("w").unwrap();
        assert_eq!(
            kept,
            BuildState {
                branch: Some("agent/7-x".into()),
                worktree: Some("wt".into()),
                base_sha: Some("base".into()),
                head_sha: Some("head".into()),
                pr: Some(42),
                units: 1.5,
                week_share: Some(0.2),
                ..BuildState::default()
            }
        );
        failed(&store, "r9", "w", 9, 40);
        assert_eq!(store.build_attempts("w").unwrap().failed, 1);
    }
}

#[test]
fn a_changed_issue_or_an_item_that_never_built_is_not_taken_up_again() {
    let store = BotStore::in_memory_for_tests();
    built(&store, "w");
    assert!(!again(&store, "w", PIN, 30), "not stuck");
    store.apply("w", ItemEvent::Stop, 20, None).unwrap();
    assert!(!again(&store, "w", "pin-2", 30), "the text changed");
    assert_eq!(store.get_item("w").unwrap().unwrap().state, State::Stuck);

    let mut item = WorkItem::new("plan", "p", "bug", "t", 1);
    item.state = State::Planning;
    item.pinned_sha = Some(PIN.into());
    store.insert_item(&item).unwrap();
    store.apply("plan", ItemEvent::Stop, 20, None).unwrap();
    assert!(!again(&store, "plan", PIN, 30), "no plan yet");
    assert_eq!(store.get_item("plan").unwrap().unwrap().state, State::Stuck);
}

#[test]
fn an_item_queued_again_is_told_its_cause_again() {
    let store = BotStore::in_memory_for_tests();
    built(&store, "w");
    let told = |at: i64, cause: &str| {
        store.apply("w", ItemEvent::Park, at, None).unwrap();
        let told = store.claim_park_cause("w", cause, at).unwrap();
        assert!(!store.claim_park_cause("w", cause, at).unwrap());
        store
            .apply("w", ItemEvent::LimitReset, at + 1, None)
            .unwrap();
        told
    };
    assert!(told(10, "no_machine"));
    assert!(!told(20, "no_machine"));
    assert!(told(30, "low_disk"));
    assert!(told(40, "no_machine"));
    store.forget_park_cause("w").unwrap();
    assert!(told(50, "no_machine"));

    store.apply("w", ItemEvent::Stop, 60, None).unwrap();
    assert!(again(&store, "w", PIN, 70));
    assert!(told(80, "no_machine"));
}

#[test]
fn a_branch_belongs_to_the_item_that_made_it() {
    let store = BotStore::in_memory_for_tests();
    built(&store, "w");
    assert!(!store.branch_taken("agent/7-x", "w").unwrap());
    assert!(store.branch_taken("agent/7-x", "other").unwrap());
    assert!(!store.branch_taken("agent/7-y", "other").unwrap());
}

#[test]
fn the_pushed_shas_of_one_branch_come_newest_first() {
    let store = BotStore::in_memory_for_tests();
    let push = |key: &str, item: &str, target: &str, sha: &str, now: i64, state: &str| {
        let scope = Scope {
            organization: "o",
            project: "p",
            item,
            state: "review",
            attempt: 1,
            step: "publishing",
            index: None,
            run: None,
        };
        let row = store
            .publish_intent(Intent {
                key,
                scope,
                action: "push",
                target,
                sha: Some(sha),
                now,
            })
            .unwrap()
            .unwrap();
        store
            .publish_finish(&row, now, state, &ResultRef::default(), None)
            .unwrap();
    };
    push("a", "w", TARGET, "one", 1, "done");
    push("b", "w", TARGET, "two", 2, "done");
    push("c", "w", TARGET, "three", 3, "failed");
    push("d", "w", "o/r:agent/7-y", "four", 4, "done");
    push("e", "v", TARGET, "five", 5, "done");
    let got = store.pushed("o", "w", TARGET).unwrap();
    assert_eq!(got.all, ["three", "two", "one"]);
    assert_eq!(got.landed, ["two", "one"]);
    let none = store.pushed("o", "x", TARGET).unwrap();
    assert!(none.all.is_empty() && none.landed.is_empty());
}
