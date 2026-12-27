use super::*;

const AUTO_MERGE_OFF: &str = "Pull request Auto merge is not allowed for this repository";

fn list(r: &Rig, names: &[&str]) {
    *lock(&r.forge.listed) = names.iter().map(|n| n.to_string()).collect();
}

fn body(runs: &[(&str, &str)]) -> String {
    let rows: Vec<Value> = runs
        .iter()
        .enumerate()
        .map(|(at, (name, end))| match *end {
            "running" => json!({"id": at + 1, "name": name, "status": "in_progress"}),
            end => {
                json!({"id": at + 1, "name": name, "status": "completed", "conclusion": end})
            }
        })
        .collect();
    json!({"total_count": rows.len(), "check_runs": rows}).to_string()
}

fn open_cards(r: &Rig) -> Vec<Item> {
    r.items()
        .into_iter()
        .filter(|item| item.state == State::Open)
        .collect()
}

#[test]
fn a_new_head_after_the_approval_gets_its_own_card() {
    let r = rig("merge-new-head");
    r.forge.put(pull(7, APP, false), green());
    r.looks();
    let first = r.card_of(7).id;
    r.inbox.ops.decide(&first, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    r.looks();
    assert!(open_cards(&r).is_empty(), "the approved head stays quiet");
    lock(&r.forge.pulls)[0].head_sha = sha(99);
    r.forge.recheck(99, green());
    r.looks();
    let open = open_cards(&r);
    assert_eq!(open.len(), 1);
    assert!(open[0].id.ends_with(&sha(99)) && open[0].needs_user());
}

#[test]
fn a_failed_merge_asks_again_on_the_same_card_until_it_works() {
    let r = rig("merge-asks-again");
    let failed = ForgeError::invalid("timed out");
    r.writes.fail("merge_pull_auto", "7", failed);
    r.forge.put(pull(7, APP, false), green());
    r.looks();
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    let back = r.card_of(7);
    assert_eq!(back.id, card.id);
    assert_eq!(back.state, State::Open);
    assert!(back.needs_user() && !back.seen);
    let said = back.outcome.clone().unwrap();
    assert_eq!(said.state, OutcomeState::Failed);
    assert!(said.reason.unwrap().contains("timed out"));
    r.looks();
    assert_eq!(r.card_of(7), back, "a later look keeps the reason");
    let again = r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    assert!(again.answered);
    r.run_jobs();
    assert_eq!(r.gh_calls().len(), 4);
    r.forge.recheck(7, running());
    r.cards.refresh();
    assert!(r.items().is_empty());
    r.forge.recheck(7, green());
    r.looks();
    let said = r.card_of(7).outcome.and_then(|outcome| outcome.reason);
    assert!(said.is_some_and(|why| why.contains("timed out")));
}

#[test]
fn a_check_that_still_runs_holds_the_card_whether_it_is_listed_or_not() {
    let r = rig("merge-unlisted-runs");
    list(&r, &["unit"]);
    r.forge.put(
        pull(7, APP, false),
        reported(&[("unit", Passed), ("optional", Pending)]),
    );
    r.looks();
    assert!(r.items().is_empty());
    r.later(TEN_MINUTES);
    r.looks();
    assert!(r.items().is_empty());
    r.forge
        .recheck(7, reported(&[("unit", Passed), ("optional", Passed)]));
    r.looks();
    assert!(r.card_of(7).detail.contains("Checks passing"));
}

const RULES: &str = r#"[{"type": "deletion"}, {"type": "required_status_checks", "parameters": {
    "required_status_checks": [{"context": "unit", "integration_id": 15368},
                               {"context": "deny", "integration_id": 15368}]}}]"#;

#[test]
fn a_red_check_github_requires_hides_the_card_though_the_project_does_not_list_it() {
    let checks = body(&[("unit", "success"), ("deny", "failure")]);
    let (r, cards) = on_github(r#"["unit"]"#, &[&checks], "merge-github-requires", |fake| {
        fake.ok("repos/acme/app/rules/branches/main", RULES, None);
        fake.ok(
            "repos/acme/app/branches/main",
            r#"{"protected": true}"#,
            None,
        );
    });
    r.looks_at(&cards);
    assert!(r.items().is_empty());
}

#[test]
fn a_red_check_the_older_branch_protection_requires_hides_the_card() {
    let checks = body(&[("unit", "success"), ("deny", "failure")]);
    let (r, cards) = on_github(r#"["unit"]"#, &[&checks], "merge-protection", |fake| {
        fake.ok("repos/acme/app/rules/branches/main", "[]", None);
        fake.ok(
            "repos/acme/app/branches/main",
            r#"{"protected": true, "protection": {"enabled": true, "required_status_checks":
                {"enforcement_level": "everyone", "contexts": ["deny"]}}}"#,
            None,
        );
    });
    r.looks_at(&cards);
    assert!(r.items().is_empty());
}

#[test]
fn a_red_check_hides_the_card_when_github_does_not_say_what_it_requires() {
    let checks = body(&[("unit", "success"), ("optional", "failure")]);
    let (r, cards) = on_github(r#"["unit"]"#, &[&checks], "merge-rules-hidden", |fake| {
        fake.status("repos/acme/app/rules/branches/main", 403, &[]);
        fake.ok(
            "repos/acme/app/branches/main",
            r#"{"protected": false}"#,
            None,
        );
    });
    r.looks_at(&cards);
    assert!(r.items().is_empty());
}

#[test]
fn the_ten_minutes_count_from_the_last_change_in_the_runs() {
    let r = rig("merge-quiet-from-change");
    list(&r, &["unit", "all"]);
    let matrix = |state| reported(&[("unit", Passed), ("matrix", state)]);
    r.forge.put(pull(7, APP, false), matrix(Pending));
    r.looks();
    r.later(2 * TEN_MINUTES);
    r.looks();
    r.forge.recheck(7, matrix(Passed));
    r.looks();
    assert!(r.items().is_empty(), "the matrix only just ended");
    r.later(TEN_MINUTES);
    r.cards.refresh();
    assert!(r.items().is_empty(), "a first card takes two looks");
    r.later(SECOND_LOOK_MS);
    r.cards.refresh();
    assert!(r.card_of(7).detail.contains("Not every check reported"));
    let all = reported(&[("unit", Passed), ("matrix", Passed), ("all", Passed)]);
    r.forge.recheck(7, all);
    r.cards.refresh();
    let after_one = r.card_of(7).detail;
    assert!(after_one.contains("Not every check reported"));
    r.later(SECOND_LOOK_MS);
    r.cards.refresh();
    assert!(r.card_of(7).detail.contains("Checks passing"));
}

#[test]
fn a_plain_merge_without_passing_checks_needs_the_card_that_says_so() {
    let r = rig("merge-plain-untested");
    for number in ["7", "8"] {
        let off = ForgeError::invalid(AUTO_MERGE_OFF);
        r.writes.fail("merge_pull_auto", number, off);
    }
    list(&r, &["unit"]);
    r.forge.put(pull(7, APP, false), CheckSummary::default());
    r.forge
        .put(pull(8, APP, false), reported(&[("unit", Passed)]));
    r.looks();
    r.later(TEN_MINUTES);
    r.looks();
    assert!(r.card_of(7).detail.contains("No checks reported"));
    assert!(r.card_of(8).detail.contains("Checks passing"));
    for number in [7, 8] {
        let id = r.card_of(number).id;
        r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    }
    r.forge.recheck(8, CheckSummary::default());
    r.later(TEN_MINUTES);
    r.run_jobs();
    assert!(r.gh_calls().contains(&merge(7, false)));
    assert!(!r.gh_calls().contains(&merge(8, false)));
}

#[test]
fn a_list_that_cannot_be_read_leaves_the_card_and_refuses_a_plain_merge() {
    let r = rig("merge-list-unreadable");
    let off = ForgeError::invalid(AUTO_MERGE_OFF);
    r.writes.fail("merge_pull_auto", "7", off);
    list(&r, &["unit"]);
    let seen = reported(&[("unit", Passed), ("optional", Failed)]);
    r.forge.put(pull(7, APP, false), seen);
    r.looks();
    let card = r.card_of(7);
    r.forge.list_unreadable.store(true, Ordering::SeqCst);
    r.forge
        .put(pull(8, APP, false), reported(&[("other", Passed)]));
    r.looks();
    assert_eq!(r.items(), vec![card.clone()]);
    r.forge.recheck(7, reported(&[("other", Passed)]));
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(r.gh_calls(), vec![approve(7), merge(7, true)]);
}

#[test]
fn a_required_status_that_waits_for_the_user_is_named_on_the_card() {
    let r = rig("merge-status-waits");
    list(&r, &["unit"]);
    *lock(&r.forge.enforced) = vec!["unit".into(), "maintainer".into()];
    *lock(&r.forge.statuses) = vec![("maintainer".into(), Failed)];
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.looks();
    let card = r.card_of(7);
    assert!(
        card.detail.contains("Not passed yet: maintainer"),
        "{}",
        card.detail
    );
    assert_eq!(card.open.unwrap()["pr"]["checks"], "partial");
    *lock(&r.forge.statuses) = vec![("maintainer".into(), Passed)];
    r.looks();
    let passing = r.card_of(7);
    assert!(passing.detail.contains("Checks passing"));
    *lock(&r.forge.statuses_fail) = Some(Error::Timeout);
    r.looks();
    assert_eq!(r.items(), vec![passing], "one failed read changes nothing");
}

#[test]
fn a_check_github_requires_that_never_reports_is_said_after_ten_minutes() {
    let r = rig("merge-github-silent");
    list(&r, &["unit"]);
    *lock(&r.forge.enforced) = vec!["deny".into()];
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.looks();
    assert!(r.items().is_empty());
    r.later(TEN_MINUTES);
    r.looks();
    assert!(r.card_of(7).detail.contains("Not every check reported"));
}

#[test]
fn github_not_answering_once_leaves_the_card_and_a_refusal_hides_a_red_one() {
    let r = rig("merge-rules-fail");
    list(&r, &["unit"]);
    r.forge.put(
        pull(7, APP, false),
        reported(&[("unit", Passed), ("optional", Failed)]),
    );
    r.looks();
    let card = r.card_of(7);
    *lock(&r.forge.enforced_fails) = Some(Error::Timeout);
    r.looks();
    assert_eq!(r.items(), vec![card]);
    *lock(&r.forge.enforced_fails) = Some(Error::Forbidden);
    r.cards.refresh();
    assert!(r.items().is_empty());
}

#[test]
fn a_cut_list_of_runs_never_says_the_checks_passed() {
    let r = rig("merge-cut-list");
    let cut = CheckSummary {
        truncated: true,
        ..green()
    };
    r.forge.put(pull(7, APP, false), cut);
    r.looks();
    assert!(r.items().is_empty());
    r.later(TEN_MINUTES);
    r.looks();
    let card = r.card_of(7).detail;
    assert!(card.contains("Can't tell if every check passed"), "{card}");
}

const MINUTE: i64 = SECOND_LOOK_MS;
const HOUR: i64 = 60 * MINUTE;

fn minute(r: &Rig, cards: &MergeCards) {
    r.later(MINUTE);
    cards.refresh();
}

fn status_route() -> String {
    format!("repos/acme/app/commits/{}/status", sha(7))
}

fn nothing_says_passing(r: &Rig) {
    let details: Vec<String> = r.items().into_iter().map(|i| i.detail).collect();
    assert!(
        !details.iter().any(|d| d.contains("Checks passing")),
        "{details:?}"
    );
}

#[test]
fn a_rule_without_names_does_not_hide_the_names_next_to_it() {
    let rules = r#"[{"type": "code_scanning", "parameters": {"code_scanning_tools": []}},
        {"type": "required_status_checks", "parameters": {
            "required_status_checks": [{"context": "ci"}]}}]"#;
    let (r, cards) = on_github(
        "[]",
        &[&body(&[("CodeQL", "success")])],
        "merge-nameless",
        |fake| {
            fake.ok("repos/acme/app/rules/branches/main", rules, None);
            fake.ok(
                "repos/acme/app/branches/main",
                r#"{"protected": false}"#,
                None,
            );
            fake.ok(
                &status_route(),
                r#"{"statuses": [{"context": "ci", "state": "pending"}]}"#,
                None,
            );
        },
    );
    cards.refresh();
    minute(&r, &cards);
    r.later(TEN_MINUTES);
    minute(&r, &cards);
    minute(&r, &cards);
    assert!(r.items().is_empty(), "{:?}", r.items());
    r.later(HOUR);
    minute(&r, &cards);
    minute(&r, &cards);
    let card = r.card_of(7);
    assert!(
        card.detail.contains("Not passed yet: ci"),
        "{}",
        card.detail
    );
}

#[test]
fn rules_github_refuses_to_show_do_not_hide_the_older_protection() {
    let (r, cards) = on_github(
        "[]",
        &[&body(&[("unit", "success")])],
        "merge-refused",
        |fake| {
            fake.status("repos/acme/app/rules/branches/main", 403, &[]);
            fake.ok(
                "repos/acme/app/branches/main",
                r#"{"protected": true, "protection": {"required_status_checks":
                {"contexts": ["ci"]}}}"#,
                None,
            );
            fake.ok(
                &status_route(),
                r#"{"statuses": [{"context": "ci", "state": "failure"}]}"#,
                None,
            );
        },
    );
    cards.refresh();
    minute(&r, &cards);
    nothing_says_passing(&r);
    r.later(TEN_MINUTES);
    minute(&r, &cards);
    minute(&r, &cards);
    let card = r.card_of(7);
    assert!(
        card.detail.contains("Not passed yet: ci"),
        "{}",
        card.detail
    );
}

#[test]
fn a_required_status_that_still_runs_holds_the_card_for_an_hour_and_is_named_then() {
    let r = rig("merge-status-runs");
    list(&r, &["unit", "jenkins"]);
    *lock(&r.forge.statuses) = vec![("jenkins".into(), Pending)];
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.cards.refresh();
    for _ in 0..25 {
        minute(&r, &r.cards);
        assert!(r.items().is_empty(), "{:?}", r.items());
    }
    r.later(HOUR);
    minute(&r, &r.cards);
    minute(&r, &r.cards);
    let card = r.card_of(7);
    assert!(card.detail.contains("Not passed yet: jenkins"));
    assert_ne!(card.open.unwrap()["pr"]["checks"], "passing");
}

#[test]
fn a_plain_merge_is_refused_while_a_required_status_still_runs() {
    let r = rig("merge-plain-status-runs");
    let off = ForgeError::invalid(AUTO_MERGE_OFF);
    r.writes.fail("merge_pull_auto", "7", off);
    list(&r, &["unit", "jenkins"]);
    *lock(&r.forge.statuses) = vec![("jenkins".into(), Pending)];
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.cards.refresh();
    r.later(HOUR);
    minute(&r, &r.cards);
    minute(&r, &r.cards);
    let id = r.card_of(7).id;
    r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(r.gh_calls(), vec![approve(7), merge(7, true)]);
    assert!(r.card_of(7).needs_user());
}

#[test]
fn a_failed_merge_stays_counted_while_its_last_check_turns_green() {
    let r = rig("merge-failed-then-green");
    let failed = ForgeError::invalid("timed out");
    r.writes.fail("merge_pull_auto", "7", failed);
    list(&r, &["unit", "maintainer"]);
    *lock(&r.forge.statuses) = vec![("maintainer".into(), Failed)];
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.cards.refresh();
    minute(&r, &r.cards);
    let card = r.card_of(7);
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    *lock(&r.forge.statuses) = vec![("maintainer".into(), Passed)];
    for words in ["Not passed yet: maintainer", "Checks passing"] {
        minute(&r, &r.cards);
        let now = r.items().pop().expect("the card stays");
        assert_eq!(now.id, card.id);
        assert!(now.detail.contains(words), "{}", now.detail);
        assert!(now.needs_user());
        assert_eq!(now.outcome.unwrap().state, OutcomeState::Failed);
    }
}

#[test]
fn a_failed_merge_keeps_its_reason_through_a_check_the_approval_started() {
    let r = rig("merge-failed-rerun");
    let failed = ForgeError::invalid("timed out");
    r.writes.fail("merge_pull_auto", "7", failed);
    r.forge.put(pull(7, APP, false), green());
    r.cards.refresh();
    minute(&r, &r.cards);
    let id = r.card_of(7).id;
    r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    r.forge.recheck(7, running());
    minute(&r, &r.cards);
    r.forge.recheck(7, green());
    minute(&r, &r.cards);
    let back = r.card_of(7);
    assert!(back.needs_user());
    let said = back.outcome.and_then(|o| o.reason).unwrap_or_default();
    assert!(said.contains("timed out"), "{said}");
}

#[test]
fn an_optional_check_that_never_ends_is_named_after_an_hour() {
    let r = rig("merge-optional-waits");
    list(&r, &["unit"]);
    r.forge.put(
        pull(7, APP, false),
        reported(&[("unit", Passed), ("deploy", Pending)]),
    );
    r.cards.refresh();
    r.later(HOUR - 5 * MINUTE);
    minute(&r, &r.cards);
    minute(&r, &r.cards);
    assert!(r.items().is_empty());
    r.later(5 * MINUTE);
    minute(&r, &r.cards);
    minute(&r, &r.cards);
    let card = r.card_of(7);
    assert!(
        card.detail.contains("Not passed yet: deploy"),
        "{}",
        card.detail
    );
    assert_ne!(card.open.unwrap()["pr"]["checks"], "passing");
}

#[test]
fn a_delivery_file_that_does_not_parse_never_says_the_checks_passed() {
    let runs = body(&[("unit", "success")]);
    let (r, cards) = on_github("[", &[&runs], "merge-broken-file", no_rules);
    cards.refresh();
    minute(&r, &cards);
    nothing_says_passing(&r);
    r.later(TEN_MINUTES);
    minute(&r, &cards);
    minute(&r, &cards);
    nothing_says_passing(&r);
    assert!(r.card_of(7).needs_user(), "it still asks the user");
}

#[test]
fn a_card_that_names_a_running_check_stays_while_nothing_new_runs() {
    let r = rig("merge-named-stays");
    let failed = ForgeError::invalid("timed out");
    r.writes.fail("merge_pull_auto", "7", failed);
    list(&r, &["unit"]);
    let with = |review| {
        reported(&[
            ("unit", Passed),
            ("deploy", Pending),
            ("review signal", review),
        ])
    };
    r.forge.put(pull(7, APP, false), with(Passed));
    r.cards.refresh();
    r.later(HOUR);
    r.looks();
    let id = r.card_of(7).id;
    r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    r.forge.recheck(7, with(Pending));
    minute(&r, &r.cards);
    assert!(r.items().is_empty(), "a new check runs");
    r.forge.recheck(7, with(Passed));
    r.looks();
    let back = r.card_of(7);
    assert!(back.detail.contains("Not passed yet: deploy"));
    assert_eq!(back.outcome.unwrap().state, OutcomeState::Failed);
    r.forge
        .recheck(7, reported(&[("unit", Passed), ("deploy", Pending)]));
    minute(&r, &r.cards);
    assert_eq!(r.card_of(7).id, id, "the runs changed, nothing new runs");
}

#[test]
fn a_card_that_did_not_say_passing_stays_after_a_restart() {
    let r = rig("merge-restart-late");
    list(&r, &["unit"]);
    let deploys = reported(&[("unit", Passed), ("deploy", Pending)]);
    r.forge.put(pull(7, APP, false), deploys);
    r.cards.refresh();
    r.later(HOUR);
    r.looks();
    let before = r.card_of(7);
    let clock = r.clock.clone();
    let again = MergeCards::new(
        r.ops.store.clone(),
        r.inbox.ops.clone(),
        r.forge.clone(),
        r.writes.clone(),
        Arc::new(|job: Job| job()),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    again.refresh();
    let after = r.card_of(7);
    assert_eq!((after.id, after.detail), (before.id, before.detail));
}

#[test]
fn statuses_github_refuses_to_show_are_said_and_refuse_a_plain_merge() {
    let r = rig("merge-statuses-refused");
    let off = ForgeError::invalid(AUTO_MERGE_OFF);
    r.writes.fail("merge_pull_auto", "7", off);
    list(&r, &["unit", "jenkins"]);
    *lock(&r.forge.statuses_fail) = Some(Error::Forbidden);
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.cards.refresh();
    r.later(TEN_MINUTES);
    r.looks();
    let card = r.card_of(7);
    assert!(card.detail.contains("Can't tell if every check passed"));
    r.inbox.ops.decide(&card.id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    assert_eq!(r.gh_calls(), vec![approve(7), merge(7, true)]);
}

#[test]
fn an_optional_check_the_approval_started_does_not_stop_a_plain_merge() {
    let r = rig("merge-plain-optional");
    let off = ForgeError::invalid(AUTO_MERGE_OFF);
    r.writes.fail("merge_pull_auto", "7", off);
    list(&r, &["unit"]);
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.looks();
    let id = r.card_of(7).id;
    r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    let started = reported(&[("unit", Passed), ("review signal", Pending)]);
    r.forge.recheck(7, started);
    r.run_jobs();
    assert!(r.gh_calls().contains(&merge(7, false)));
}

#[test]
fn a_second_look_counts_only_a_minute_after_the_first() {
    let r = rig("merge-quick-looks");
    r.forge.put(pull(7, APP, false), green());
    r.cards.refresh();
    r.cards.refresh();
    r.later(MINUTE / 2);
    r.cards.refresh();
    assert!(r.items().is_empty());
    r.later(MINUTE / 2);
    r.cards.refresh();
    assert!(r.card_of(7).detail.contains("Checks passing"));
}

fn approve_card(r: &Rig, number: u64) -> String {
    let id = r.card_of(number).id;
    r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    r.run_jobs();
    id
}

fn restarted(r: &Rig) -> Arc<MergeCards> {
    let clock = r.clock.clone();
    MergeCards::new(
        r.ops.store.clone(),
        r.inbox.ops.clone(),
        r.forge.clone(),
        r.writes.clone(),
        Arc::new(|job: Job| job()),
        Arc::new(move || clock.fetch_add(1, Ordering::SeqCst)),
    )
}

fn statuses(r: &Rig, reported: &[(&str, RunState)]) {
    *lock(&r.forge.statuses) = reported
        .iter()
        .map(|(name, state)| (name.to_string(), *state))
        .collect();
}

#[test]
fn with_nothing_required_a_red_status_hides_the_card_and_a_running_one_holds_it() {
    let r = rig("merge-status-unrequired");
    statuses(&r, &[("vercel", Failed)]);
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.looks();
    r.later(TEN_MINUTES);
    r.looks();
    assert!(r.items().is_empty(), "{:?}", r.items());
    let refused = Err(Refusal::Failing(vec!["vercel".into()]));
    assert_eq!(r.cards.ready(None, 7), refused);
    statuses(&r, &[("vercel", Pending)]);
    r.looks();
    assert!(r.items().is_empty(), "it holds like a run");
    r.later(HOUR);
    r.looks();
    let card = r.card_of(7).detail;
    assert!(card.contains("Not passed yet: vercel"), "{card}");
}

#[test]
fn with_nothing_required_statuses_alone_count_as_reports() {
    let r = rig("merge-status-only");
    statuses(&r, &[("jenkins", Passed)]);
    r.forge.put(pull(7, APP, false), CheckSummary::default());
    r.looks();
    let card = r.card_of(7).detail;
    assert!(card.contains("Checks passing"), "{card}");
}

#[test]
fn a_required_name_with_a_run_and_a_status_needs_both() {
    let r = rig("merge-same-name");
    list(&r, &["ci"]);
    statuses(&r, &[("ci", Failed)]);
    r.forge
        .put(pull(7, APP, false), reported(&[("ci", Passed)]));
    r.looks();
    let card = r.card_of(7).detail;
    assert!(card.contains("Not passed yet: ci ·"), "{card}");
}

fn e2e(state: RunState) -> CheckSummary {
    reported(&[("unit", Passed), ("e2e", state)])
}

fn waiting_on_e2e(tag: &str) -> (Rig, String) {
    let r = rig(tag);
    list(&r, &["unit", "e2e"]);
    r.forge.put(pull(7, APP, false), e2e(Pending));
    r.cards.refresh();
    r.later(HOUR);
    r.looks();
    let id = approve_card(&r, 7);
    r.looks();
    assert!(open_cards(&r).is_empty(), "the approved head stays quiet");
    (r, id)
}

#[test]
fn an_approved_pull_whose_check_then_fails_comes_back_once_and_names_it() {
    let (r, id) = waiting_on_e2e("merge-red-after");
    r.forge.recheck(7, e2e(Failed));
    r.looks();
    let back = r.card_of(7);
    assert_eq!((back.id.as_str(), back.state), (id.as_str(), State::Open));
    assert!(back.needs_user() && !back.seen);
    assert!(
        back.detail.contains("Failed after you approved: e2e"),
        "{}",
        back.detail
    );
    assert!(back.title.starts_with("Check failed: #7"), "{}", back.title);
    assert_eq!(actions(&back), vec![ActionId::Open, ActionId::Done]);
    assert_eq!(back.open.as_ref().unwrap()["pr"]["checks"], "failing");
    r.looks();
    assert_eq!(r.card_of(7), back);
    let done = r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    assert!(done.answered && lock(&r.jobs).is_empty());
    for state in [Passed, Failed] {
        r.forge.recheck(7, e2e(state));
        r.looks();
        assert!(open_cards(&r).is_empty(), "once per commit");
    }
    r.looks_at(&restarted(&r));
    assert!(open_cards(&r).is_empty(), "once per commit after a restart");
    assert_eq!(r.gh_calls().len(), 2);
}

#[test]
fn an_approval_is_still_watched_after_a_restart_and_its_card_goes_with_the_pull() {
    let (r, _) = waiting_on_e2e("merge-red-restart");
    let again = restarted(&r);
    r.forge.recheck(7, e2e(Failed));
    r.looks_at(&again);
    let back = r.card_of(7);
    assert!(back.detail.contains("Failed after you approved: e2e"));
    let third = restarted(&r);
    r.looks_at(&third);
    assert_eq!(r.card_of(7).detail, back.detail);
    lock(&r.forge.pulls).clear();
    third.refresh();
    assert!(open_cards(&r).is_empty());
}

#[test]
fn a_new_head_takes_the_failed_card_of_the_old_one_away() {
    let (r, _) = waiting_on_e2e("merge-red-new-head");
    r.forge.recheck(7, e2e(Failed));
    r.looks();
    assert_eq!(open_cards(&r).len(), 1);
    lock(&r.forge.pulls)[0].head_sha = sha(99);
    r.forge.recheck(99, e2e(Passed));
    r.looks();
    let open = open_cards(&r);
    assert_eq!(open.len(), 1);
    assert!(open[0].id.ends_with(&sha(99)));
    assert!(open[0].detail.contains("Checks passing"));
}

#[test]
fn a_status_red_at_the_approval_brings_the_card_back_only_once_it_goes_red_again() {
    let r = rig("merge-red-before");
    list(&r, &["unit", "gate"]);
    statuses(&r, &[("gate", Failed)]);
    r.forge
        .put(pull(7, APP, false), reported(&[("unit", Passed)]));
    r.looks();
    approve_card(&r, 7);
    r.looks();
    assert!(open_cards(&r).is_empty(), "the user saw it was red");
    statuses(&r, &[("gate", Pending)]);
    r.looks();
    statuses(&r, &[("gate", Failed)]);
    r.looks();
    let back = r.card_of(7).detail;
    assert!(back.contains("Failed after you approved: gate"), "{back}");
}

#[test]
fn a_merge_refused_for_a_new_commit_brings_the_card_back_for_that_commit() {
    let r = rig("merge-head-moved");
    let moved = ForgeError::invalid("GraphQL: Head branch was modified.");
    r.writes.fail("merge_pull_auto", "7", moved);
    r.forge.put(pull(7, APP, false), green());
    r.looks();
    let id = r.card_of(7).id;
    r.inbox.ops.decide(&id, ActionId::Done, "mac").unwrap();
    lock(&r.forge.pulls)[0].head_sha = sha(99);
    r.forge.recheck(99, green());
    r.run_jobs();
    assert!(open_cards(&r).is_empty(), "not asked about the old commit");
    r.looks();
    let open = open_cards(&r);
    assert_eq!(open.len(), 1);
    assert!(open[0].id.ends_with(&sha(99)) && open[0].needs_user());
    let why = open[0].outcome.clone().and_then(|outcome| outcome.reason);
    assert!(why.is_some_and(|why| why.contains("Head branch was modified")));
}
