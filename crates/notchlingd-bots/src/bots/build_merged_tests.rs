use super::*;
use notchling_work::bots::{Actor, ItemEvent};
use notchling_work::github::Error;

#[derive(Clone, Copy, Debug)]
enum Way {
    MergeCommit,
    Squash,
}

const WAYS: [Way; 2] = [Way::MergeCommit, Way::Squash];

impl Flow {
    fn pull_route(&self) -> String {
        let number = self.store.build_state(ITEM).unwrap().pr.unwrap();
        format!("repos/owner/repo/pulls/{number}")
    }

    fn user_merges(&self, way: Way) {
        let seed = std::fs::canonicalize(self.dir.path()).unwrap().join("seed");
        let remote = self.wire.remote.to_str().unwrap();
        git(&seed, &["fetch", "-q", remote, BRANCH]);
        let head = git(&seed, &["rev-parse", "FETCH_HEAD"]);
        match way {
            Way::MergeCommit => {
                git(&seed, &["merge", "-q", "--no-ff", "-m", "m", "FETCH_HEAD"]);
            }
            Way::Squash => {
                git(&seed, &["merge", "-q", "--squash", "FETCH_HEAD"]);
                git(&seed, &["commit", "-q", "-m", "s"]);
            }
        }
        git(&seed, &["push", "-q", remote, "main"]);
        git(&seed, &["push", "-q", remote, "--delete", BRANCH]);
        let number = self.store.build_state(ITEM).unwrap().pr.unwrap();
        self.write.merge_pull(u64::try_from(number).unwrap());
        let pull = json!({"number": number, "state": "closed",
            "merged_at": "2026-11-09T00:00:00Z", "updated_at": "2026-11-09T00:00:00Z",
            "head": {"sha": head, "ref": BRANCH}, "base": {"sha": self.base, "ref": "main"}});
        let route = self.pull_route();
        self.github.transport().ok(&route, &pull.to_string(), None);
    }

    fn queued_again(&self) {
        assert_eq!(self.item().state, State::Stuck);
        self.clock.advance(1);
        let pinned = self.item().pinned_sha.unwrap();
        let now = self.clock.now_ms();
        assert!(self
            .store
            .queue_again(ITEM, &pinned, now, None, &Actor::code())
            .unwrap());
        self.clock.advance(1);
    }

    fn fails_until_stuck(&self) {
        for n in 0..3 {
            assert_eq!(self.run(), RecipeOutcome::Failed, "{n}");
            self.clock.advance(1);
        }
        assert_eq!(self.run(), RecipeOutcome::Blocked);
    }

    fn ends_merged(&self, why: &str) {
        let before = (self.wrote(), self.done("push").len(), self.write.acts());
        assert_eq!(self.run(), RecipeOutcome::Pass, "{why}");
        assert_eq!(self.item().state, State::Done, "{why}");
        let after = (self.wrote(), self.done("push").len(), self.write.acts());
        assert_eq!(after, before, "{why}");
        assert_eq!(self.write.pulls().len(), 1, "{why}");
        assert_eq!(self.remote_branch(), None, "{why}");
    }
}

fn stuck_at_ci() -> Flow {
    let f = build();
    for _ in 0..3 {
        f.write.fail_next("POST", "/graphql", 422);
    }
    f.fails_until_stuck();
    f
}

fn stuck_at_publishing() -> Flow {
    let f = build_with(&[path::RED, GREEN]);
    f.delegate.reply(Ok(MERGE.into()));
    let write = f.write.clone();
    *f.model.before.lock().unwrap() = Some(Box::new(move |n| {
        if n == 2 {
            for _ in 0..3 {
                write.fail_next("GET", "/pulls?head", 422);
            }
        }
    }));
    f.fails_until_stuck();
    f
}

#[test]
fn a_merged_pull_request_at_ci_ends_the_item_as_done() {
    for way in WAYS {
        let f = stuck_at_ci();
        f.user_merges(way);
        f.queued_again();
        assert_eq!(f.item().detail.as_deref(), Some("ci"));
        f.ends_merged(&format!("{way:?}"));
    }
}

#[test]
fn a_merged_pull_request_is_not_published_to_again() {
    for way in WAYS {
        let f = stuck_at_publishing();
        f.user_merges(way);
        f.queued_again();
        assert_eq!(f.item().detail.as_deref(), Some("publishing"));
        f.ends_merged(&format!("{way:?}"));
    }
}

#[test]
fn a_merged_pull_request_gets_no_more_writing() {
    for way in WAYS {
        let f = build_with(&[path::RED, GREEN]);
        let store = f.store.clone();
        let clock = f.clock.clone();
        *f.model.before.lock().unwrap() = Some(Box::new(move |n| {
            if n == 2 {
                store
                    .apply(ITEM, ItemEvent::Stop, clock.now_ms(), None)
                    .unwrap();
            }
        }));
        assert_eq!(f.run(), RecipeOutcome::Pass);
        f.user_merges(way);
        f.queued_again();
        assert_eq!(f.item().detail.as_deref(), Some("fixing"));
        f.ends_merged(&format!("{way:?}"));
    }
}

#[test]
fn a_pull_request_that_cannot_be_read_is_not_written_for() {
    let f = stuck_at_ci();
    let route = f.pull_route();
    f.github.transport().fail(&route, Error::Timeout);
    f.queued_again();
    let acts = f.write.acts();
    assert_eq!(f.run(), RecipeOutcome::Pass);
    assert_eq!(f.item().state.shown(), "parked");
    assert_eq!(f.write.acts(), acts);
}
