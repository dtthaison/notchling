use super::*;
use notchling_work::bots::Actor;

const PULLS: &str = "repos/dtthaison/r/pulls?state=open";
const PULL: &str = "repos/dtthaison/r/pulls/40";
const OLD: &str = "an older text";

fn pull(state: &str, branch: &str) -> Value {
    let sha = "a".repeat(40);
    json!({"number": 40, "state": state, "updated_at": T3, "title": TITLE, "body": "",
        "draft": true, "user": {"login": "notchling-agents[bot]"},
        "head": {"sha": sha, "ref": branch}, "base": {"sha": sha, "ref": "main"}})
}

fn opened_40(r: &Rig, id: &str) {
    let mut built = r.store.build_state(id).unwrap();
    built.branch = Some("agent/5-x".into());
    built.pr = Some(40);
    r.store.save_build_state(id, &built).unwrap();
}

fn blocked(r: &Rig, detail: &'static str, text: &str) {
    let mut item = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    item.state = State::Building;
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256(TITLE, text));
    item.dedupe_key = Some("issue:5".to_string());
    r.store.insert_item(&item).unwrap();
    let by = Actor::code().detail(detail);
    r.store
        .apply_by("w-1", ItemEvent::Question, T1_MS + HOUR, None, &by)
        .unwrap();
}

fn fresh(r: &Rig) -> Vec<State> {
    items(r)
        .into_iter()
        .filter(|(id, _)| id != "w-1")
        .map(|(_, state)| state)
        .collect()
}

#[test]
fn an_edited_issue_starts_over_only_after_its_open_pull_request_is_closed() {
    let r = rig("replace-stuck", setup());
    seed_stuck(&r, T1_MS - HOUR, OLD);
    opened_40(&r, "w-1");
    let t = r.gh.transport();
    let open = pull("open", "agent/5-x").to_string();
    t.ok(PULL, &open, None).ok(PULL, &open, None);
    t.ok(PULL, &pull("closed", "agent/5-x").to_string(), None);
    for _ in 0..2 {
        let queue = PlanQueue::new(r.gh.clone()).with_notices(r.notices.clone());
        assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
        assert_eq!(items(&r), [("w-1".to_string(), State::Stuck)]);
        let told = r.notices.told();
        assert_eq!(
            told.last(),
            Some(&("w-1".to_string(), Blocked::PullOpen(40)))
        );
    }
    queue(&r, r.gh.clone());
    assert_eq!(state(&r, "w-1"), State::Closed);
    assert_eq!(fresh(&r), [State::Queued]);
}

#[test]
fn an_item_closed_with_an_open_pull_request_holds_the_next_one_back() {
    let r = rig("replace-closed", setup());
    seed_closed(&r, "w-1", T1_MS - HOUR);
    opened_40(&r, "w-1");
    let t = r.gh.transport();
    t.ok(PULL, &pull("open", "agent/5-x").to_string(), None);
    t.ok(PULL, &pull("closed", "agent/5-x").to_string(), None);
    queue(&r, r.gh.clone());
    assert!(fresh(&r).is_empty());
    queue(&r, r.gh.clone());
    assert_eq!(fresh(&r), [State::Queued]);
}

#[test]
fn a_pull_request_the_store_never_saw_is_found_by_its_branch() {
    let r = rig("replace-branch", setup());
    seed_stuck(&r, T1_MS - HOUR, OLD);
    let t = r.gh.transport();
    let rows = json!([pull("open", "someone/else"), pull("open", "agent/5-x")]);
    t.ok(PULLS, &rows.to_string(), None);
    t.ok(PULLS, "[]", None);
    queue(&r, r.gh.clone());
    assert_eq!(items(&r), [("w-1".to_string(), State::Stuck)]);
    queue(&r, r.gh.clone());
    assert_eq!(state(&r, "w-1"), State::Closed);
    assert_eq!(fresh(&r), [State::Queued]);
}

#[test]
fn an_unread_pull_request_holds_the_issue_back_and_loses_nothing() {
    let r = rig("replace-unread", setup());
    seed_stuck(&r, T1_MS - HOUR, OLD);
    opened_40(&r, "w-1");
    r.gh.transport().fail(PULL, Error::Timeout);
    let outcome = PlanQueue::new(r.gh.clone()).run(ctx(&r), CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Failed);
    assert_eq!(items(&r), [("w-1".to_string(), State::Stuck)]);
}

#[test]
fn an_edited_issue_queued_again_between_two_looks_starts_over() {
    for detail in ["edited", "renamed", "text_changed", "bad_title"] {
        let r = rig(&format!("replace-{detail}"), setup());
        blocked(&r, detail, OLD);
        queue(&r, r.gh.clone());
        assert_eq!(state(&r, "w-1"), State::Closed, "{detail}");
        assert_eq!(fresh(&r), [State::Queued], "{detail}");
        queue(&r, r.gh.clone());
        assert_eq!(items(&r).len(), 2, "{detail}");
    }
}

#[test]
fn a_title_no_pull_request_can_have_is_not_even_planned() {
    let title = "Fix the zero\u{200b}width name";
    let r = rig("bad-title", setup());
    let issue = json!({"number": 5, "state": "open", "updated_at": T3,
        "labels": [{"name": QUEUED}], "title": title, "body": BODY,
        "user": {"login": OWNER}});
    let route = "repos/dtthaison/r/issues/5";
    r.gh.transport().ok(route, &issue.to_string(), None);
    r.gh.issue(&Repo::parse("dtthaison/r").unwrap(), 5, None)
        .unwrap();
    let mut item = WorkItem::new("w-1", "p", "bug", title, 1);
    item.state = State::Queued;
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256(title, BODY));
    r.store.insert_item(&item).unwrap();
    go(&r);
    assert!(matches!(state(&r, "w-1"), State::Blocked(_)));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("bad_title"));
    assert_eq!(r.notices.told(), [("w-1".to_string(), Blocked::Title)]);
    assert!(r.session.inner.starts().is_empty());
    assert_eq!(go(&r), 0);
}

#[test]
fn a_blocked_item_whose_text_is_still_the_same_is_left_alone() {
    for detail in ["bad_title", "question", "failed"] {
        let r = rig(&format!("replace-same-{detail}"), setup());
        blocked(&r, detail, BODY);
        queue(&r, r.gh.clone());
        assert!(matches!(state(&r, "w-1"), State::Blocked(_)), "{detail}");
        assert!(fresh(&r).is_empty(), "{detail}");
    }
}

#[path = "plan_closed_tests.rs"]
mod closed;
