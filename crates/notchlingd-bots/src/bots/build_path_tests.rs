use super::*;
use notchling_work::bots::Resume;

pub(super) const RED: &str = r#"{"total_count":2,"check_runs":[
    {"name":"test","status":"completed","conclusion":"failure"},
    {"name":"fmt","status":"completed","conclusion":"success"}]}"#;
const GATE_WAITS: &str = r#"{"total_count":2,"check_runs":[
    {"name":"test","status":"completed","conclusion":"success"},
    {"name":"delivery-gate","status":"in_progress","conclusion":null}]}"#;
const WAKE_MS: i64 = 2 * 60 * 60_000;

impl Flow {
    pub(super) fn item(&self) -> WorkItem {
        self.store.get_item(ITEM).unwrap().unwrap()
    }

    fn wake(&self) {
        self.clock.advance(WAKE_MS);
        self.store.sweep(self.clock.now_ms()).unwrap();
    }

    fn failed_runs(&self) -> i64 {
        self.store.build_attempts(ITEM).unwrap().failed
    }

    pub(super) fn wrote(&self) -> u32 {
        *self.model.wrote.lock().unwrap()
    }

    fn main_in_remote(&self) -> String {
        git(&self.wire.remote, &["rev-parse", "refs/heads/main"])
    }

    fn branches(&self) -> Vec<String> {
        git(
            &self.wire.remote,
            &["for-each-ref", "--format=%(refname)", "refs/"],
        )
        .lines()
        .map(str::to_string)
        .collect()
    }

    pub(super) fn done(&self, action: &str) -> Vec<String> {
        let mut rows = self
            .store
            .publishes(Query {
                organization: None,
                item: Some(ITEM),
                project: None,
                limit: 200,
                before: None,
            })
            .unwrap();
        rows.reverse();
        rows.into_iter()
            .filter(|r| r.action == action && r.state == "done")
            .map(|r| r.sha.unwrap_or_default())
            .collect()
    }

    pub(super) fn ready_once(&self, why: &str) {
        let item = self.item();
        assert_eq!(item.state, State::WaitingForYou(Ask::Merge), "{why}");
        assert_eq!(item.detail.as_deref(), Some("ready"), "{why}");
        let pulls = self.write.pulls();
        assert_eq!(pulls.len(), 1, "{why}");
        assert_eq!(pulls[0]["draft"], false, "{why}");
        let head = self.store.build_state(ITEM).unwrap().head_sha;
        assert_eq!(self.remote_branch(), head, "{why}");
        assert_eq!(self.main_in_remote(), self.base, "{why}");
        assert_eq!(self.write.comments().len(), 1, "{why}");
        let number = pulls[0]["number"].as_u64().unwrap();
        assert_eq!(
            self.write.labels(number),
            vec!["notchling:ready".to_string()],
            "{why}"
        );
        assert_eq!(self.failed_runs(), 0, "{why}");
    }
}

#[test]
fn a_red_check_is_fixed_pushed_again_and_the_same_pull_request_ends_ready() {
    let f = build_with(&[RED, GREEN]);
    f.delegate.reply(Ok(MERGE.into()));
    assert_eq!(f.run(), RecipeOutcome::Pass);

    f.ready_once("after a fix");
    assert_eq!(f.wrote(), 2);
    assert_eq!(f.delegate.asked().len(), 2);
    let pushed = f.done("push");
    assert_eq!(pushed.len(), 2);
    assert_ne!(pushed[0], pushed[1]);
    assert_eq!(f.remote_branch().as_deref(), Some(pushed[1].as_str()));
    git(
        &f.wire.remote,
        &["merge-base", "--is-ancestor", &pushed[0], &pushed[1]],
    );
    assert_eq!(
        f.branches(),
        [format!("refs/heads/{BRANCH}"), "refs/heads/main".into()]
    );
    assert_eq!(f.done("ready"), [pushed[1].clone()]);
}

#[test]
fn a_file_the_project_refuses_is_put_back_and_the_next_run_is_told_which() {
    let f = build();
    let root = std::fs::canonicalize(f.dir.path()).unwrap();
    let tree = root.join("data/bots/worktrees").join(ITEM);
    let flows = tree.join(".github/workflows");
    let refused = flows.join("x.yml");
    *f.model.before.lock().unwrap() = Some(Box::new(move |n| {
        if n == 1 {
            std::fs::create_dir_all(&flows).unwrap();
            std::fs::write(flows.join("x.yml"), "on: push\n").unwrap();
        }
    }));
    assert_eq!(f.run(), RecipeOutcome::Pass);
    f.ready_once("after a refused file");
    assert_eq!(f.wrote(), 2);
    assert!(!refused.exists());
    let briefs = f.model.briefs.lock().unwrap();
    assert!(!briefs[0].contains("protected_path"));
    assert!(briefs[1].contains("protected_path .github/workflows/x.yml"));
}

#[test]
fn a_commit_someone_else_put_on_the_branch_is_never_overwritten() {
    let f = build_with(&[RED, GREEN]);
    f.delegate.reply(Ok(MERGE.into()));
    let root = std::fs::canonicalize(f.dir.path()).unwrap();
    let remote = f.wire.remote.clone();
    *f.model.before.lock().unwrap() = Some(Box::new(move |n| {
        if n != 2 {
            return;
        }
        let from = remote.to_str().unwrap();
        git(&root, &["clone", "-q", "-b", BRANCH, from, "theirs"]);
        let theirs = root.join("theirs");
        std::fs::write(theirs.join("note.txt"), "by hand\n").unwrap();
        git(&theirs, &["add", "-A"]);
        git(&theirs, &["commit", "-q", "-m", "by hand"]);
        git(&theirs, &["push", "-q", from, BRANCH]);
    }));
    assert_eq!(f.run(), RecipeOutcome::Failed);
    assert_eq!(f.wrote(), 2);
    let theirs = f.remote_branch().unwrap();
    assert_eq!(
        git(&f.wire.remote, &["log", "-1", "--format=%s", &theirs]),
        "by hand"
    );
    assert_eq!(f.done("push").len(), 1);
    assert_eq!(
        f.store.run_note("run-1").unwrap().as_deref(),
        Some("branch_moved")
    );
}

#[test]
fn the_vault_off_after_a_restart_parks_the_build_and_costs_nothing() {
    let f = build();
    f.vault.set(false);
    for n in 0..6 {
        assert_eq!(f.run(), RecipeOutcome::Pass, "{n}");
        let item = f.item();
        assert_eq!(item.state, State::Parked(Resume::Review), "{n}");
        assert_eq!(item.detail.as_deref(), Some("vault_off"), "{n}");
        assert!(item.until.is_some_and(|at| at > f.clock.now_ms()), "{n}");
        f.boot();
        f.wake();
        assert_eq!(f.item().state, State::Review, "{n}");
        assert_eq!(f.item().detail.as_deref(), Some("publishing"), "{n}");
    }
    assert_eq!(f.notices.told().len(), 1);
    f.vault.set(true);
    assert_eq!(f.run(), RecipeOutcome::Pass);
    f.ready_once("with the vault on again");
    assert_eq!((f.wrote(), f.delegate.asked().len()), (1, 1));
}

#[test]
fn a_github_outage_at_any_call_parks_the_build_and_it_goes_on_by_itself() {
    for (method, path) in [
        ("GET", "/installation"),
        ("POST", "/access_tokens"),
        ("GET", "/pulls?head"),
        ("POST", "/pulls"),
        ("GET", "/pulls/"),
        ("POST", "/graphql"),
        ("POST", "/labels"),
        ("POST", "/comments"),
    ] {
        let f = build();
        for status in [502, 429, 503] {
            f.write.fail_next(method, path, status);
        }
        for n in 0..3 {
            assert_eq!(f.run(), RecipeOutcome::Pass, "{path} {n}");
            let item = f.item();
            assert_eq!(item.state, State::Parked(Resume::Review), "{path} {n}");
            assert_eq!(item.detail.as_deref(), Some("needs_network"), "{path} {n}");
            f.wake();
        }
        assert_eq!(f.run(), RecipeOutcome::Pass, "{path}");
        f.ready_once(path);
        assert_eq!((f.wrote(), f.delegate.asked().len()), (1, 1), "{path}");
    }
}

#[test]
fn a_remote_that_cannot_be_reached_parks_the_build() {
    let f = build();
    let away = f.wire.remote.with_extension("away");
    std::fs::rename(&f.wire.remote, &away).unwrap();
    for n in 0..4 {
        assert_eq!(f.run(), RecipeOutcome::Pass, "{n}");
        let item = f.item();
        assert_eq!(item.state, State::Parked(Resume::Review), "{n}");
        assert_eq!(item.detail.as_deref(), Some("needs_network"), "{n}");
        f.wake();
    }
    std::fs::rename(&away, &f.wire.remote).unwrap();
    assert_eq!(f.run(), RecipeOutcome::Pass);
    f.ready_once("reached again");
    assert_eq!(f.wrote(), 1);
}

#[test]
fn a_label_that_failed_after_ready_does_not_wait_for_the_approval_check() {
    let f = build_with(&[GREEN, GREEN, GATE_WAITS]);
    f.write.fail_next("POST", "/labels", 502);
    assert_eq!(f.run(), RecipeOutcome::Pass);
    assert_eq!(f.item().state, State::Parked(Resume::Review));
    assert_eq!(f.done("ready").len(), 1);
    f.wake();
    assert_eq!(f.run(), RecipeOutcome::Pass);
    f.ready_once("the label came second");
    assert_eq!(f.done("ready").len(), 1);
}
