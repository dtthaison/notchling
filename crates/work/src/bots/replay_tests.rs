use super::*;
use crate::bots::proof::*;
use serde_json::json;

fn case(issue: u64) -> Value {
    json!({
        "issue": issue, "title": "Fix it", "kind": "bug",
        "base": "abcdef1234", "fix": "1234567abc", "fixFiles": 2, "fixLines": 30,
        "spec": {"goal": "Fix it", "kind": "bug", "size": "S", "where": ["crates/"],
            "adds": [], "protected": []}
    })
}

fn set_text(cases: Vec<Value>) -> String {
    json!({"set": "notchling", "project": "p", "repo": "o/r", "cases": cases}).to_string()
}

fn proof() -> ProofV1 {
    ProofV1 {
        item: "w".into(),
        issue: 1,
        spec: ProofSpec { sha256: "s".into() },
        base: "b".into(),
        head: "h".into(),
        commits: vec![],
        repro: Some(Repro {
            main: ProofRepro {
                sha: "b".into(),
                result: CheckResult::Fail,
                log: String::new(),
            },
            branch: ProofRepro {
                sha: "h".into(),
                result: CheckResult::Pass,
                log: String::new(),
            },
        }),
        checks: vec![ProofCheck {
            kind: CheckKind::Full,
            node: "n".into(),
            result: CheckResult::Pass,
            ms: 1,
            log: String::new(),
            again: Vec::new(),
            excused: Vec::new(),
            missing: Vec::new(),
            part: None,
        }],
        zone: ProofZone {
            result: CheckResult::Pass,
            protected: vec![],
        },
        scope: ProofScope {
            files: 2,
            lines: 100,
        },
        review: ProofReview {
            head: String::new(),
            model: "m".into(),
            verdict: ReviewVerdict::Merge,
            rounds: 0,
            findings: FindingCounts { must: 0, should: 0 },
        },
        writer: ProofWriter {
            tool: "t".into(),
            model: "m".into(),
            effort: "e".into(),
            runs: 1,
            step_up: false,
        },
        cost: ProofCost {
            units: 0.0,
            tokens: 0,
        },
        outputs: vec![],
    }
}

#[test]
fn a_good_set_parses_and_picks_by_issue() {
    let set = ReplaySet::parse(&set_text(vec![case(1), case(2)])).unwrap();
    assert_eq!(set.cases.len(), 2);
    assert_eq!(set.pick(&[]).unwrap().len(), 2);
    let one = set.pick(&["#2".into(), "2".into()]).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].issue, 2);
    assert_eq!(
        set.pick(&["9".into()]).unwrap_err(),
        SetError::Unknown("9".into())
    );
    assert_eq!(set.pick(&["x".into()]).unwrap_err().reason(), "no_item");
}

#[test]
fn a_bad_set_is_refused_with_a_reason() {
    let err = |text: String| ReplaySet::parse(&text).unwrap_err();
    assert_eq!(err("{".into()), SetError::Parse);
    assert_eq!(err(set_text(vec![])), SetError::Empty);
    assert_eq!(
        err(set_text(vec![case(1), case(1)])),
        SetError::Duplicate(1)
    );
    let mut short = case(3);
    short["base"] = json!("xyz");
    assert_eq!(err(set_text(vec![short])), SetError::Sha(3));
    let mut bare = case(4);
    bare["spec"] = json!({"goal": " "});
    assert_eq!(err(set_text(vec![bare])), SetError::Spec(4));
    let many: Vec<Value> = (1..=(SET_MAX as u64 + 1)).map(case).collect();
    assert_eq!(err(set_text(many)), SetError::TooMany);
    let named = json!({"set": "a b", "project": "p", "repo": "o/r", "cases": [case(1)]});
    assert_eq!(err(named.to_string()), SetError::Name);
}

#[test]
fn gates_follow_the_proof() {
    let good = gates_of(CaseKind::Bug, &proof());
    assert!(good.all_hold());
    assert_eq!(good.g2, Gate::Pass);

    let mut no_repro = proof();
    no_repro.repro = None;
    assert_eq!(gates_of(CaseKind::Bug, &no_repro).g2, Gate::Fail);
    assert_eq!(gates_of(CaseKind::Feature, &no_repro).g2, Gate::Na);

    let mut red = proof();
    red.checks[0].result = CheckResult::Fail;
    assert_eq!(gates_of(CaseKind::Bug, &red).g3, Gate::Fail);

    let mut docs = proof();
    docs.checks.clear();
    assert_eq!(gates_of(CaseKind::Docs, &docs).g3, Gate::Na);
    assert_eq!(gates_of(CaseKind::Bug, &docs).g3, Gate::Fail);

    let mut zone = proof();
    zone.zone.result = CheckResult::Fail;
    assert_eq!(gates_of(CaseKind::Bug, &zone).g4, Gate::Fail);

    let mut big = proof();
    big.scope.lines = 401;
    assert_eq!(gates_of(CaseKind::Bug, &big).g5, Gate::Fail);
    big.scope = ProofScope {
        files: 16,
        lines: 10,
    };
    assert_eq!(gates_of(CaseKind::Bug, &big).g5, Gate::Fail);

    let mut changes = proof();
    changes.review.verdict = ReviewVerdict::Changes;
    assert_eq!(gates_of(CaseKind::Bug, &changes).g6, Gate::Fail);
    assert!(!Gates::failed().all_hold());
}

fn run(id: &str, started: i64, state: RunState) -> ReplayRun {
    ReplayRun {
        id: id.into(),
        set: "notchling".into(),
        project: "p".into(),
        organization: "org".into(),
        state,
        started_ms: started,
        ended_ms: None,
        total: 1,
        cases: vec![],
        transport_calls: 0,
        reason: None,
    }
}

#[test]
fn runs_are_saved_listed_newest_first_and_closed_after_a_restart() {
    let dir = std::env::temp_dir().join(format!("nl-replay-store-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let store = ReplayStore::new(&dir);
    assert!(store.list().is_empty());
    assert!(store.running().is_none());
    assert!(store.save(&run("r-1", 10, RunState::Done)));
    assert!(store.save(&run("r-2", 20, RunState::Running)));
    assert!(!store.save(&run("../x", 30, RunState::Done)));
    let ids: Vec<String> = store.list().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["r-2", "r-1"]);
    assert_eq!(store.running().unwrap().id, "r-2");
    assert!(store.get("../r-1").is_none());
    store.close_stale(99);
    assert!(store.running().is_none());
    let closed = store.get("r-2").unwrap();
    assert_eq!(closed.state, RunState::Failed);
    assert_eq!(closed.reason.as_deref(), Some("restarted"));
    assert_eq!(closed.ended_ms, Some(99));
    let _ = fs::remove_dir_all(&dir);
}
