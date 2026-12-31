use super::*;
use crate::bots_build_gates::Preflights;
use notchling_work::bots::Actor;

const WANTED: &str = "agent/7-fix-the-count";

impl Rig {
    fn earlier(&self, id: &str, branch: &str) {
        let mut old = WorkItem::new(id, "proj", "bug", "Fix the count", 1);
        old.state = State::Closed;
        old.issue = Some(7);
        self.store.insert_item(&old).unwrap();
        let built = BuildState {
            branch: Some(branch.into()),
            pr: Some(41),
            ..BuildState::default()
        };
        self.store.save_build_state(id, &built).unwrap();
    }

    fn branches_sent(&self) -> Vec<String> {
        let calls = self.fakes.publish.calls();
        let sent = calls.into_iter().filter_map(|call| match call.action {
            PublishAction::Push { branch, .. } | PublishAction::DraftPr { branch, .. } => {
                Some(branch)
            }
            _ => None,
        });
        sent.collect()
    }

    fn budget_at(&self, share: f64) {
        self.fakes.budget.enqueue(Ok(BudgetResult {
            five_hour_share: share,
            week_share: share,
            bot_week_share: share,
            resets_at: None,
        }));
    }
}

#[test]
fn an_issue_that_starts_over_gets_a_branch_of_its_own() {
    let r = rig("starts-over");
    r.earlier("old-1", WANTED);
    r.earlier("old-2", &format!("{WANTED}-2"));
    r.ready_to_publish();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let own = format!("{WANTED}-3");
    assert_eq!(r.fakes.write.calls()[0].branch, own);
    assert_eq!(r.branches_sent(), [own.clone(), own]);
}

#[test]
fn an_old_branch_is_not_used_again_when_every_name_is_taken() {
    let r = rig("no-name-left");
    r.earlier("old-1", WANTED);
    for n in 2..=99 {
        r.earlier(&format!("old-{n}"), &format!("{WANTED}-{n}"));
    }
    r.ready_to_publish();
    for n in 1..=3 {
        assert_eq!(r.run_and_end(), RecipeOutcome::Failed, "{n}");
        assert_eq!(r.note(n).as_deref(), Some("no_branch"), "{n}");
    }
    assert_eq!(r.run_and_end(), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    assert!(r.fakes.write.calls().is_empty());
    assert!(r.branches_sent().is_empty());
}

struct Unreadable(Mutex<rusqlite::Connection>);

impl Unreadable {
    fn renames(&self, from: &str, to: &str) {
        self.runs(&format!("ALTER TABLE {from} RENAME TO {to}"));
    }

    fn runs(&self, sql: &str) {
        self.0.lock().unwrap().execute_batch(sql).unwrap();
    }
}

impl Preflights for Unreadable {
    fn check(&self, _: &str, _: u64, _: Option<&str>) -> Gate0 {
        self.renames("bot_projects", "away");
        Gate0::Ready
    }
}

#[test]
fn a_store_that_cannot_be_read_parks_the_build_and_frees_no_branch() {
    let mut r = rig("branch-unread");
    let db = Arc::new(Unreadable(Mutex::new(r.on_disk())));
    r.earlier("old-1", WANTED);
    r.ready_to_publish();
    let mut parts = r.parts(None);
    Arc::get_mut(&mut parts).unwrap().preflight = db.clone();
    let ran = r.run_on(Flavor::Feature, parts, CancelToken::new());
    assert_eq!(ran, RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::Parked(Resume::Building));
    assert_eq!(r.note(1).as_deref(), Some("store_unread"));
    assert_eq!(r.told(), [Told::Parked(Detail::Unsaved)]);
    assert!(r.fakes.write.calls().is_empty());

    db.renames("away", "bot_projects");
    r.wake_up();
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.fakes.write.calls()[0].branch, format!("{WANTED}-2"));
}

#[test]
fn a_store_that_cannot_be_read_before_the_build_parks_it_with_what_it_knows() {
    for table in ["bot_projects", "bot_outputs", "bot_grants"] {
        let mut r = rig(&format!("unread-{table}"));
        let db = Unreadable(Mutex::new(r.on_disk()));
        for reason in ["walled", "cancelled"] {
            r.budget_at(0.1);
            r.fakes.write.enqueue(Err(BuildFailure { reason }));
        }
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Failed, "{table}");

        db.renames(table, "away");
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass, "{table}");
        assert_eq!(r.item().state, State::Parked(Resume::Building), "{table}");
        assert_eq!(r.note(2).as_deref(), Some("store_unread"), "{table}");
        assert_eq!(r.told(), [Told::Parked(Detail::Unsaved)], "{table}");

        db.renames("away", table);
        r.wake_up();
        r.ready_to_publish();
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass, "{table}");
        let asked = r.fakes.write.calls();
        assert!(!asked[1].feedback.is_empty(), "{table}");
        assert_eq!(asked[2].feedback, asked[1].feedback, "{table}");
        assert_eq!(r.branches_sent(), [WANTED, WANTED], "{table}");
    }
}

#[test]
fn a_store_that_cannot_even_park_the_build_is_no_failure_of_the_build() {
    for broken in ["the item", "the project"] {
        let mut r = rig(&format!("unparked-{}", broken.len()));
        let db = Unreadable(Mutex::new(r.on_disk()));
        if broken == "the item" {
            db.runs("UPDATE work_items SET title = x'00'");
        } else {
            db.runs(
                "CREATE TRIGGER no_room BEFORE UPDATE OF state ON work_items
                 BEGIN SELECT RAISE(FAIL, 'no room'); END",
            );
            db.renames("bot_projects", "away");
        }
        assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Offline, "{broken}");
        assert_eq!(r.note(1).as_deref(), Some("store_unread"), "{broken}");
        db.runs("UPDATE work_items SET title = 'Fix the count'");
        assert_eq!(r.item().state, State::Building, "{broken}");
        assert!(r.fakes.write.calls().is_empty(), "{broken}");
    }
}

#[test]
fn a_week_of_use_that_cannot_be_read_parks_the_build() {
    let r = rig("budget-unread");
    r.fakes.budget.enqueue(Err(BuildFailure {
        reason: "store_unread",
    }));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::Parked(Resume::Building));
    assert_eq!(r.told(), [Told::Parked(Detail::Unsaved)]);
    assert!(r.fakes.write.calls().is_empty());
}

#[test]
fn a_writer_that_cannot_read_the_store_parks_the_build_and_costs_no_run() {
    let r = rig("writer-unread");
    r.budget_at(0.1);
    r.fakes.write.enqueue(Err(BuildFailure {
        reason: "store_unread",
    }));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.item().state, State::Parked(Resume::Building));
    assert_eq!(r.told(), [Told::Parked(Detail::Unsaved)]);
    assert_eq!(r.store.build_state(ITEM).unwrap().writer_runs, 0);
}

#[test]
fn the_name_of_the_branch_is_saved_before_the_first_run_of_the_writer() {
    let r = rig("claimed-first");
    r.budget_at(1.0);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert!(r.fakes.write.calls().is_empty());
    let kept = r.store.build_state(ITEM).unwrap();
    assert_eq!(kept.branch.as_deref(), Some(WANTED));
}

#[test]
fn an_item_queued_again_after_its_pull_request_was_closed_opens_a_new_one() {
    let mut r = rig("closed-and-again");
    let db = r.on_disk();
    db.execute_batch("UPDATE work_items SET pinned_sha = 'pin-1'")
        .unwrap();
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(2);
    r.fakes.publish.enqueue(Err(BuildFailure {
        reason: "pull_closed",
    }));
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    let sent = format!(
        "INSERT INTO bot_publishes
             (key, organization, project, item, action, target, state, sha, created_ms)
         VALUES ('first', 'org', 'proj', '{ITEM}', 'push', 'owner/repo:{WANTED}', 'done', 'h1', 1)"
    );
    db.execute_batch(&sent).unwrap();

    let (now, by) = (r.clock.now_ms_for_tests(), Actor::code());
    let again = r.store.queue_on_a_new_branch(ITEM, "pin-1", now, None, &by);
    assert!(again.unwrap());
    let before = r.branches_sent().len();
    for _ in 0..10 {
        r.fakes.publish.enqueue(Ok(PublishResult {
            sha: None,
            number: Some(43),
            url: None,
        }));
    }
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let own = format!("{WANTED}-2");
    assert_eq!(r.branches_sent()[before..], [own.clone(), own.clone()]);
    let kept = r.store.build_state(ITEM).unwrap();
    assert_eq!((kept.branch, kept.pr), (Some(own), Some(43)));
    assert_eq!(r.fakes.write.calls().len(), 1);
}
