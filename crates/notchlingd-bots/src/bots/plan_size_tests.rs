use super::*;
use crate::bots_plan_notices::{blocked_item, InboxPlanNotices};
use crate::github_watch::read::{KEY_DENIED, VAULT_OFF};
use crate::inbox_ops::InboxOps;
use notchling_engine::inbox::Item;
use notchling_work::bots::{Actor, ItemEvent};

fn planned(tag: &str, size: &str, split: Value) -> Rig {
    let mut spec = good();
    spec["size"] = json!(size);
    spec["split"] = split;
    let script = vec![Step::Pass(spec), Step::Pass(good())];
    let r = rig(tag, Setup { script, ..setup() });
    seed(&r, "w-1", State::Queued);
    go(&r);
    r
}

fn looked(r: &Rig) -> usize {
    let queue = PlanQueue::new(r.gh.clone()).with_notices(r.notices.clone());
    assert_eq!(queue.run(ctx(r), CancelToken::new()), RecipeOutcome::Pass);
    r.store.list_items(Some("p"), None).unwrap().len()
}

#[test]
fn a_plan_the_builder_cannot_build_is_told_before_any_card() {
    for size in ["M", "L"] {
        let r = planned(&format!("size-{size}"), size, json!([]));
        let item = r.store.get_item("w-1").unwrap().unwrap();
        assert_eq!(item.state.as_text(), "blocked:planning", "{size}");
        assert_eq!(item.detail.as_deref(), Some("too_big"), "{size}");
        assert!(r.cards.opened().is_empty(), "{size}");
        assert_eq!(
            r.notices.told(),
            [("w-1".to_string(), Blocked::TooBig(5))],
            "{size}"
        );
        assert_eq!(item.size.as_deref(), Some(size));
        assert_eq!(looked(&r), 1, "{size}");
        assert_eq!(state(&r, "w-1"), item.state, "{size}");
    }
}

#[test]
fn a_small_plan_and_a_split_one_still_get_their_card() {
    let small = planned("size-small", "S", json!([]));
    let part = |title: &str| {
        json!({"title": title, "why": "because", "size": "S",
            "where": ["crates/app/src/inbox/view.rs"]})
    };
    let split = planned("size-split", "L", json!([part("One"), part("Two")]));
    for r in [small, split] {
        assert_eq!(state(&r, "w-1"), State::WaitingForYou(Ask::Plan));
        assert_eq!(r.cards.opened().len(), 1);
        assert!(r.notices.told().is_empty());
    }
}

#[test]
fn an_issue_that_was_too_big_is_planned_again_once_its_text_changed() {
    let r = rig("size-again", setup());
    let mut item = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    item.state = State::Planning;
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256(TITLE, "an older, longer text"));
    item.dedupe_key = Some("issue:5".to_string());
    r.store.insert_item(&item).unwrap();
    let by = Actor::code().detail("too_big");
    r.store
        .apply_by("w-1", ItemEvent::Question, 2, None, &by)
        .unwrap();
    assert_eq!(looked(&r), 2);
    assert_eq!(state(&r, "w-1"), State::Closed);
}

#[test]
fn the_notice_of_a_plan_that_is_too_big_says_what_helps() {
    let item = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    let card = blocked_item(&item, Blocked::TooBig(5), 1);
    assert!(card.title.contains("#5"), "{}", card.title);
    assert!(card.detail.contains("split"), "{}", card.detail);
    assert!(card.detail.contains(QUEUED), "{}", card.detail);
}

fn open_notices(inbox: &InboxOps) -> Vec<Item> {
    let notices = inbox.items().into_iter();
    notices
        .filter(|i| i.state == notchling_engine::inbox::State::Open)
        .collect()
}

#[test]
fn a_queue_that_may_not_read_the_issues_tells_it_once_a_day_in_the_inbox() {
    for (name, error, says) in [
        ("vault", Error::Unavailable(VAULT_OFF), "Secret Vault"),
        ("denied", Error::Unavailable(KEY_DENIED), "Secret Vault"),
        ("forbidden", Error::Forbidden, "GitHub"),
        ("not-found", Error::NotFound, "GitHub"),
    ] {
        let r = rig(&format!("unread-{name}"), setup());
        let room = Arc::new(crate::acting_ops_tests::FakeRoom::default());
        let inbox = InboxOps::new(r._dir.0.join("inbox"), room);
        let notices = Arc::new(InboxPlanNotices::new(inbox.clone()));
        let look = |error: &Error| {
            let gh = FakeGitHub::fake();
            gh.transport().fail(
                "repos/dtthaison/r/issues?labels=notchling:queued",
                error.clone(),
            );
            let queue = PlanQueue::new(Arc::new(gh)).with_notices(notices.clone());
            assert_eq!(
                queue.run(ctx(&r), CancelToken::new()),
                RecipeOutcome::Failed
            );
            open_notices(&inbox).len()
        };
        assert_eq!(look(&Error::Unavailable("the network")), 0, "{name}");
        assert_eq!(look(&error), 1, "{name}");
        let first = open_notices(&inbox).remove(0);
        let names_it = first.title.split(' ').any(|word| word == "p");
        assert!(names_it, "{}", first.title);
        assert!(first.detail.contains(says), "{name}: {}", first.detail);
        r.clock.advance(5 * 60_000);
        assert_eq!(look(&error), 1, "{name}");
        r.clock.advance(24 * HOUR);
        assert_eq!(look(&error), 2, "{name}");
        assert_eq!(look(&error), 2, "{name}");
    }
}

#[test]
fn a_queue_with_its_key_and_its_issues_tells_nothing() {
    let r = rig("unread-not", setup());
    looked(&r);
    assert!(r.notices.told().is_empty());
}
