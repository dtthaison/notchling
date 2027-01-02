use super::*;
use crate::bots_plan_next::{Lack, Next};
use crate::bots_plan_notices::{blocked_item, Blocked, InboxPlanNotices, PlanNotices};
use crate::github_watch::read::VAULT_OFF;
use notchling_engine::inbox::{State as Shown, DETAIL_MAX};
use notchling_work::bots::grants::{default_powers, step_up_pick, writer_pick};
use notchling_work::bots::{templates, Level};
use notchling_work::github::Error;

const HOUR: i64 = 3_600_000;

fn builder_in(r: &Rig) {
    let chosen = ["builder".to_string()];
    for (instance, mut grant) in templates::find("maintainer")
        .unwrap()
        .instances("p", "personal", &chosen)
    {
        grant.card_id = "c1".into();
        grant.expires_at = 1_000 * HOUR;
        r.store.upsert_instance(&instance).unwrap();
        r.store.upsert_grant(&grant).unwrap();
    }
    let powers = default_powers(writer_pick(), step_up_pick());
    assert!(r
        .store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap());
    for trigger in templates::builder().triggers("p", 0) {
        r.store.add_trigger(&trigger).unwrap();
    }
}

fn allowed(r: &Rig, spec: Value, ends: &str) -> Vec<Blocked> {
    let card = open(r, spec);
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(r, &card, ends);
    until("the user is told", || !r.notices.told().is_empty());
    r.notices.told().into_iter().map(|(_, why)| why).collect()
}

fn plan() -> Value {
    spec_of(Vec::new())
}

fn waits(lacks: &[Lack]) -> Vec<Blocked> {
    vec![Blocked::Allowed(Next::Waits(lacks.to_vec()))]
}

#[test]
fn allow_says_once_that_the_builder_starts() {
    let r = rig("next-starts", BODY);
    builder_in(&r);
    assert_eq!(
        allowed(&r, plan(), "applied"),
        [Blocked::Allowed(Next::Starts)]
    );
    assert_eq!(item(&r).state, State::Building);
}

#[test]
fn allow_names_each_thing_the_builder_still_lacks() {
    let bug = |r: &Rig| {
        let all = r.store.list_triggers("builder", "p").unwrap();
        let bug = all
            .into_iter()
            .find(|t| t.recipe == templates::BUILD_BUG_RECIPE);
        bug.unwrap().id
    };
    type Breaks<'a> = (&'a str, Lack, &'a dyn Fn(&Rig));
    let breaks: [Breaks<'_>; 9] = [
        ("switch", Lack::SwitchOff, &|r| {
            r.bots.set(false);
        }),
        ("vault", Lack::VaultOff, &|r| {
            r.vault.set(false);
        }),
        ("review-only", Lack::Level, &|r| {
            r.store.set_level(None, "p", Level::ReviewOnly).unwrap();
        }),
        ("watch", Lack::Level, &|r| {
            r.store.set_level(None, "p", Level::Watch).unwrap();
        }),
        ("off", Lack::Level, &|r| {
            r.store.set_level(None, "p", Level::Off).unwrap();
        }),
        ("paused", Lack::Paused, &|r| {
            r.store.set_paused(Some("p"), true).unwrap();
        }),
        ("trigger-off", Lack::Trigger, &|r| {
            r.store.set_trigger_on(&bug(r), false).unwrap();
        }),
        ("trigger-gone", Lack::Trigger, &|r| {
            r.store.remove_trigger(&bug(r)).unwrap();
        }),
        ("grant-over", Lack::Powers, &|r| {
            r.clock.store(2_000 * HOUR, Ordering::SeqCst);
        }),
    ];
    for (name, lack, broken) in breaks {
        let r = rig(&format!("next-{name}"), BODY);
        builder_in(&r);
        broken(&r);
        assert_eq!(allowed(&r, plan(), "applied"), waits(&[lack]), "{name}");
        assert_eq!(item(&r).state, State::Building, "{name}");
    }
}

#[test]
fn allow_names_the_powers_that_an_install_alone_does_not_give() {
    let r = rig("next-none", BODY);
    let missing = waits(&[Lack::NotInstalled, Lack::Powers]);
    assert_eq!(allowed(&r, plan(), "applied"), missing);

    let r = rig("next-installed", BODY);
    let chosen = ["builder".to_string()];
    let template = templates::find("maintainer").unwrap();
    for (instance, mut grant) in template.instances("p", "personal", &chosen) {
        grant.expires_at = 1_000 * HOUR;
        r.store.upsert_instance(&instance).unwrap();
        r.store.upsert_grant(&grant).unwrap();
    }
    for trigger in templates::builder().triggers("p", 0) {
        r.store.add_trigger(&trigger).unwrap();
    }
    assert_eq!(allowed(&r, plan(), "applied"), waits(&[Lack::Powers]));
}

#[test]
fn allow_of_a_split_says_that_nothing_is_built_yet() {
    let r = rig("next-split", BODY);
    builder_in(&r);
    let told = allowed(&r, spec_of(vec![part("One"), part("Two")]), "applied");
    assert_eq!(told, [Blocked::Allowed(Next::Split)]);
}

#[test]
fn allow_that_starts_nothing_says_why() {
    let gone = rig_serving("next-gone", &|github| serve_labelled(github, BODY, &[]));
    builder_in(&gone);
    let told = allowed(&gone, plan(), "withdrawn");
    assert_eq!(told, [Blocked::Allowed(Next::Gone(5))]);

    let stuck = rig_serving("next-stuck", &|github| {
        serve_labelled(github, BODY, &[QUEUED, "notchling:stuck"]);
    });
    builder_in(&stuck);
    let told = allowed(&stuck, plan(), "withdrawn");
    assert_eq!(told, [Blocked::Allowed(Next::Stuck)]);

    let edited = rig("next-edited", "other text");
    builder_in(&edited);
    let told = allowed(&edited, plan(), "withdrawn");
    assert_eq!(told, [Blocked::Refused(5, Reason::TextChanged)]);

    let unread = rig_serving("next-unread", &|_| {});
    builder_in(&unread);
    let told = allowed(&unread, plan(), "withdrawn");
    assert_eq!(told, [Blocked::Allowed(Next::NotYet)]);

    let many = rig("next-many", BODY);
    builder_in(&many);
    let parts: Vec<Value> = (0..7).map(|n| part(&format!("Part {n}"))).collect();
    let told = allowed(&many, spec_of(parts), "failed");
    assert_eq!(told, [Blocked::Allowed(Next::NotYet)]);
}

#[test]
fn allow_of_a_closed_item_says_that_nothing_starts() {
    let r = rig("next-closed", BODY);
    builder_in(&r);
    let card = open(&r, plan());
    let by = Actor::code().detail("unqueued");
    r.store
        .apply_by(ITEM, ItemEvent::Closed, 2, None, &by)
        .unwrap();
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    let told: Vec<Blocked> = r.notices.told().into_iter().map(|(_, why)| why).collect();
    assert_eq!(told, [Blocked::Allowed(Next::Gone(5))]);
}

#[test]
fn allow_of_a_plan_the_builder_cannot_make_never_says_that_it_starts() {
    for size in [json!("M"), json!("L"), Value::Null] {
        let r = rig("next-big", BODY);
        builder_in(&r);
        let mut large = plan();
        large["size"] = size.clone();
        let told = allowed(&r, large, "withdrawn");
        assert_eq!(told, [Blocked::TooBig(5)], "{size}");
        assert_eq!(item(&r).state, State::Blocked(Resume::Planning), "{size}");
        assert_eq!(item(&r).detail.as_deref(), Some("too_big"), "{size}");
    }
}

#[test]
fn allow_that_cannot_use_the_key_names_the_vault() {
    let locked = rig_serving("next-key", &|github| {
        let off = Error::Unavailable(VAULT_OFF);
        github.transport().fail("repos/dtthaison/r/issues/5", off);
    });
    builder_in(&locked);
    let told = allowed(&locked, plan(), "withdrawn");
    assert_eq!(told, [Blocked::Allowed(Next::NoKey)]);
    assert_eq!(item(&locked).state, State::WaitingForYou(Ask::Plan));
    let said = blocked_item(&item(&locked), told[0].clone(), 1);
    assert!(said.detail.contains("Secret Vault"), "{}", said.detail);
}

#[test]
fn a_second_answer_that_did_not_work_is_told_again() {
    let tmp = TempDir::new("plan-next-again");
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let notices = InboxPlanNotices::new(inbox.clone());
    let work = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    let open = || {
        let all = inbox.items();
        all.iter().filter(|i| i.state == Shown::Open).count()
    };
    notices.answered(&work, Blocked::Allowed(Next::NotYet), "card-1");
    notices.answered(&work, Blocked::Allowed(Next::NotYet), "card-1");
    assert_eq!(open(), 1);
    let first = inbox.items()[0].id.clone();
    inbox.withdraw(&first);
    assert_eq!(open(), 0);
    notices.answered(&work, Blocked::Allowed(Next::NotYet), "card-2");
    assert_eq!(open(), 1);
}

#[test]
fn a_card_of_an_item_the_queue_closed_is_taken_back() {
    let r = rig("next-taken", BODY);
    let card = open(&r, plan());
    r.cards.withdraw(ITEM);
    settled(&r, &card, "withdrawn");
    assert!(r.notices.told().is_empty());
}

#[test]
fn a_denied_plan_tells_nothing() {
    let r = rig("next-denied", BODY);
    let card = open(&r, plan());
    r.consent.decide(&card, false, None, "mac", None).unwrap();
    settled(&r, &card, "denied");
    until("the plan closes", || item(&r).state == State::Closed);
    assert!(r.notices.told().is_empty());
}

#[test]
fn the_notice_names_what_to_change_and_where() {
    let work = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    let shown = |next: Next| blocked_item(&work, Blocked::Allowed(next), 1);
    let every = [
        (Lack::SwitchOff, "Settings"),
        (Lack::VaultOff, "Secret Vault"),
        (
            Lack::NotInstalled,
            "notchling bot propose maintainer --project \"p\" --only builder",
        ),
        (
            Lack::Level,
            "notchling bot level active --project \"p\" --bot builder",
        ),
        (Lack::Paused, "Resume"),
        (Lack::Powers, "notchling bot grant builder --project \"p\""),
        (Lack::Trigger, "notchling bot trigger on"),
        (Lack::Unread, "Bots"),
    ];
    for (lack, says) in every {
        let one = shown(Next::Waits(vec![lack]));
        assert!(one.detail.contains(says), "{lack:?}: {}", one.detail);
        assert!(one.title.contains("can't start"), "{}", one.title);
    }
    let two = shown(Next::Waits(vec![Lack::NotInstalled, Lack::Powers]));
    assert!(two.detail.contains(every[2].1), "{}", two.detail);
    assert!(two.detail.contains(every[5].1), "{}", two.detail);
    let all: Vec<Lack> = every.iter().map(|(lack, _)| *lack).collect();
    let long = shown(Next::Waits(all));
    assert!(long.detail.chars().count() <= DETAIL_MAX);
    assert!(long.detail.contains(every[0].1), "{}", long.detail);
    assert!(long.detail.contains("More is missing"), "{}", long.detail);
    let titles = [
        Next::Starts,
        Next::Split,
        Next::Waits(vec![Lack::Level]),
        Next::Gone(5),
        Next::NotYet,
    ]
    .map(|next| shown(next).title);
    for (n, title) in titles.iter().enumerate() {
        assert!(!titles[..n].contains(title), "{title}");
    }
}

#[test]
fn each_allow_leaves_one_open_notice_in_the_real_inbox() {
    let tmp = TempDir::new("plan-next-inbox");
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let notices = InboxPlanNotices::new(inbox.clone());
    let mut work = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    work.rev = 3;
    notices.blocked(&work, Blocked::Allowed(Next::Waits(vec![Lack::Level])));
    notices.blocked(&work, Blocked::Allowed(Next::Waits(vec![Lack::Level])));
    assert_eq!(inbox.items().len(), 1);
    work.rev = 7;
    notices.blocked(&work, Blocked::Allowed(Next::Starts));
    assert_eq!(inbox.items().len(), 2);
}
