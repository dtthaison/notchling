use super::*;

fn row(project: &str, repo: &str, number: u64, created_ms: i64) -> VerdictRow {
    VerdictRow {
        project: project.into(),
        repo: repo.into(),
        number,
        class: "bug".into(),
        outcome: "reproduced".into(),
        detail: "the test fails on main".into(),
        duplicate_of: None,
        missing: Vec::new(),
        test: None,
        issue_hash: "h1".into(),
        trust: None,
        confidence: None,
        posting: Default::default(),
        ran_on: None,
        created_ms,
    }
}

#[test]
fn a_verdict_is_read_back_whole() {
    let s = BotStore::in_memory_for_tests();
    let mut v = row("p", "acme/app", 7, 100);
    v.outcome = "needs_details".into();
    v.duplicate_of = Some(3);
    v.missing = vec!["version".into(), "steps".into()];
    v.test = Some("crates/x/tests/t.rs".into());
    v.trust = Some("stranger".into());
    v.confidence = Some("high".into());
    v.ran_on = Some("mac".into());
    s.put_verdict(&v).unwrap();
    assert_eq!(s.verdict("acme/app", 7).unwrap(), Some(v));
    assert_eq!(s.verdict("acme/app", 8).unwrap(), None);
    assert_eq!(s.verdict("acme/other", 7).unwrap(), None);
}

#[test]
fn the_repo_is_matched_without_regard_to_case() {
    let s = BotStore::in_memory_for_tests();
    s.put_verdict(&row("p", "Acme/App", 1, 1)).unwrap();
    let found = s.verdict("acme/APP", 1).unwrap().unwrap();
    assert_eq!(found.repo, "acme/app");
    assert_eq!(s.verdict_states("ACME/app").unwrap().len(), 1);
}

#[test]
fn a_second_verdict_for_the_same_issue_replaces_the_first() {
    let s = BotStore::in_memory_for_tests();
    s.put_verdict(&row("p", "acme/app", 7, 100)).unwrap();
    let mut again = row("p", "acme/app", 7, 200);
    again.outcome = "not_reproduced".into();
    again.detail = "passes on main".into();
    again.issue_hash = "h2".into();
    again.missing = vec!["steps".into()];
    s.put_verdict(&again).unwrap();
    assert_eq!(s.verdict("acme/app", 7).unwrap(), Some(again.clone()));
    assert_eq!(s.latest_verdicts("p", 10).unwrap(), vec![again]);
}

#[test]
fn the_latest_come_first_and_the_limit_cuts() {
    let s = BotStore::in_memory_for_tests();
    s.put_verdict(&row("p", "acme/app", 1, 100)).unwrap();
    s.put_verdict(&row("p", "acme/app", 2, 300)).unwrap();
    s.put_verdict(&row("p", "acme/app", 3, 300)).unwrap();
    s.put_verdict(&row("p", "acme/app", 4, 200)).unwrap();
    let numbers = |limit| -> Vec<u64> {
        s.latest_verdicts("p", limit)
            .unwrap()
            .iter()
            .map(|v| v.number)
            .collect()
    };
    assert_eq!(numbers(10), vec![3, 2, 4, 1]);
    assert_eq!(numbers(2), vec![3, 2]);
    assert_eq!(numbers(0), Vec::<u64>::new());
}

#[test]
fn another_project_is_not_returned() {
    let s = BotStore::in_memory_for_tests();
    s.put_verdict(&row("p", "acme/app", 1, 100)).unwrap();
    s.put_verdict(&row("q", "acme/other", 1, 200)).unwrap();
    let mine = s.latest_verdicts("p", 10).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].repo, "acme/app");
    assert!(s.latest_verdicts("none", 10).unwrap().is_empty());
}

#[test]
fn the_states_list_every_verdict_of_one_repo() {
    let s = BotStore::in_memory_for_tests();
    let mut dup = row("p", "acme/app", 5, 50);
    dup.outcome = "duplicate".into();
    s.put_verdict(&row("p", "acme/app", 9, 90)).unwrap();
    s.put_verdict(&dup).unwrap();
    s.put_verdict(&row("p", "acme/other", 1, 10)).unwrap();
    assert_eq!(
        s.verdict_states("acme/app").unwrap(),
        vec![
            (5, "duplicate".to_string(), 50),
            (9, "reproduced".to_string(), 90)
        ]
    );
    assert!(s.verdict_states("acme/none").unwrap().is_empty());
}

#[test]
fn a_damaged_missing_list_reads_as_empty() {
    let s = BotStore::in_memory_for_tests();
    s.put_verdict(&row("p", "acme/app", 1, 1)).unwrap();
    s.lock()
        .execute("UPDATE bot_verdicts SET missing = 'not json'", [])
        .unwrap();
    assert!(s
        .verdict("acme/app", 1)
        .unwrap()
        .unwrap()
        .missing
        .is_empty());
}
