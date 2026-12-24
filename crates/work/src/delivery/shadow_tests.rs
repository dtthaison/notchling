use super::autonomy::Level;
use super::evidence::{Facts, Item};
use super::shadow::{
    entries, merge_missing, observe, open_pulls, passed, report, settle, tally, would_merge, End,
    Judged, Judgement, Need, DAY, DOC, JUDGE, KEPT_PASS_DAYS, MIN_DAYS, MIN_SETTLED,
};
use super::sources::Sources;
use super::tier::Tier;
use notchling_engine::sessions::testutil::TempDir;

fn full() -> Facts {
    Facts {
        ci_green: true,
        ci_main: Some("a".into()),
        main: Some("a".into()),
        author_model: Some("one".into()),
        reviewer_model: Some("two".into()),
        reviewer_approved: true,
        repro_checked: true,
        fixes_a_bug: false,
        app_change: false,
        smoke_on_m1: true,
        queued: true,
        auto_revert: true,
        verified_issue: true,
        trusted_author: true,
        caps_ok: true,
        no_delegate_record: false,
        budget_held: false,
    }
}

fn yes() -> Judged {
    Judged {
        would_merge: true,
        waits: false,
        because: Vec::new(),
    }
}

fn no() -> Judged {
    Judged {
        would_merge: false,
        waits: false,
        because: vec!["x".into()],
    }
}

fn waits() -> Judged {
    Judged {
        would_merge: false,
        waits: true,
        because: vec!["wait".into()],
    }
}

fn judged(tiered: Judged, full: Judged) -> Judgement {
    Judgement {
        tier: Tier::T1,
        review: Default::default(),
        pending: Vec::new(),
        tiered,
        full,
    }
}

fn both(one: Judged) -> Judgement {
    judged(one.clone(), one)
}

fn said(would: bool) -> Judgement {
    both(if would { yes() } else { no() })
}

fn a_week(data: &std::path::Path, project: &str) {
    for day in 0..MIN_DAYS {
        passed(data, project, 100 + day * DAY).unwrap();
    }
}

#[test]
fn full_evidence_off_the_floor_would_merge() {
    let found = would_merge(Tier::T1, false, &full());
    assert_eq!((found.tiered.clone(), found.full), (yes(), yes()));
    assert!(found.pending.is_empty());
}

#[test]
fn a_t2_change_waits_at_tiered_and_lands_at_full_unless_it_always_waits() {
    let found = would_merge(Tier::T2, false, &full());
    assert!(!found.tiered.would_merge && found.tiered.waits);
    assert_eq!(found.tiered.because.len(), 1);
    assert_eq!(found.full, yes());
    let found = would_merge(Tier::T2, true, &full());
    assert!(found.full.waits && !found.full.would_merge);
    assert_ne!(found.full.because, found.tiered.because);
}

#[test]
fn missing_evidence_is_named() {
    let mut facts = full();
    facts.repro_checked = false;
    facts.queued = false;
    let found = would_merge(Tier::T1, false, &facts);
    assert!(!found.tiered.would_merge && !found.tiered.waits);
    assert_eq!(found.tiered.because.len(), 2);
}

#[test]
fn the_smoke_run_is_pending_and_not_missing() {
    let facts = Facts {
        app_change: true,
        smoke_on_m1: false,
        ..full()
    };
    let found = would_merge(Tier::T1, false, &facts);
    assert_eq!(found.tiered, yes());
    assert_eq!(found.full, yes());
    assert_eq!(found.pending, vec![Item::SmokeOnM1]);
}

#[test]
fn a_spent_budget_is_named() {
    let facts = Facts {
        budget_held: true,
        ..full()
    };
    let found = would_merge(Tier::T1, false, &facts);
    assert!(!found.tiered.would_merge);
    assert_eq!(found.tiered.because.len(), 1);
}

#[test]
fn an_observation_updates_one_open_row() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "Octo/Hello", 7, "h1", &said(false), 100).unwrap();
    observe(&data, "octo/hello", 7, "h2", &said(true), 200).unwrap();
    let rows = entries(&data, Some("octo/hello")).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].head, "h2");
    assert!(rows[0].would_merge && rows[0].because.is_empty());
    assert_eq!((rows[0].first_seen, rows[0].seen), (100, 200));
    assert_eq!(open_pulls(&data, "octo/hello").unwrap(), vec![7]);
}

#[test]
fn settling_closes_the_row_once() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "octo/hello", 7, "h1", &said(true), 100).unwrap();
    settle(&data, "octo/hello", 7, "h1", End::Merged, 300).unwrap();
    settle(&data, "octo/hello", 7, "h1", End::Closed, 400).unwrap();
    let rows = entries(&data, None).unwrap();
    assert_eq!(rows[0].end, End::Merged);
    assert_eq!(rows[0].ended_at, Some(300));
    assert!(open_pulls(&data, "octo/hello").unwrap().is_empty());
}

#[test]
fn open_is_not_settled() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "octo/hello", 7, "h1", &said(true), 100).unwrap();
    settle(&data, "octo/hello", 7, "h1", End::Open, 300).unwrap();
    assert_eq!(entries(&data, None).unwrap()[0].end, End::Open);
}

#[test]
fn disagreements_are_the_ends_that_differ() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    for (n, would, end) in [
        (1, true, End::Merged),
        (2, false, End::Merged),
        (3, true, End::Closed),
        (4, false, End::Closed),
        (5, true, End::Open),
    ] {
        observe(&data, "octo/hello", n, "h", &said(would), 100).unwrap();
        settle(&data, "octo/hello", n, "h", end, 150).unwrap();
    }
    let rows = entries(&data, None).unwrap();
    let counts = tally(&rows, Level::Tiered);
    assert_eq!((counts.seen, counts.open), (5, 1));
    assert_eq!((counts.agree, counts.disagree), (2, 2));
    assert_eq!((counts.merged, counts.closed), (2, 2));
    let made = report(&data, None, 100 + 8 * DAY).unwrap();
    let numbers: Vec<u64> = made.disagreements.iter().map(|e| e.pull).collect();
    assert_eq!(numbers, vec![2, 3]);
    assert_eq!(made.days, 8);
    assert!(!made.compared, "5 pull requests, 4 settled, is too few");
}

fn settled_rows(data: &std::path::Path, project: &str, count: u64, would: bool) {
    for n in 1..=count {
        observe(data, project, n, "h", &said(would), 100).unwrap();
        settle(data, project, n, "h", End::Merged, 150).unwrap();
    }
    a_week(data, project);
}

#[test]
fn an_open_pull_request_that_would_merge_is_not_one_that_was_compared() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    settled_rows(&data, "octo/hello", MIN_SETTLED, false);
    observe(&data, "octo/hello", 90, "h", &said(true), 100).unwrap();
    let made = report(&data, None, 100 + 8 * DAY).unwrap();
    assert_eq!(made.counts.would_merge, 1);
    assert!(!made.compared);
    assert!(!made.full.compared);
}

#[test]
fn compared_needs_ten_settled_pull_requests_and_one_would_merge() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    settled_rows(&data, "octo/few", MIN_SETTLED - 1, true);
    assert!(
        !report(&data, Some("octo/few"), 100 + 8 * DAY)
            .unwrap()
            .compared
    );
    settled_rows(&data, "octo/enough", MIN_SETTLED, true);
    assert!(
        report(&data, Some("octo/enough"), 100 + 8 * DAY)
            .unwrap()
            .compared
    );
}

#[test]
fn a_record_that_never_said_would_merge_proves_nothing() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    settled_rows(&data, "octo/never", MIN_SETTLED + 5, false);
    let made = report(&data, Some("octo/never"), 100 + 30 * DAY).unwrap();
    assert_eq!(made.counts.agree + made.counts.disagree, MIN_SETTLED + 5);
    assert!(!made.compared);
}

#[test]
fn one_projects_record_does_not_compare_another() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    settled_rows(&data, "octo/old", MIN_SETTLED, true);
    observe(&data, "octo/new", 1, "h", &said(true), 100 + 8 * DAY).unwrap();
    assert!(
        report(&data, Some("octo/old"), 100 + 8 * DAY)
            .unwrap()
            .compared
    );
    assert!(
        !report(&data, Some("octo/new"), 100 + 8 * DAY)
            .unwrap()
            .compared
    );
}

#[test]
fn evidence_with_no_record_is_named_as_missing_no_record() {
    let facts = Facts {
        ci_green: true,
        ci_main: Some("a".into()),
        main: Some("a".into()),
        ..Facts::default()
    };
    let because = would_merge(Tier::T1, false, &facts).tiered.because;
    assert!(!because.is_empty());
    assert!(because
        .iter()
        .all(|line| line.ends_with("missing: no record")));
    assert!(because.iter().all(|line| !line.starts_with("CI")));
}

#[test]
fn under_a_week_is_not_compared() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "octo/hello", 1, "h", &said(true), 100).unwrap();
    settle(&data, "octo/hello", 1, "h", End::Merged, 150).unwrap();
    let made = report(&data, None, 100 + 6 * DAY).unwrap();
    assert!(!made.compared);
    let none = report(&data, Some("octo/other"), 100 + 30 * DAY).unwrap();
    assert!(!none.compared && none.since.is_none());
}

fn sourced() -> Sources {
    Sources {
        floor_t2: true,
        tests_t2: true,
        verified_issue: true,
        beta_first: true,
        caps: true,
    }
}

#[test]
fn the_merge_switch_names_each_condition_whose_source_is_missing() {
    assert_eq!(merge_missing(true, true, &sourced()), Vec::new());
    assert_eq!(
        merge_missing(true, true, &Sources::default()),
        vec![
            Need::FloorT2,
            Need::TestsT2,
            Need::VerifiedIssue,
            Need::BetaFirst,
            Need::Caps,
        ]
    );
    let some = Sources {
        caps: false,
        beta_first: false,
        ..sourced()
    };
    assert_eq!(
        merge_missing(true, true, &some),
        vec![Need::BetaFirst, Need::Caps]
    );
    assert!(merge_missing(false, true, &sourced()).contains(&Need::GatePinned));
    assert!(merge_missing(true, false, &sourced()).contains(&Need::ShadowCompared));
    assert!(Need::ALL.iter().all(|need| !need.title().is_empty()));
}

fn ended(data: &std::path::Path, pull: u64, judgement: &Judgement, end: End) {
    observe(data, "octo/hello", pull, "h", judgement, 100).unwrap();
    settle(data, "octo/hello", pull, "h", end, 150).unwrap();
}

#[test]
fn agreement_is_counted_for_each_level() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    let t2 = judged(waits(), yes());
    let t2_missing = judged(
        Judged {
            because: vec!["wait".into(), "x".into()],
            ..waits()
        },
        no(),
    );
    for (pull, judgement, end) in [
        (1, &both(waits()), End::Merged),
        (2, &both(waits()), End::Closed),
        (3, &both(yes()), End::Merged),
        (4, &both(yes()), End::Closed),
        (5, &both(no()), End::Merged),
        (6, &both(no()), End::Closed),
        (7, &t2, End::Merged),
        (8, &t2_missing, End::Merged),
    ] {
        ended(&data, pull, judgement, end);
    }
    observe(&data, "octo/hello", 9, "h", &both(yes()), 100).unwrap();
    let made = report(&data, None, 200).unwrap();
    let numbers = |rows: &[super::shadow::Entry]| rows.iter().map(|e| e.pull).collect::<Vec<_>>();
    assert_eq!(numbers(&made.disagreements), vec![4, 5]);
    assert_eq!(numbers(&made.full.disagreements), vec![4, 5, 8]);
    assert_eq!((made.counts.agree, made.counts.disagree), (6, 2));
    assert_eq!((made.full.counts.agree, made.full.counts.disagree), (5, 3));
    assert_eq!((made.counts.open, made.full.counts.open), (1, 1));
}

#[test]
fn seven_different_days_complete_the_comparison() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    for n in 1..=MIN_SETTLED {
        ended(&data, n, &said(true), End::Merged);
    }
    for day in 0..3 {
        passed(&data, "octo/hello", 100 + day * DAY).unwrap();
        passed(&data, "Octo/Hello", 200 + day * DAY).unwrap();
    }
    let made = report(&data, Some("octo/hello"), 100 + 7 * DAY).unwrap();
    assert_eq!((made.days, made.passes), (7, 3));
    assert_eq!(made.last_complete, Some(200 + 2 * DAY));
    assert!(!made.compared && !made.full.compared);
    for day in 3..MIN_DAYS {
        passed(&data, "octo/hello", 100 + day * DAY).unwrap();
    }
    let made = report(&data, Some("octo/hello"), 100 + 7 * DAY).unwrap();
    assert_eq!(made.passes, MIN_DAYS);
    assert!(made.compared && made.full.compared);
    assert!(made.compared_at(Level::Ask) && made.compared_at(Level::Full));
}

#[test]
fn each_level_is_compared_by_what_would_merge_at_it() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    for n in 1..=MIN_SETTLED {
        ended(&data, n, &judged(waits(), yes()), End::Merged);
    }
    a_week(&data, "octo/hello");
    let made = report(&data, Some("octo/hello"), 100 + 7 * DAY).unwrap();
    assert!(!made.compared_at(Level::Tiered));
    assert!(!made.compared_at(Level::Ask));
    assert!(made.compared_at(Level::Full));
}

#[test]
fn only_the_last_days_of_passes_are_kept() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    for day in 0..KEPT_PASS_DAYS as u64 + 5 {
        passed(&data, "octo/hello", day * DAY).unwrap();
    }
    let made = report(&data, None, 100 * DAY).unwrap();
    assert_eq!(made.passes, KEPT_PASS_DAYS as u64);
}

#[test]
fn a_record_another_judge_made_starts_the_week_again() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    ended(&data, 1, &said(true), End::Merged);
    a_week(&data, "octo/hello");
    notchling_engine::store::update_doc(&data, DOC, |old| {
        let now = format!("\"judge\":{JUDGE}");
        let other = format!("\"judge\":{}", JUDGE + 1);
        Ok(old.map(|text| text.replace(&now, &other)))
    })
    .unwrap();
    let made = report(&data, None, 100 + 8 * DAY).unwrap();
    assert_eq!((made.counts.seen, made.passes), (0, 0));
    assert!(made.since.is_none() && made.last_complete.is_none());
    passed(&data, "octo/hello", 100).unwrap();
    assert_eq!(report(&data, None, 100).unwrap().passes, 1);
}

#[test]
fn a_record_made_before_these_evidence_rules_is_not_counted() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    ended(&data, 1, &said(true), End::Merged);
    a_week(&data, "octo/hello");
    notchling_engine::store::update_doc(&data, DOC, |old| {
        let now = format!("\"judge\":{JUDGE}");
        Ok(old.map(|text| text.replace(&now, "\"judge\":3")))
    })
    .unwrap();
    let made = report(&data, None, 100 + 8 * DAY).unwrap();
    assert_eq!((made.counts.seen, made.passes), (0, 0));
}

#[test]
fn an_entry_says_who_reviewed_who_wrote_and_why_it_does_not_count() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    let mut facts = full();
    let counted = would_merge(Tier::T1, false, &facts);
    assert_eq!(counted.review.reviewer.as_deref(), Some("two"));
    assert_eq!(counted.review.author.as_deref(), Some("one"));
    assert_eq!(counted.review.why, None);
    facts.author_model = Some("two".into());
    let same = would_merge(Tier::T1, false, &facts);
    observe(&data, "octo/hello", 1, "h", &same, 100).unwrap();
    let kept = entries(&data, None).unwrap().remove(0);
    assert_eq!(kept.review, same.review);
    assert_eq!(
        kept.review.why.as_deref(),
        Some(notchling_locale::delivery::review_gap_same())
    );
}
