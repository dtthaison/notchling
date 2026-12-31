use super::*;
use crate::bots_build_gates::Preflights;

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
        let sql = format!("ALTER TABLE {from} RENAME TO {to}");
        self.0.lock().unwrap().execute_batch(&sql).unwrap();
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
