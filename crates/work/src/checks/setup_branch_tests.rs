use super::*;
use serde_json::{json, Value};

const P: &str = "p";
const S: &str = "card";

fn row(job: &str, state: &str, at: i64, on: &[&str]) -> Row {
    let holds: Vec<Value> = on
        .iter()
        .map(|id| json!({"job": id, "branch": branch(id), "head": head(id)}))
        .collect();
    let built = match state {
        "filled" | "landed" | "declined" => "done",
        _ => "failed",
    };
    let made = json!({
        "project": P,
        "job": job,
        "item": "format",
        "state": state,
        "before": "missing",
        "setup": S,
        "base": {"holds": holds},
        "builder": {
            "tool": "codex",
            "branch": branch(job),
            "folder": "w",
            "startedMs": at,
            "state": built,
            "head": head(job),
        },
        "updatedMs": at,
    });
    serde_json::from_value(made).unwrap()
}

fn branch(job: &str) -> String {
    format!("agent/{job}")
}

fn head(job: &str) -> String {
    format!("commit-{job}")
}

fn name(row: Option<&Row>) -> Option<&str> {
    row.map(|r| r.job.as_str())
}

fn retried(row: &mut Row) {
    let builder = row.builder.as_mut().unwrap();
    builder.head = Some("another".to_string());
    builder.branch = "agent/another".to_string();
}

#[test]
fn a_row_without_a_base_reads_as_before_and_writes_none() {
    let mut saved = serde_json::to_value(row("a", "filled", 1, &[])).unwrap();
    saved.as_object_mut().unwrap().remove("base");
    let old: Row = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(old.base, None);
    assert!(old.holds().is_empty());
    assert!(serde_json::to_value(&old).unwrap().get("base").is_none());
}

#[test]
fn the_last_ready_job_that_nothing_stands_on_is_built_on() {
    let rows = [
        row("a", "filled", 1, &[]),
        row("b", "failed", 2, &["a"]),
        row("c", "filled", 3, &["a"]),
    ];
    assert_eq!(name(to_build_on(&rows, P, S)), Some("c"));
    assert_eq!(name(to_build_on(&rows, P, "other")), None);
    assert_eq!(name(to_build_on(&rows, "q", S)), None);
    let same_time = [row("c", "filled", 1, &["d"]), row("d", "filled", 1, &[])];
    assert_eq!(name(to_build_on(&same_time, P, S)), Some("c"));
}

#[test]
fn nothing_is_built_on_work_that_was_put_off_or_done_again() {
    let mut again = row("b", "filled", 4, &["a"]);
    retried(&mut again);
    for b in [row("b", "declined", 2, &["a"]), again] {
        let done_again = b.state == JobState::Filled;
        let rows = [
            row("a", "filled", 1, &[]),
            b,
            row("c", "filled", 3, &["a", "b"]),
        ];
        let want = if done_again { "b" } else { "a" };
        assert_eq!(name(to_build_on(&rows, P, S)), Some(want));
        let said = also_holds(&rows, &rows[2]).unwrap();
        assert!(said.contains("agent/c") && said.contains(": b."), "{said}");
        assert_eq!(also_holds(&rows, &rows[0]), None);
        assert_eq!(name(Some(pull_row(&rows, &rows[2]))), Some("c"));
        let on: Vec<&str> = ready_on(&rows, &rows[2])
            .iter()
            .map(|r| r.job.as_str())
            .collect();
        assert_eq!(on, ["a", "c"]);
    }
}

#[test]
fn a_branch_with_put_off_work_is_named_when_there_is_no_other() {
    let rows = [
        row("a", "declined", 1, &[]),
        row("b", "filled", 2, &["a"]),
        row("c", "failed", 3, &["a", "b"]),
    ];
    assert_eq!(name(to_build_on(&rows, P, S)), None);
    assert_eq!(name(branch_row(&rows, P, S)), Some("b"));
    assert_eq!(name(Some(pull_row(&rows, &rows[2]))), Some("b"));
}

#[test]
fn a_job_opens_the_pull_of_the_last_branch_that_holds_it() {
    let rows = [
        row("a", "filled", 1, &[]),
        row("b", "filled", 2, &["a"]),
        row("alone", "filled", 3, &[]),
        row("d", "failed", 4, &["a", "b"]),
    ];
    let from = |at: usize| pull_row(&rows, &rows[at]).job.as_str();
    assert_eq!([from(0), from(1)], ["b", "b"]);
    assert_eq!([from(2), from(3)], ["alone", "alone"]);
    let mut by_hand = row("a", "filled", 1, &[]);
    by_hand.setup = None;
    let rows = [by_hand, row("b", "filled", 2, &["a"])];
    assert_eq!(pull_row(&rows, &rows[0]).job, "a");
}

#[test]
fn a_branch_a_setup_stands_on_is_known() {
    let mut again = row("a", "running", 5, &[]);
    retried(&mut again);
    let rows = [again, row("b", "failed", 2, &["a"])];
    for (branch, stands) in [
        ("agent/a", true),
        ("agent/b", false),
        ("agent/another", false),
    ] {
        assert_eq!(stood_on(&rows, P, branch), stands, "{branch}");
    }
    assert!(!stood_on(&rows, "q", "agent/a"));
    let mut done = row("a", "declined", 1, &[]);
    assert!(stood_on(std::slice::from_ref(&done), P, "agent/a"));
    done.setup = None;
    assert!(!stood_on(&[done], P, "agent/a"), "a job started alone");
}
