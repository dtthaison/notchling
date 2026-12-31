use super::*;
use notchling_work::bots::build_state::BuildState;
use notchling_work::bots::preflight::STUCK;
use notchling_work::bots::{Detail, ItemEvent};

fn seed_stuck(r: &Rig, at: i64, text: &str) {
    let mut item = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    item.state = State::Building;
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256(TITLE, text));
    item.dedupe_key = Some("issue:5".to_string());
    item.spec = Some("{}".to_string());
    r.store.insert_item(&item).unwrap();
    let built = BuildState {
        branch: Some("agent/5-x".into()),
        worktree: Some("wt".into()),
        head_sha: Some("head".into()),
        writer_runs: 3,
        ..BuildState::default()
    };
    r.store.save_build_state("w-1", &built).unwrap();
    for event in [ItemEvent::Step(Detail::Checking), ItemEvent::Stop] {
        r.store.apply("w-1", event, at, None).unwrap();
    }
    assert_eq!(state(r, "w-1"), State::Stuck);
}

fn listed(labels: &[&str]) -> FakeGitHub {
    let gh = FakeGitHub::fake();
    let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
    let issue = json!({"number": 5, "state": "open", "updated_at": T3, "labels": labels,
        "title": TITLE, "body": BODY, "user": {"login": OWNER}});
    let queue = "repos/dtthaison/r/issues?labels=notchling:queued";
    let has = issue.to_string().contains(QUEUED);
    let list = if has {
        json!([issue]).to_string()
    } else {
        "[]".to_string()
    };
    gh.transport().ok(queue, &list, None);
    gh.transport()
        .ok("repos/dtthaison/r/issues/5", &issue.to_string(), None);
    gh
}

fn queue(r: &Rig, gh: Arc<FakeGitHub>) {
    let outcome = PlanQueue::new(gh).run(ctx(r), CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Pass);
}

fn items(r: &Rig) -> Vec<(String, State)> {
    let items = r.store.list_items(Some("p"), None).unwrap();
    items.into_iter().map(|i| (i.id, i.state)).collect()
}

#[test]
fn a_stuck_issue_queued_again_goes_on_where_it_stopped() {
    let r = rig("again", setup());
    seed_stuck(&r, T1_MS - HOUR, BODY);
    queue(&r, r.gh.clone());
    assert_eq!(items(&r), [("w-1".to_string(), State::Building)]);
    assert_eq!(detail(&r, "w-1").as_deref(), Some("checking"));
    let kept = r.store.build_state("w-1").unwrap();
    assert_eq!(
        (kept.writer_runs, kept.head_sha.as_deref()),
        (0, Some("head"))
    );
}

#[test]
fn a_stuck_issue_whose_text_changed_starts_over_as_a_new_item() {
    let r = rig("again-changed", setup());
    seed_stuck(&r, T1_MS - HOUR, "an older text");
    queue(&r, r.gh.clone());
    assert_eq!(state(&r, "w-1"), State::Closed);
    let open: Vec<State> = items(&r)
        .into_iter()
        .filter(|(id, _)| id != "w-1")
        .map(|(_, state)| state)
        .collect();
    assert_eq!(open, [State::Queued]);
}

#[test]
fn a_stuck_issue_stays_stuck_until_it_is_queued_after_it_stopped() {
    let r = rig("again-old-label", setup());
    seed_stuck(&r, T1_MS + HOUR, BODY);
    queue(&r, r.gh.clone());
    queue(&r, Arc::new(listed(&[QUEUED, STUCK])));
    queue(&r, Arc::new(listed(&[])));
    assert_eq!(items(&r), [("w-1".to_string(), State::Stuck)]);
}

#[path = "plan_replace_tests.rs"]
mod replace;
