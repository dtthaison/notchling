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
    assert_eq!(first.row.key, "work-status:octo/hello#142:In progress");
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
