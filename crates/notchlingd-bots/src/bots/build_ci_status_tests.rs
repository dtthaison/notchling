use super::*;

const PASSED: &str = r#"{"total_count":1,"check_runs":[
    {"name":"test","status":"completed","conclusion":"success"}]}"#;
const RED: &str = r#"{"total_count":2,"check_runs":[
    {"id":11,"name":"test","status":"completed","conclusion":"failure"},
    {"id":12,"name":"lint","status":"completed","conclusion":"failure"}]}"#;

fn status(rows: &[(&str, &str)]) -> String {
    let rows: Vec<serde_json::Value> = rows
        .iter()
        .map(|(context, state)| serde_json::json!({"context": context, "state": state}))
        .collect();
    serde_json::json!({ "statuses": rows }).to_string()
}

#[test]
fn a_commit_status_counts_unless_it_waits_for_the_approval() {
    let gates = |state| vec![("maintainer-gate", state), ("delivery-gate", state)];
    for (rows, want) in [
        (vec![], Ci::Green),
        (vec![("deploy", "success")], Ci::Green),
        (vec![("deploy", "failure")], Ci::Red(vec!["deploy".into()])),
        (vec![("deploy", "error")], Ci::Red(vec!["deploy".into()])),
        (vec![("deploy", "pending")], Ci::Pending),
        (gates("failure"), Ci::Green),
        (gates("pending"), Ci::Green),
    ] {
        let github = FakeGitHub::fake();
        let t = github.transport();
        t.ok(ROUTE, PASSED, None);
        t.ok(STATUS_ROUTE, &status(&rows), None);
        assert_eq!(read(github), Ok(want), "{rows:?}");
    }
    let github = FakeGitHub::fake();
    let t = github.transport();
    t.ok(ROUTE, PASSED, None);
    t.fail(STATUS_ROUTE, Error::Server(502));
    assert_eq!(read(github), failed("github_down"));
}

#[test]
fn a_red_check_brings_the_end_of_its_log_and_keeps_its_name_without_one() {
    let github = FakeGitHub::fake();
    let t = github.transport();
    t.ok(ROUTE, RED, None);
    t.ok(STATUS_ROUTE, NO_STATUS, None);
    t.ok(
        "repos/owner/repo/actions/jobs/11/logs",
        "one\nleft: 1\n##[error]Process completed with exit code 101.\nPost job\n",
        None,
    );
    t.fail("repos/owner/repo/actions/jobs/12/logs", Error::NotFound);
    let Ok(Ci::Red(notes)) = read(github) else {
        panic!("not red");
    };
    assert_eq!(notes.len(), 2);
    assert!(notes[0].starts_with("test\nThe end of its log."));
    assert!(notes[0].ends_with("left: 1\n##[error]Process completed with exit code 101."));
    assert_eq!(notes[1], log_unread("lint"));
}

#[test]
fn the_end_of_a_log_is_short_and_clean() {
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let mut log: String = (0..500).map(|n| format!("line {n}\n")).collect();
    log.push_str(&format!("\u{1b}[31mtoken {secret}\u{1b}[0m\u{7}\r\n"));
    let note = with_log("test", &log);
    let lines: Vec<&str> = note.lines().skip(2).collect();
    assert_eq!(lines.len(), LOG_LINES);
    assert_eq!(lines[0], "line 441");
    assert!(lines[LOG_LINES - 1].starts_with("token "));
    assert!(!note.contains(&secret));
    assert!(!note.contains("[31m"));
    assert!(note.chars().all(|c| c == '\n' || !c.is_control()));

    let wide = with_log("test", &"x".repeat(50_000));
    assert!(wide.chars().count() < 6_000);
    assert_eq!(with_log("test", " \n\n"), "test");
}
