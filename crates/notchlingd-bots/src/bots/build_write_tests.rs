use super::*;

#[test]
fn a_marker_is_stable_and_differs_by_run() {
    let a = marker_of("w-1", "run-1", 5, "h");
    assert_eq!(a, marker_of("w-1", "run-1", 5, "h"));
    assert_ne!(a, marker_of("w-1", "run-2", 5, "h"));
    assert!(a.starts_with("done-"));
}

#[test]
fn a_done_task_without_a_test_is_done_with_none() {
    assert_eq!(test_of("done-abc", "done-abc"), Some(None));
}

#[test]
fn a_done_task_declares_its_test() {
    let got = test_of(
        "done-abc test=cargo:notchling-engine:bots::fence",
        "done-abc",
    );
    assert_eq!(
        got,
        Some(Some(CheckTest {
            kind: TestKind::Cargo,
            package: "notchling-engine".into(),
            filter: "bots::fence".into(),
        }))
    );
}

#[test]
fn another_marker_or_a_longer_word_is_not_done() {
    assert_eq!(test_of("done-abd", "done-abc"), None);
    assert_eq!(test_of("done-abcd", "done-abc"), None);
}

#[test]
fn a_test_with_odd_characters_is_dropped() {
    assert_eq!(
        test_of("done-abc test=cargo:pkg:a;rm", "done-abc"),
        Some(None)
    );
    assert_eq!(test_of("done-abc test=ruby:pkg:a", "done-abc"), Some(None));
}

#[test]
fn a_refused_file_is_named_with_its_reason() {
    use notchling_work::bots::diff_scan::Reason;
    let line = |reason, path: Option<&str>| {
        refused_line(&Finding {
            reason,
            path: path.map(str::to_string),
        })
    };
    assert_eq!(
        line(Reason::Protected, Some(".github/workflows/x.yml")),
        "protected_path .github/workflows/x.yml"
    );
    assert_eq!(line(Reason::TooManyLines, None), "too_many_lines");
}

#[test]
fn the_plan_goal_and_named_paths_are_read_from_the_spec() {
    let spec = r#"{"goal":"Fix it","where":["a/"],"adds":["b.md"]}"#;
    assert_eq!(goal_of(spec), "Fix it");
    assert_eq!(named_of(spec), vec!["a/".to_string(), "b.md".to_string()]);
    assert_eq!(goal_of("nope"), "");
}
