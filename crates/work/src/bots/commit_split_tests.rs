use super::*;

fn entry(path: &str, status: char, added: u64, deleted: u64) -> Entry {
    Entry {
        path: path.into(),
        status,
        old_mode: "100644".into(),
        new_mode: "100644".into(),
        added: Some(added),
        deleted: Some(deleted),
    }
}

#[test]
fn commit_branch_names_have_one_shape() {
    for ok in ["agent/12-fix-the-row", "agent/1-a", "agent/700-x-1"] {
        assert!(branch_ok(ok), "{ok}");
    }
    for bad in [
        "main",
        "agent/",
        "agent/x-fix",
        "agent/12-",
        "agent/12--a",
        "agent/12-A",
        "agent/12-a/b",
        "agent/12-a b",
        "agent/12-a..b",
        "refs/heads/agent/12-a",
        "agent/1234567890-a",
        "agent/12--force",
        "agent/12-a-",
    ] {
        assert!(!branch_ok(bad), "{bad}");
    }
}

#[test]
fn commit_message_has_the_trailers_and_one_short_subject() {
    let text = message(
        CommitRole::Fix,
        12,
        "Show the count\nin the row",
        "gemini-4-carbon",
    );
    assert_eq!(
        text,
        "Fix #12: Show the count in the row\n\nAgent-Model: gemini-4-carbon\nRefs #12\n"
    );
    let long = message(CommitRole::Test, 5, &"x".repeat(300), "m");
    let subject = long.lines().next().unwrap();
    assert!(subject.chars().count() <= SUBJECT_MAX, "{subject}");
    let odd = message(CommitRole::Fix, 5, "t", "bad model\nRefs #99");
    assert!(odd.contains("Agent-Model: unknown\n"));
    assert_eq!(odd.matches("Refs #").count(), 1);
    assert!(message(CommitRole::CiFix, 5, "", "m").starts_with("Fix checks for #5\n"));
}

#[test]
fn commit_declarations_are_only_test_module_lines() {
    assert!(declares_tests_only(&["#[cfg(test)]", "mod tests;"]));
    assert!(declares_tests_only(&[
        "#[cfg(test)]",
        "#[path = \"write_fence_tests.rs\"]",
        "mod tests;"
    ]));
    assert!(declares_tests_only(&["pub mod diff_scan_tests;"]));
    assert!(!declares_tests_only(&[]));
    assert!(!declares_tests_only(&["pub mod worktrees;"]));
    assert!(!declares_tests_only(&["mod tests; fn evil() {}"]));
    assert!(!declares_tests_only(&["mod tests {"]));
    assert!(!declares_tests_only(&["mod tests;", "let x = 1;"]));
}

#[test]
fn commit_added_lines_keeps_plus_prefixed_content_inside_hunks() {
    let patch = concat!(
        "diff --git a/a b/a\n--- a/a\n+++ b/a\n",
        "@@ -1 +1,3 @@\n-old\n+new\n+++ value\n++++value\n",
        "@@ -4 +6 @@\n-old\n+last\n",
        "diff --git a/b b/b\n--- a/b\n+++ b/b\n",
        "@@ -1 +1 @@\n-old\n+other\n",
    );
    assert_eq!(
        added_lines(patch),
        ["new", "++ value", "+++value", "last", "other"]
    );
}

#[test]
fn commit_split_puts_new_test_files_and_their_declarations_first() {
    let entries = [
        entry("crates/a/src/lib.rs", 'M', 4, 2),
        entry("crates/a/src/mod.rs", 'M', 2, 0),
        entry("crates/a/src/lib_tests.rs", 'A', 30, 0),
        entry("crates/a/tests/new.rs", 'A', 9, 0),
        entry("docs/x.md", 'A', 3, 0),
    ];
    let declares = |path: &str| path == "crates/a/src/mod.rs";
    let got = split(&entries, &declares);
    assert_eq!(
        got.tests,
        [
            "crates/a/src/lib_tests.rs",
            "crates/a/tests/new.rs",
            "crates/a/src/mod.rs"
        ]
    );
    assert_eq!(got.fix, ["crates/a/src/lib.rs", "docs/x.md"]);
}

#[test]
fn commit_split_without_a_new_test_file_keeps_declarations_with_the_fix() {
    let entries = [
        entry("crates/a/src/mod.rs", 'M', 2, 0),
        entry("crates/a/src/x.rs", 'M', 2, 1),
    ];
    let got = split(&entries, &|_| true);
    assert!(got.tests.is_empty());
    assert_eq!(got.fix.len(), 2);
}

#[test]
fn commit_raw_output_and_numstat_are_read_together() {
    let raw = ":100644 100644 aaa bbb M\0src/a.rs\0:000000 100644 000 ccc A\0img.png\0";
    let numstat = "3\t1\tsrc/a.rs\0-\t-\timg.png\0";
    let entries = raw_entries(raw, numstat).unwrap();
    assert_eq!(entries[0].added, Some(3));
    assert_eq!(entries[0].deleted, Some(1));
    assert_eq!(entries[1].added, None);
    assert_eq!(entries[1].status, 'A');
    assert!(raw_entries(":bad\0x\0", "").is_none());
}
