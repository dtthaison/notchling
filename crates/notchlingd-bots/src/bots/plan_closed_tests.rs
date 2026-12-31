use super::*;
use crate::bots_build_gates::{Gate0, GithubPreflight, Preflights};
use notchling_work::bots::build_state::build_run_key;

fn stopped(name: &str, opened: bool) -> Rig {
    let r = rig(name, setup());
    seed_stuck(&r, T1_MS - HOUR, BODY);
    if opened {
        opened_40(&r, "w-1");
    }
    r
}

fn kept(r: &Rig) -> (Option<String>, Option<i64>, Option<String>) {
    let built = r.store.build_state("w-1").unwrap();
    (built.branch, built.pr, built.worktree)
}

fn building(r: &Rig) {
    assert_eq!(items(r), [("w-1".to_string(), State::Building)]);
    assert_eq!(detail(r, "w-1").as_deref(), Some("checking"));
}

#[test]
fn an_item_whose_pull_request_was_closed_goes_on_with_a_new_branch() {
    let r = stopped("closed-same-text", true);
    let t = r.gh.transport();
    t.ok(PULL, &pull("closed", "agent/5-x").to_string(), None);
    queue(&r, r.gh.clone());
    building(&r);
    assert_eq!(kept(&r), (None, None, Some("wt".into())));
}

#[test]
fn an_item_whose_pull_request_was_merged_keeps_its_branch() {
    let r = stopped("merged-same-text", true);
    let mut merged = pull("closed", "agent/5-x");
    merged["merged_at"] = json!(T3);
    r.gh.transport().ok(PULL, &merged.to_string(), None);
    queue(&r, r.gh.clone());
    building(&r);
    let same = (Some("agent/5-x".into()), Some(40), Some("wt".into()));
    assert_eq!(kept(&r), same);
}

#[test]
fn an_item_whose_pull_request_is_open_keeps_its_branch() {
    let r = stopped("open-same-text", true);
    let t = r.gh.transport();
    t.ok(PULL, &pull("open", "agent/5-x").to_string(), None);
    queue(&r, r.gh.clone());
    building(&r);
    let same = (Some("agent/5-x".into()), Some(40), Some("wt".into()));
    assert_eq!(kept(&r), same);
}

#[test]
fn a_pull_request_that_closed_before_its_number_was_saved_counts_too() {
    let r = stopped("closed-unsaved", false);
    let run = Run {
        id: "run-b".into(),
        item: Some("w-1".into()),
        idem_key: build_run_key("w-1", 1),
        ..ctx(&r).run
    };
    r.store.start_run(&run).unwrap();
    r.store.set_run_note("run-b", "pull_closed").unwrap();
    queue(&r, r.gh.clone());
    building(&r);
    assert_eq!(kept(&r), (None, None, Some("wt".into())));
}

#[test]
fn a_pull_request_that_cannot_be_read_leaves_the_item_for_the_next_look() {
    let r = stopped("unread-same-text", true);
    r.gh.transport().fail(PULL, Error::Timeout);
    let outcome = PlanQueue::new(r.gh.clone()).run(ctx(&r), CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Failed);
    assert_eq!(items(&r), [("w-1".to_string(), State::Stuck)]);
    assert_eq!(kept(&r).1, Some(40));
}

fn without(r: &Rig, table: &str) -> RunCtx {
    let dir = r._dir.0.join("db");
    let store = BotStore::open(&dir).unwrap();
    let repo = r.store.project_repo("p").unwrap().unwrap();
    store.set_project_repo(&repo).unwrap();
    let item = r.store.get_item("w-1").unwrap().unwrap();
    store.insert_item(&item).unwrap();
    let db = rusqlite::Connection::open(dir.join(notchling_engine::store::DB_NAME)).unwrap();
    db.execute_batch(&format!("ALTER TABLE {table} RENAME TO away"))
        .unwrap();
    let mut ctx = ctx(r);
    ctx.run.item = Some("w-1".into());
    ctx.store = Arc::new(store);
    ctx
}

#[test]
fn a_store_that_cannot_be_read_refuses_no_issue() {
    for table in ["bot_projects", "bot_verdicts"] {
        let labeled = Setup {
            labeler: "helper",
            ..setup()
        };
        let r = rig(&format!("refuses-{table}"), labeled);
        seed(&r, "w-1", State::Queued);
        let ctx = without(&r, table);
        let store = ctx.store.clone();

        let ran = r.recipe.run(ctx, CancelToken::new());
        assert_eq!(ran, RecipeOutcome::Offline, "{table}");
        let item = store.get_item("w-1").unwrap().unwrap();
        assert_eq!(item.state, State::Queued, "{table}");

        let preflight = GithubPreflight(r.gh.clone(), Some(store));
        let said = preflight.check("dtthaison/r", 5, None);
        assert_eq!(said, Gate0::Outside("store_unread"), "{table}");
    }
}

#[test]
fn a_queue_that_cannot_read_the_store_looks_again_later() {
    for (table, outcome) in [
        ("bot_projects", RecipeOutcome::Offline),
        ("bot_verdicts", RecipeOutcome::Failed),
    ] {
        let labeled = Setup {
            labeler: "helper",
            ..setup()
        };
        let r = rig(&format!("queue-{table}"), labeled);
        seed_closed(&r, "w-1", T1_MS - HOUR);
        let ran = PlanQueue::new(r.gh.clone()).run(without(&r, table), CancelToken::new());
        assert_eq!(ran, outcome, "{table}");
    }
}
