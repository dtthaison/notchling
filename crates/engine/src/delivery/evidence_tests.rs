use super::config::Config;
use super::earned::Hold;
use super::evidence::{app_change, judge, missing, repo_blockers, wired, Blocker, Facts, Item};
use super::tier::Tier;

fn complete() -> Facts {
    Facts {
        ci_green: true,
        ci_main: Some("abc".into()),
        main: Some("abc".into()),
        author_model: Some("claude-sonnet-5-5".into()),
        reviewer_model: Some("gemini-4-carbon".into()),
        reviewer_approved: true,
        repro_checked: true,
        app_change: true,
        smoke_on_m1: true,
        queued: true,
        auto_revert: true,
    }
}

fn ready() -> Config {
    let mut config = Config::defaults();
    config.phase = 3;
    config.delivery_app_id = Some("42".into());
    config.delivery_app_key = Some("delivery-key".into());
    config
}

fn hold(tier: Tier) -> Hold {
    Hold {
        tier,
        pull: Some(7),
        at: 1,
        by: "train".into(),
    }
}

#[test]
fn a_complete_pack_misses_nothing() {
    assert!(missing(&complete()).is_empty());
}

#[test]
fn an_empty_pack_misses_every_item() {
    let facts = Facts {
        app_change: true,
        ..Facts::default()
    };
    assert_eq!(missing(&facts), Item::ALL.to_vec());
}

#[test]
fn ci_must_be_green_on_the_latest_main() {
    let mut facts = complete();
    facts.ci_main = Some("old".into());
    assert_eq!(missing(&facts), vec![Item::CiGreenOnMain]);
    let mut facts = complete();
    facts.ci_green = false;
    assert_eq!(missing(&facts), vec![Item::CiGreenOnMain]);
    let mut facts = complete();
    facts.main = None;
    facts.ci_main = None;
    assert_eq!(missing(&facts), vec![Item::CiGreenOnMain]);
}

#[test]
fn the_reviewer_model_must_differ_from_the_author() {
    let mut facts = complete();
    facts.reviewer_model = Some(" Claude-Sonnet-5-5 ".into());
    assert_eq!(missing(&facts), vec![Item::OtherReviewer]);
    let mut facts = complete();
    facts.reviewer_model = None;
    assert_eq!(missing(&facts), vec![Item::OtherReviewer]);
    let mut facts = complete();
    facts.author_model = Some(String::new());
    assert_eq!(missing(&facts), vec![Item::OtherReviewer]);
    let mut facts = complete();
    facts.reviewer_approved = false;
    assert_eq!(missing(&facts), vec![Item::OtherReviewer]);
}

#[test]
fn the_repro_queue_and_revert_are_each_needed() {
    for (item, edit) in [
        (
            Item::VerifierRepro,
            (|f: &mut Facts| f.repro_checked = false) as fn(&mut Facts),
        ),
        (Item::MergeQueue, |f: &mut Facts| f.queued = false),
        (Item::AutoRevert, |f: &mut Facts| f.auto_revert = false),
    ] {
        let mut facts = complete();
        edit(&mut facts);
        assert_eq!(missing(&facts), vec![item]);
    }
}

#[test]
fn the_smoke_run_is_needed_only_for_app_changes() {
    let mut facts = complete();
    facts.smoke_on_m1 = false;
    assert_eq!(missing(&facts), vec![Item::SmokeOnM1]);
    facts.app_change = false;
    assert!(missing(&facts).is_empty());
}

#[test]
fn app_changes_are_shipped_code_not_tests_or_docs() {
    assert!(app_change(&["crates/app/src/chat/view.rs"]));
    assert!(app_change(&["locales/en/mac/chat.ftl"]));
    assert!(!app_change(&["crates/app/src/chat/view_tests.rs"]));
    assert!(!app_change(&["crates/notchlingd/tests/golden/a.json"]));
    assert!(!app_change(&["docs/a.md", "changes/x.md"]));
    assert!(!app_change::<&str>(&[]));
}

#[test]
fn the_repo_needs_phase_three_and_the_delivery_app() {
    let config = Config::defaults();
    assert_eq!(repo_blockers(&config), vec![Blocker::Phase, Blocker::NoApp]);
    let mut config = ready();
    assert!(repo_blockers(&config).is_empty());
    config.delivery_app_id = None;
    config.delivery_app_key = None;
    assert_eq!(repo_blockers(&config), vec![Blocker::NoApp]);
}

#[test]
fn t0_and_t1_merge_alone_only_with_a_complete_pack() {
    let config = ready();
    for tier in [Tier::T0, Tier::T1] {
        let verdict = judge(&config, tier, &complete(), &[]);
        assert!(verdict.alone, "{tier:?}");
        assert!(verdict.blockers.is_empty());
        let mut facts = complete();
        facts.auto_revert = false;
        let verdict = judge(&config, tier, &facts, &[]);
        assert!(!verdict.alone);
        assert_eq!(verdict.missing, vec![Item::AutoRevert]);
        assert_eq!(verdict.blockers, vec![Blocker::Evidence]);
    }
}

#[test]
fn t2_always_waits() {
    let verdict = judge(&ready(), Tier::T2, &complete(), &[]);
    assert!(!verdict.alone);
    assert!(verdict.blockers.contains(&Blocker::AlwaysPerson));
}

#[test]
fn a_reverted_tier_needs_a_person_and_the_other_does_not() {
    let config = ready();
    let holds = [hold(Tier::T1)];
    let t1 = judge(&config, Tier::T1, &complete(), &holds);
    assert!(!t1.alone);
    assert_eq!(t1.blockers, vec![Blocker::NeedsPerson]);
    assert!(judge(&config, Tier::T0, &complete(), &holds).alone);
}

#[test]
fn without_the_app_nothing_merges_alone() {
    let mut config = ready();
    config.delivery_app_id = None;
    config.delivery_app_key = None;
    let verdict = judge(&config, Tier::T0, &complete(), &[]);
    assert!(!verdict.alone);
    assert_eq!(verdict.blockers, vec![Blocker::NoApp]);
}

#[test]
fn what_a_repo_can_collect_today_leaves_review_smoke_and_revert_missing() {
    let config = Config::defaults();
    assert_eq!(
        missing(&wired(&config, Tier::T1)),
        vec![
            Item::CiGreenOnMain,
            Item::OtherReviewer,
            Item::SmokeOnM1,
            Item::MergeQueue,
            Item::AutoRevert
        ]
    );
    let mut config = ready();
    config.checks.train = vec!["guard".into()];
    assert_eq!(
        missing(&wired(&config, Tier::T0)),
        vec![Item::OtherReviewer, Item::AutoRevert]
    );
}

#[test]
fn every_item_and_blocker_has_words() {
    for item in Item::ALL {
        assert!(!item.title().is_empty());
        assert!(!item.key().is_empty());
    }
    for blocker in [
        Blocker::Phase,
        Blocker::NoApp,
        Blocker::AlwaysPerson,
        Blocker::NeedsPerson,
        Blocker::Evidence,
    ] {
        assert!(!blocker.title().is_empty());
    }
}
