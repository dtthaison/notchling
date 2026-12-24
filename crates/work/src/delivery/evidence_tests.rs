use super::autonomy::{Condition, Conditions, Level};
use super::config::Config;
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
        no_delegate_record: false,
        repro_checked: true,
        fixes_a_bug: false,
        app_change: true,
        smoke_on_m1: true,
        queued: true,
        auto_revert: true,
        verified_issue: true,
        trusted_author: true,
        caps_ok: true,
        budget_held: false,
    }
}

fn ready() -> Config {
    let mut config = Config::defaults();
    config.phase = 3;
    config
}

const MET: Conditions = Conditions {
    gate_pinned: true,
    merge_switch_on: true,
    shadow_compared: true,
};

const NONE: Conditions = Conditions {
    gate_pinned: false,
    merge_switch_on: false,
    shadow_compared: false,
};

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
fn the_repo_needs_phase_three_and_every_condition_of_point_five() {
    assert_eq!(
        repo_blockers(&Config::defaults(), &NONE),
        vec![
            Blocker::Phase,
            Blocker::Condition(Condition::GatePinned),
            Blocker::Condition(Condition::MergeSwitchOn),
            Blocker::Condition(Condition::ShadowCompared),
        ]
    );
    assert!(repo_blockers(&ready(), &MET).is_empty());
    let shadow_only = Conditions {
        shadow_compared: false,
        ..MET
    };
    assert_eq!(
        repo_blockers(&ready(), &shadow_only),
        vec![Blocker::Condition(Condition::ShadowCompared)]
    );
}

#[test]
fn the_delivery_app_fields_no_longer_decide_anything() {
    let mut config = ready();
    assert!(repo_blockers(&config, &MET).is_empty());
    config.delivery_app_id = Some("42".into());
    config.delivery_app_key = Some("delivery-key".into());
    assert!(repo_blockers(&config, &MET).is_empty());
    assert_eq!(repo_blockers(&config, &NONE).len(), 3);
}

#[test]
fn t0_and_t1_merge_alone_only_with_a_complete_pack() {
    let config = ready();
    for tier in [Tier::T0, Tier::T1] {
        let verdict = judge(&config, &MET, tier, Level::Tiered, false, &complete());
        assert!(verdict.alone, "{tier:?}");
        assert!(verdict.blockers.is_empty());
        let mut facts = complete();
        facts.auto_revert = false;
        let verdict = judge(&config, &MET, tier, Level::Tiered, false, &facts);
        assert!(!verdict.alone);
        assert_eq!(verdict.missing, vec![Item::AutoRevert]);
        assert_eq!(verdict.blockers, vec![Blocker::Evidence]);
    }
}

#[test]
fn t2_always_waits() {
    let verdict = judge(&ready(), &MET, Tier::T2, Level::Tiered, false, &complete());
    assert!(!verdict.alone);
    assert_eq!(verdict.blockers, vec![Blocker::AlwaysPerson]);
}

#[test]
fn a_missing_condition_stops_every_tier() {
    for tier in [Tier::T0, Tier::T1] {
        let verdict = judge(&ready(), &NONE, tier, Level::Tiered, false, &complete());
        assert!(!verdict.alone);
        assert_eq!(verdict.blockers.len(), 3);
    }
}

#[test]
fn nothing_in_the_config_counts_as_evidence() {
    let all = Item::ALL.to_vec();
    let mut want = all.clone();
    want.retain(|i| *i != Item::SmokeOnM1);
    assert_eq!(missing(&wired(&["docs/a.md"])), want);
    assert_eq!(missing(&wired(&["crates/a/src/x.rs"])), all);
    let facts = wired(&["docs/a.md"]);
    assert!(!facts.ci_green && facts.ci_main.is_none() && facts.main.is_none());
    assert!(!facts.repro_checked && !facts.queued && !facts.auto_revert);
}

#[test]
fn the_smoke_need_follows_the_changed_paths() {
    assert!(wired(&["locales/en/chat.ftl"]).app_change);
    assert!(wired(&["crates/app/src/x.rs"]).app_change);
    assert!(!wired(&["crates/app/src/x_tests.rs"]).app_change);
    assert!(!wired(&["docs/a.md"]).app_change);
    assert!(!wired::<&str>(&[]).app_change);
}

#[test]
fn every_item_and_blocker_has_words() {
    for item in Item::ALL {
        assert!(!item.title().is_empty());
        assert!(!item.key().is_empty());
    }
    let mut blockers = vec![Blocker::Phase, Blocker::AlwaysPerson, Blocker::Evidence];
    blockers.extend(Condition::ALL.into_iter().map(Blocker::Condition));
    for blocker in blockers {
        assert!(!blocker.title().is_empty());
        assert!(!blocker.key().is_empty());
    }
}

#[test]
fn facts_with_no_store_behind_them_treat_the_author_as_outside() {
    assert!(!wired(&["src/a.rs"]).trusted_author);
}

#[test]
fn a_spent_budget_holds_a_merge_with_the_reason_budget() {
    let mut facts = complete();
    facts.budget_held = true;
    let verdict = judge(&ready(), &MET, Tier::T0, Level::Tiered, false, &facts);
    assert!(!verdict.alone);
    assert_eq!(verdict.blockers, vec![Blocker::Budget]);
    assert_eq!(Blocker::Budget.key(), "budget");
    let free = judge(&ready(), &MET, Tier::T0, Level::Tiered, false, &complete());
    assert!(free.alone);
}

#[test]
fn full_lands_a_t2_change_unless_it_always_waits() {
    let mut config = ready();
    config.phase = 4;
    let lands = judge(&config, &MET, Tier::T2, Level::Full, false, &complete());
    assert!(lands.alone, "{lands:?}");
    for tier in [Tier::T0, Tier::T1, Tier::T2] {
        for level in [Level::Ask, Level::Tiered, Level::Full] {
            let held = judge(&config, &MET, tier, level, true, &complete());
            assert_eq!(held.blockers, vec![Blocker::AlwaysPerson], "{tier:?}");
        }
    }
    assert_ne!(
        Blocker::AlwaysPerson.title_at(Level::Full),
        Blocker::AlwaysPerson.title_at(Level::Tiered)
    );
}
