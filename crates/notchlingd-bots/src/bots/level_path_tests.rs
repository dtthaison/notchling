use super::*;
use crate::bots_plan_next::Lack;
use notchling_work::bots::Level;

const BELOW: [Level; 3] = [Level::ReviewOnly, Level::Watch, Level::Off];

fn lowers(store: &Arc<BotStore>, level: Level) -> Hook {
    let store = store.clone();
    Box::new(move || {
        store.set_level(None, "proj", level).unwrap();
    })
}

fn allowed_at(level: Level) -> Office {
    let o = office(docs_plan("S"), None);
    let card = o.planned();
    o.allow(&card);
    o.store.set_level(None, "proj", level).unwrap();
    o
}

fn nothing_left(o: &Office, name: &str) {
    assert!(o.untouched(), "{name}");
    assert!(o.write.pulls().is_empty(), "{name}");
    assert!(o.build_notices.told().is_empty(), "{name}");
}

fn goes_on_when_raised(o: &Office, name: &str) {
    o.store.set_level(None, "proj", Level::Active).unwrap();
    for _ in 0..3 {
        o.go(MINUTE);
    }
    let item = o.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Merge), "{name}");
    assert_eq!(o.write.pulls().len(), 1, "{name}");
    assert!(branch_at(&o.wire.remote).is_some(), "{name}");
}

#[test]
fn a_labelled_issue_is_not_even_planned_below_active() {
    for level in BELOW {
        let o = office(docs_plan("S"), None);
        o.store.set_level(None, "proj", level).unwrap();
        o.dispatcher.reconcile();
        for _ in 0..3 {
            assert_eq!(o.go(5 * MINUTE), 0, "{level:?}");
        }
        assert!(o.store.list_items(Some("proj"), None).unwrap().is_empty());
        assert_eq!(o.planner.seat.count(), 0, "{level:?}");
        assert!(o.consent.store().open_rows().unwrap().is_empty());
        nothing_left(&o, level.as_str());
    }
}

#[test]
fn an_allowed_plan_is_not_built_below_active_and_is_once_it_is_active() {
    for level in BELOW {
        let o = allowed_at(level);
        for _ in 0..3 {
            assert_eq!(o.go(5 * MINUTE), 0, "{level:?}");
        }
        assert_eq!(o.item().state, State::Building, "{level:?}");
        assert_eq!(o.writer.seat.count(), 0, "{level:?}");
        nothing_left(&o, level.as_str());
        goes_on_when_raised(&o, level.as_str());
    }
}

#[test]
fn allow_below_active_says_that_the_builder_waits_for_its_level() {
    let o = office(docs_plan("S"), None);
    let card = o.planned();
    o.store
        .set_level(Some("builder"), "proj", Level::ReviewOnly)
        .unwrap();
    o.allow(&card);
    until("the user is told", || !o.plan_notices.told().is_empty());
    let waits = Blocked::Allowed(Next::Waits(vec![Lack::Level]));
    assert_eq!(o.plan_notices.told(), [(o.item().id, waits)]);
}

#[test]
fn a_level_lowered_while_the_builder_writes_keeps_the_change_on_this_mac() {
    for level in BELOW {
        let o = office(docs_plan("S"), None);
        let card = o.planned();
        o.allow(&card);
        *o.writer.then.lock().unwrap() = Some(lowers(&o.store, level));
        assert_eq!(o.go(MINUTE / 2), 1, "{level:?}");
        assert_eq!(o.writer.seat.count(), 1, "{level:?}");
        assert!(o.delegate.asked().is_empty(), "{level:?}");
        nothing_left(&o, level.as_str());
        for _ in 0..2 {
            assert_eq!(o.go(5 * MINUTE), 0, "{level:?}");
        }
        nothing_left(&o, level.as_str());
        *o.writer.then.lock().unwrap() = None;
        goes_on_when_raised(&o, level.as_str());
    }
}

#[test]
fn a_level_lowered_after_the_push_opens_no_pull_request() {
    for level in BELOW {
        let o = office(docs_plan("S"), None);
        let card = o.planned();
        o.allow(&card);
        *o.wire.pushed.lock().unwrap() = Some(lowers(&o.store, level));
        assert_eq!(o.go(MINUTE / 2), 1, "{level:?}");
        assert!(branch_at(&o.wire.remote).is_some(), "{level:?}");
        assert!(o.write.pulls().is_empty(), "{level:?}");
        assert!(o.build_notices.told().is_empty(), "{level:?}");
        for _ in 0..2 {
            assert_eq!(o.go(5 * MINUTE), 0, "{level:?}");
        }
        assert!(o.write.pulls().is_empty(), "{level:?}");
        goes_on_when_raised(&o, level.as_str());
    }
}
