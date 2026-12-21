use super::*;
use crate::github::write_fake::{FakeWrite, FAKE_JWT};
use std::time::Duration;
use zeroize::Zeroizing;

const NOW: i64 = 1_800_000_000_000;

fn status(open: bool, name: Option<&str>, category: Option<&str>) -> IssueStatus {
    IssueStatus {
        id: "I_1".into(),
        open,
        name: name.map(String::from),
        category: category.map(String::from),
        statuses: vec![
            PlanningStatus {
                id: "S_todo".into(),
                name: "Todo".into(),
                category: "planned".into(),
            },
            PlanningStatus {
                id: "S_prog".into(),
                name: "In progress".into(),
                category: "in_progress".into(),
            },
            PlanningStatus {
                id: "S_review".into(),
                name: "In review".into(),
                category: "in_progress".into(),
            },
        ],
    }
}

struct Rig {
    store: BotStore,
    write: Arc<FakeWrite>,
    app: AppClient,
    repo: Repo,
}

impl Rig {
    fn new() -> Rig {
        let write = Arc::new(FakeWrite::new("octo/hello"));
        Rig {
            store: BotStore::in_memory_for_tests(),
            app: AppClient::new(write.clone()),
            write,
            repo: Repo::parse("octo/hello").unwrap(),
        }
    }

    fn token(&self) -> Arc<Token> {
        self.app
            .token::<Failure>(
                &self.repo,
                Duration::ZERO,
                || Ok(Zeroizing::new(FAKE_JWT.to_string())),
                || Ok(()),
            )
            .unwrap()
    }

    fn run(&self, number: u64, to: &PlanningStatus, now: i64) -> Result<Moved, Failure> {
        let token = self.token();
        StatusMove {
            store: &self.store,
            app: &self.app,
            token: &token,
            organization: "o",
            project: "p",
            repo: &self.repo,
            now,
            gate: &|| Ok(()),
        }
        .run(number, "I_1", to)
    }
}

fn target(rule: Rule) -> PlanningStatus {
    status(true, None, None)
        .statuses
        .into_iter()
        .find(|s| s.matches(rule.target()))
        .unwrap()
}

#[test]
fn only_agent_branches_with_an_issue_number_name_an_issue() {
    assert_eq!(issue_of_branch("agent/142-work-status"), Some(142));
    assert_eq!(issue_of_branch("agent/7-x-y"), Some(7));
    for no in [
        "agent/142",
        "agent/142-",
        "agent/x-142",
        "agent/0-x",
        "feature/142-x",
        "agent/12a-x",
        "agent/-x",
        "agent/99999999999-x",
    ] {
        assert_eq!(issue_of_branch(no), None, "{no}");
    }
}

#[test]
fn a_body_closes_the_issues_after_closes_fixes_and_resolves() {
    assert_eq!(closing_in_body("Closes #142"), [142]);
    assert_eq!(closing_in_body("fixes: #7\nResolves #9"), [7, 9]);
    assert_eq!(closing_in_body("Closes #3 and Closes #3"), [3]);
    for no in [
        "Part of #142",
        "Related to #142",
        "Closes 142",
        "disclosures #4",
        "Closes owner/other#5",
        "closest #6",
    ] {
        assert!(closing_in_body(no).is_empty(), "{no}");
    }
}

#[test]
fn a_branch_moves_backlog_and_todo_but_never_forward_issues_or_closed_ones() {
    let branch = Rule::Branch;
    assert!(matches!(
        plan(branch, &status(true, Some("Todo"), Some("planned"))),
        Plan::Move(to) if to.id == "S_prog"
    ));
    assert!(matches!(
        plan(branch, &status(true, Some("Backlog"), Some("backlog"))),
        Plan::Move(_)
    ));
    for (name, category) in [
        ("In progress", "in_progress"),
        ("In review", "in_progress"),
        ("Done", "done"),
        ("Duplicate", "duplicate"),
        ("Not planned", "not_planned"),
    ] {
        assert_eq!(
            plan(branch, &status(true, Some(name), Some(category))),
            Plan::Skip,
            "{name}"
        );
    }
    assert_eq!(
        plan(branch, &status(false, Some("Todo"), Some("planned"))),
        Plan::Skip
    );
}

#[test]
fn a_pull_request_moves_todo_and_in_progress_to_in_review_only() {
    let pull = Rule::Pull;
    assert!(matches!(
        plan(pull, &status(true, Some("In progress"), Some("in_progress"))),
        Plan::Move(to) if to.id == "S_review"
    ));
    assert!(matches!(
        plan(pull, &status(true, Some("Todo"), Some("planned"))),
        Plan::Move(_)
    ));
    for (name, category) in [
        ("In review", "in_progress"),
        ("Testing", "in_progress"),
        ("Duplicate", "duplicate"),
        ("Not planned", "not_planned"),
        ("Done", "done"),
    ] {
        assert_eq!(
            plan(pull, &status(true, Some(name), Some(category))),
            Plan::Skip,
            "{name}"
        );
    }
}

#[test]
fn a_board_without_the_status_is_unavailable() {
    let mut bare = status(true, Some("Todo"), Some("planned"));
    bare.statuses.retain(|s| s.name != "In progress");
    assert_eq!(plan(Rule::Branch, &bare), Plan::Unavailable);
}

#[test]
fn a_move_writes_once_and_a_replay_writes_nothing() {
    let rig = Rig::new();
    let to = target(Rule::Branch);
    let first = rig.run(142, &to, NOW).unwrap();
    assert!(first.fresh);
    assert_eq!(first.row.state, "done");
    assert_eq!(first.row.target, "In progress");
    assert_eq!(first.row.key, "work-status:octo/hello#142:in progress");
    let again = rig.run(142, &to, NOW + 1).unwrap();
    assert!(!again.fresh);
    assert_eq!(rig.write.statuses().len(), 1);
    assert_eq!(rig.write.statuses()[0]["statusId"], "S_prog");
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 1);
}

#[test]
fn the_cap_is_forty_moves_a_day_and_the_next_day_starts_again() {
    let rig = Rig::new();
    let to = target(Rule::Branch);
    for n in 1..=u64::from(CAP) {
        rig.run(n, &to, NOW).unwrap();
    }
    assert_eq!(rig.run(41, &to, NOW), Err(Failure::Refused("moves")));
    assert_eq!(rig.write.statuses().len(), 40);
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 40);
    assert!(rig.run(41, &to, NOW + DAY_MS).unwrap().fresh);
}

#[test]
fn a_failed_write_leaves_a_failed_row_and_is_tried_again_without_a_second_charge() {
    let rig = Rig::new();
    let to = target(Rule::Pull);
    rig.write.fail_next("POST", "/graphql", 500);
    assert!(rig.run(5, &to, NOW).is_err());
    let rows = rig
        .store
        .publishes(crate::bots::publish_ledger::Query {
            organization: None,
            item: None,
            project: Some("p"),
            limit: 10,
            before: None,
        })
        .unwrap();
    assert_eq!(rows[0].state, "failed");
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 0);
    assert!(rig.run(5, &to, NOW + 1).unwrap().fresh);
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 1);
}

#[test]
fn the_switch_is_off_until_it_is_turned_on_and_the_watch_state_round_trips() {
    let rig = Rig::new();
    assert!(!rig.store.work_status_on("p").unwrap());
    rig.store.put_work_status("p", true).unwrap();
    assert!(rig.store.work_status_on("p").unwrap());
    assert!(!rig.store.work_status_on("q").unwrap());
    rig.store.put_work_status("p", false).unwrap();
    assert!(!rig.store.work_status_on("p").unwrap());
    let mut watch = WorkWatch::default();
    watch.branches.insert("agent/1-x".into());
    watch.pulls.insert(3, "t".into());
    rig.store
        .put_work_watch("Octo/Hello", &watch.to_json())
        .unwrap();
    let back = rig.store.work_watch("octo/hello").unwrap().unwrap();
    assert_eq!(WorkWatch::from_json(&back), watch);
}

const TEMPLATE: &str = "## What this changes\n\n<!-- One change per pull request. Link the issue: Fixes #123 -->\n\n## How I checked it\n";

#[test]
fn the_pull_request_template_closes_nothing() {
    assert!(TEMPLATE.contains("Fixes #123"));
    assert!(closing_in_body(TEMPLATE).is_empty());
}

#[test]
fn comments_code_and_quotes_close_nothing() {
    for no in [
        "<!-- Fixes #1 -->",
        "<!--\nCloses #1\n-->",
        "text <!-- Fixes #1",
        "```\nFixes #1\n```",
        "~~~\nCloses #1\n~~~",
        "```\nFixes #1",
        "    Fixes #1",
        "\tCloses #1",
        "> Fixes #1",
        "  > Resolves #1",
    ] {
        assert!(closing_in_body(no).is_empty(), "{no:?}");
    }
    assert_eq!(
        closing_in_body("<!-- Fixes #1 -->\nFixes #2\n```\nFixes #3\n```\nCloses #4"),
        [2, 4]
    );
}

#[test]
fn at_most_twenty_numbers_of_nine_digits_come_from_a_body() {
    let many: String = (1..=30).map(|n| format!("Fixes #{n}\n")).collect();
    assert_eq!(closing_in_body(&many).len(), MAX_CLOSING);
    assert_eq!(closing_in_body("Fixes #123456789"), [123_456_789]);
    assert!(closing_in_body("Fixes #1234567890").is_empty());
}

#[test]
fn a_failing_item_waits_five_minutes_then_doubles_up_to_six_hours_and_is_given_up_after_five() {
    assert_eq!(backoff_ms(1), 5 * 60_000);
    assert_eq!(backoff_ms(2), 10 * 60_000);
    assert_eq!(backoff_ms(3), 20 * 60_000);
    assert_eq!(backoff_ms(9), BACKOFF_MAX_MS);
    assert_eq!(backoff_ms(200), BACKOFF_MAX_MS);
    let mut watch = WorkWatch::default();
    assert!(!watch.failed("k", 0));
    assert!(watch.waiting("k", 5 * 60_000 - 1));
    assert!(!watch.waiting("k", 5 * 60_000));
    assert!(!watch.failed("k", 5 * 60_000));
    assert!(watch.waiting("k", 14 * 60_000));
    assert!(!watch.failed("k", 15 * 60_000));
    assert!(!watch.failed("k", 35 * 60_000));
    assert!(watch.failed("k", 75 * 60_000));
    assert!(!watch.waiting("k", 76 * 60_000));
    let back = WorkWatch::from_json(&watch.to_json());
    assert_eq!(back, watch);
}

#[test]
fn a_failed_move_gives_its_charge_back_and_the_retry_charges_once() {
    let rig = Rig::new();
    let to = target(Rule::Branch);
    rig.write.fail_next("POST", "/graphql", 422);
    rig.write.fail_next("POST", "/graphql", 422);
    assert!(rig.run(8, &to, NOW).is_err());
    assert!(rig.run(8, &to, NOW + 1).is_err());
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 0);
    assert!(rig.run(8, &to, NOW + 2).unwrap().fresh);
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 1);
}

#[test]
fn a_leftover_intent_that_is_retried_and_fails_does_not_lower_the_count() {
    let rig = Rig::new();
    let to = target(Rule::Branch);
    let key = ledger_key(&rig.repo, 9, &to.name);
    let scope = || Scope {
        organization: "o",
        project: "p",
        item: "octo/hello#9",
        state: "work_status",
        attempt: 0,
        step: ACTION,
        index: None,
        run: None,
    };
    let intent = |now| Intent {
        key: &key,
        scope: scope(),
        action: ACTION,
        target: &to.name,
        sha: None,
        now,
    };
    let first = rig.store.work_intent(intent(NOW)).unwrap();
    assert!(first.charged);
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 1);
    let again = rig.store.work_intent(intent(NOW + 1)).unwrap();
    assert!(!again.charged);
    rig.write.fail_next("POST", "/graphql", 422);
    assert!(rig.run(9, &to, NOW + 2).is_err());
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 1);
    rig.write.fail_next("POST", "/graphql", 422);
    assert!(rig.run(9, &to, NOW + 3).is_err());
    assert_eq!(rig.store.work_moves_today("p", NOW).unwrap(), 1);
}

#[test]
fn a_status_renamed_in_case_is_not_refused() {
    let rig = Rig::new();
    let to = target(Rule::Branch);
    assert!(rig.run(9, &to, NOW).unwrap().fresh);
    let renamed = PlanningStatus {
        name: "In Progress".to_string(),
        ..to
    };
    let again = rig.run(9, &renamed, NOW + 1).unwrap();
    assert!(!again.fresh);
    assert_eq!(rig.write.statuses().len(), 1);
}

#[test]
fn list_reads_back_off_from_a_minute_to_an_hour() {
    let minutes: Vec<i64> = (1..=9).map(|n| list_backoff_ms(n) / 60_000).collect();
    assert_eq!(minutes, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(list_backoff_ms(500), LIST_BACKOFF_MAX_MS);
}

#[test]
fn the_ledger_key_does_not_depend_on_the_case_of_the_status_name() {
    let rig = Rig::new();
    assert_eq!(
        ledger_key(&rig.repo, 9, "In Progress"),
        ledger_key(&rig.repo, 9, "In progress")
    );
}

#[test]
fn a_hold_lasts_until_the_app_changes_or_six_hours_pass() {
    let mut watch = WorkWatch::default();
    assert!(!watch.holds("a", 0));
    watch.hold_for(Held::NoApp, "a".into(), 1_000);
    assert!(watch.holds("a", 1_000 + BACKOFF_MAX_MS - 1));
    assert!(!watch.holds("a", 1_000 + BACKOFF_MAX_MS));
    assert!(!watch.holds("b", 2_000));
    assert_eq!(WorkWatch::from_json(&watch.to_json()), watch);
    assert_eq!(Held::Permission.name(), "permission");
    assert_eq!(Held::NoApp.name(), "no_app");
    assert_eq!(Held::Credentials.name(), "credentials");
}

#[test]
fn a_row_left_as_intent_is_finished_as_done() {
    let rig = Rig::new();
    let key = ledger_key(&rig.repo, 9, "In progress");
    let scope = Scope {
        organization: "o",
        project: "p",
        item: "octo/hello#9",
        state: "work_status",
        attempt: 0,
        step: ACTION,
        index: None,
        run: None,
    };
    let row = rig
        .store
        .work_intent(Intent {
            key: &key,
            scope,
            action: ACTION,
            target: "In progress",
            sha: None,
            now: NOW,
        })
        .unwrap();
    assert!(row.charged);
    let row = row.row;
    assert_eq!(row.state, "intent");
    assert!(rig
        .store
        .work_settle(&rig.repo, 9, "In progress", NOW + 5)
        .unwrap());
    assert!(rig.store.work_moves("p", 0, 10).unwrap().len() == 1);
    assert!(!rig
        .store
        .work_settle(&rig.repo, 9, "In progress", NOW + 6)
        .unwrap());
    assert!(!rig
        .store
        .work_settle(&rig.repo, 10, "In progress", NOW + 6)
        .unwrap());
}

#[test]
fn the_move_list_picks_work_status_rows_before_the_limit() {
    let rig = Rig::new();
    let to = target(Rule::Branch);
    rig.run(1, &to, NOW).unwrap();
    for n in 0..3 {
        let key = format!("verify:other:{n}");
        let scope = Scope {
            organization: "o",
            project: "p",
            item: "octo/hello#1",
            state: "verify",
            attempt: 0,
            step: "x",
            index: None,
            run: None,
        };
        let row = rig
            .store
            .publish_intent(Intent {
                key: &key,
                scope,
                action: "x",
                target: "t",
                sha: None,
                now: NOW + 10 + n,
            })
            .unwrap()
            .unwrap();
        rig.store
            .publish_finish(&row, NOW + 10, "done", &ResultRef::default(), None)
            .unwrap();
    }
    let rows = rig.store.work_moves("p", 0, 2).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].key.starts_with(KEY_PREFIX));
}

#[test]
fn turning_the_switch_on_again_starts_a_new_generation() {
    let rig = Rig::new();
    assert_eq!(rig.store.work_status_generation("p").unwrap(), 0);
    rig.store.put_work_status("p", true).unwrap();
    rig.store.put_work_status("p", true).unwrap();
    assert_eq!(rig.store.work_status_generation("p").unwrap(), 1);
    rig.store.put_work_status("p", false).unwrap();
    rig.store.put_work_status("p", true).unwrap();
    assert_eq!(rig.store.work_status_generation("p").unwrap(), 2);
}
