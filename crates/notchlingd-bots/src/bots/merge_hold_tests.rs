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
    assert_eq!(r.card_of(7).outcome, None, "new checks, no old reason");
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
    cards.refresh();
    cards.refresh();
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
    cards.refresh();
    cards.refresh();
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
    cards.refresh();
    cards.refresh();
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
    r.cards.refresh();
    assert!(r.card_of(7).detail.contains("Not every check reported"));
    let all = reported(&[("unit", Passed), ("matrix", Passed), ("all", Passed)]);
    r.forge.recheck(7, all);
    r.cards.refresh();
    let after_one: Vec<String> = r.items().into_iter().map(|i| i.detail).collect();
    assert!(
        !after_one
            .iter()
            .any(|detail| detail.contains("Checks passing")),
        "{after_one:?}"
    );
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
    r.forge.statuses_fail.store(true, Ordering::SeqCst);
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
    assert!(r.card_of(7).detail.contains("Not every check reported"));
}
