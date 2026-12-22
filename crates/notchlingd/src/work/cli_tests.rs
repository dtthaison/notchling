use super::*;

fn plan_of(args: &[&str]) -> Result<Plan, String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    plan(&scan(&raw, USAGE, &OWN).unwrap())
}

fn call(args: &[&str]) -> (&'static str, Value) {
    match plan_of(args).unwrap() {
        Plan::Call(op, args) => (op, args),
        Plan::Card(op, _) => panic!("{op} is a card"),
    }
}

use crate::jobs_cli::scan;

#[test]
fn reads_map_to_their_ops() {
    assert_eq!(call(&["list"]), (ops::WORK_LIST, json!({})));
    assert_eq!(
        call(&["list", "--project", "p", "--state", "queued"]),
        (ops::WORK_LIST, json!({"project": "p", "state": "queued"}))
    );
    assert_eq!(
        call(&["show", "w-1"]),
        (ops::WORK_GET, json!({"id": "w-1"}))
    );
}

#[test]
fn propose_needs_project_title_kind_and_a_dedupe_key() {
    let (op, args) = call(&[
        "propose",
        "--project",
        "p",
        "--title",
        "Fix it",
        "--kind",
        "fix",
        "--key",
        "k",
        "--parent",
        "w-0",
        "--why",
        "because",
    ]);
    assert_eq!(op, ops::WORK_PROPOSE);
    assert_eq!(
        args,
        json!({"project": "p", "title": "Fix it", "kind": "fix", "key": "k",
            "parent": "w-0", "why": "because"})
    );
    for missing in ["--project", "--title", "--kind", "--key"] {
        let mut words = vec![
            "propose",
            "--project",
            "p",
            "--title",
            "t",
            "--kind",
            "k",
            "--key",
            "d",
        ];
        let at = words.iter().position(|w| *w == missing).unwrap();
        words.drain(at..at + 2);
        let e = plan_of(&words).err().unwrap();
        assert!(e.contains(missing), "{e}");
    }
}

#[test]
fn tasks_notes_and_reports() {
    assert_eq!(
        call(&["task", "add", "w-1", "write a test"]),
        (
            ops::WORK_TASK_ADD,
            json!({"id": "w-1", "title": "write a test"})
        )
    );
    assert_eq!(
        call(&["task", "update", "w-1", "2", "--status", "done"]),
        (
            ops::WORK_TASK_UPDATE,
            json!({"id": "w-1", "task": "2", "status": "done"})
        )
    );
    assert_eq!(
        call(&["note", "w-1", "hello"]),
        (ops::WORK_NOTE, json!({"id": "w-1", "text": "hello"}))
    );
    assert_eq!(
        call(&["report", "w-1", "issues", "--summary", "two left"]),
        (
            ops::WORK_REPORT,
            json!({"id": "w-1", "outcome": "issues", "summary": "two left"})
        )
    );
}

#[test]
fn the_apps_changes_map_to_their_ops() {
    for (word, op) in [
        ("approve", ops::WORK_APPROVE),
        ("reject", ops::WORK_REJECT),
        ("retry", ops::WORK_RETRY),
    ] {
        match plan_of(&[word, "w-1"]).unwrap() {
            Plan::Card(found, body) => {
                assert_eq!(found, op);
                assert_eq!(body["id"], "w-1");
            }
            Plan::Call(found, _) => panic!("{found} is a call"),
        }
    }
    assert_eq!(call(&["stop", "w-1"]).0, ops::WORK_STOP);
    assert_eq!(
        call(&["park", "w-1", "--until", "99"]),
        (ops::WORK_PARK, json!({"id": "w-1", "until": 99}))
    );
    assert!(plan_of(&["park", "w-1", "--until", "soon"]).is_err());
    match plan_of(&["priority", "w-1", "high"]).unwrap() {
        Plan::Card(op, body) => {
            assert_eq!(op, ops::WORK_PRIORITY_SET);
            assert_eq!(body["priority"], "high");
        }
        Plan::Call(op, _) => panic!("{op} is a call"),
    }
    assert!(plan_of(&["steer", "w-1", "go left"]).is_err());
    match plan_of(&["steer", "w-1", "go left", "--key", "k", "--for", "next"]).unwrap() {
        Plan::Card(op, body) => {
            assert_eq!(op, ops::WORK_STEER);
            assert_eq!(body["text"], "go left");
            assert_eq!(body["key"], "k");
            assert_eq!(body["for"], "next");
            assert!(body.get("answer").is_none());
        }
        Plan::Call(op, _) => panic!("{op} is a call"),
    }
    match plan_of(&["answer", "w-1", "yes", "--key", "k"]).unwrap() {
        Plan::Card(_, body) => assert_eq!(body["answer"], true),
        Plan::Call(op, _) => panic!("{op} is a call"),
    }
}

#[test]
fn an_unknown_word_gives_the_usage() {
    assert_eq!(plan_of(&["dance"]).err().unwrap(), USAGE);
    assert_eq!(plan_of(&["show"]).err().unwrap(), USAGE);
}

#[test]
fn the_command_parses_to_the_work_command() {
    assert_eq!(
        crate::cli::parse(["work".to_string(), "show".to_string(), "w-1".to_string()]),
        Ok(crate::cli::Command::Run {
            name: "work",
            args: vec!["show".to_string(), "w-1".to_string()]
        })
    );
}

#[test]
fn phase_three_work_commands_route_to_the_reserved_ops() {
    assert_eq!(call(&["proof", "w"]), (ops::WORK_PROOF, json!({"id": "w"})));
    assert_eq!(call(&["cost", "w"]), (ops::WORK_COST, json!({"id": "w"})));
}
