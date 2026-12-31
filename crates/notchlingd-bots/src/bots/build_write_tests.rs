use super::*;
use std::collections::HashSet;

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

fn refusal(found: &[(Reason, Option<&str>, Option<usize>, bool)]) -> Refusal {
    let found = found.iter().map(|(reason, path, line, put_back)| Refused {
        reason: *reason,
        path: path.map(str::to_string),
        line: *line,
        put_back: *put_back,
    });
    Refusal {
        found: found.collect(),
        files: 17,
        lines: 423,
    }
}

#[test]
fn a_change_over_the_size_tells_the_writer_the_numbers() {
    let size = |reason| (reason, None, None, false);
    let both = [size(Reason::TooManyFiles), size(Reason::TooManyLines)];
    for found in [&both[..1], &both[1..], &both[..]] {
        let refusal = refusal(found);
        assert_eq!(refused_as(&refusal), "too_large");
        let said = refused_lines(&refusal);
        assert_eq!(said.len(), 1, "{said:?}");
        for part in ["17 files", "423 lines", "15 files", "400 lines", "smaller"] {
            assert!(said[0].contains(part), "{part}: {said:?}");
        }
        assert!(said[0].contains("Nothing was put back"), "{said:?}");
    }
}

#[test]
fn a_secret_is_put_back_or_its_line_is_named() {
    let said = |line, put_back| {
        let refusal = refusal(&[(Reason::Secret, Some("src/a.rs"), line, put_back)]);
        assert_eq!(refused_as(&refusal), "refused");
        refused_lines(&refusal).join("\n")
    };
    let back = said(None, true);
    assert!(back.contains("src/a.rs"), "{back}");
    assert!(back.contains("was put back"), "{back}");
    let kept = said(Some(12), false);
    assert!(kept.contains("src/a.rs line 12"), "{kept}");
    assert!(kept.contains("change that text"), "{kept}");
    assert!(!kept.contains("was put back"), "{kept}");
}

#[test]
fn a_refused_file_has_its_own_words_and_is_put_back_only_when_it_was() {
    let path = Some("ci/x.yml");
    let mut all = HashSet::new();
    for reason in [
        Reason::Protected,
        Reason::Lockfile,
        Reason::Binary,
        Reason::Link,
        Reason::ModeChange,
        Reason::Submodule,
    ] {
        let back = refused_lines(&refusal(&[(reason, path, None, true)])).join("\n");
        assert!(back.starts_with(reason.code()), "{back}");
        assert!(back.contains("ci/x.yml"), "{back}");
        assert!(back.contains("was put back"), "{back}");
        let kept = refused_lines(&refusal(&[(reason, path, None, false)])).join("\n");
        assert!(!kept.contains("was put back"), "{kept}");
        assert!(kept.contains("undo"), "{kept}");
        all.insert(back.replace(reason.code(), ""));
    }
    assert_eq!(all.len(), 6, "{all:?}");
}

#[test]
fn the_plan_goal_and_named_paths_are_read_from_the_spec() {
    let spec = r#"{"goal":"Fix it","where":["a/"],"adds":["b.md"]}"#;
    assert_eq!(goal_of(spec), "Fix it");
    assert_eq!(named_of(spec), vec!["a/".to_string(), "b.md".to_string()]);
    assert_eq!(goal_of("nope"), "");
}
