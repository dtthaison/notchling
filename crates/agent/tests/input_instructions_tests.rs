#![cfg(unix)]
use notchling_agent::instructions::{load, CAP};
use std::fs;

#[test]
fn imports_are_inlined_relative_to_each_file_with_cycles_and_a_five_import_limit() {
    let folder = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = folder.path();
    fs::create_dir(root.join(".git")).unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("CLAUDE.md"), "before\n@sub/a.md\nafter").unwrap();
    fs::write(root.join("sub/a.md"), "depth-1\n@../CLAUDE.md\n@b.md").unwrap();
    for (name, next, depth) in [("b", "c", 2), ("c", "d", 3), ("d", "e", 4), ("e", "f", 5)] {
        fs::write(
            root.join(format!("sub/{name}.md")),
            format!("depth-{depth}\n@{next}.md"),
        )
        .unwrap();
    }
    fs::write(root.join("sub/f.md"), "depth-6").unwrap();
    fs::write(home.path().join("AGENTS.md"), "@home.md").unwrap();
    fs::write(home.path().join("home.md"), "personal").unwrap();

    let got = load(&root.join("sub"), home.path());
    assert!(got
        .text
        .contains("before\ndepth-1\ndepth-2\ndepth-3\ndepth-4\ndepth-5\nafter"));
    assert!(!got.text.contains("depth-6"));
    assert!(got.text.ends_with("personal\n\n"));
    assert_eq!(got.files.len(), 8);
}

#[test]
fn imports_and_cut_note_share_one_utf8_safe_budget() {
    let folder = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = folder.path();
    fs::write(root.join("AGENTS.md"), "@first.md\n@second.md\nend-marker").unwrap();
    fs::write(root.join("first.md"), "a".repeat(CAP / 2)).unwrap();
    fs::write(root.join("second.md"), "界".repeat(CAP / 2)).unwrap();
    let got = load(root, home.path());
    assert!(got.truncated);
    assert_eq!(got.files.len(), 3);
    assert!(got.text.len() <= CAP);
    assert!(got.text.contains('界'));
    assert!(got.text.ends_with("[Instructions cut at 32 KB.]\n"));
    assert!(!got.text.contains("end-marker"));
}

#[cfg(unix)]
#[test]
fn imports_cannot_follow_outside_links_or_traversal_or_read_secrets() {
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = folder.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(folder.path().join("outside.md"), "PARENT DATA").unwrap();
    fs::write(outside.path().join("outside.md"), "LINK DATA").unwrap();
    fs::write(root.join(".env.example"), "ENV DATA").unwrap();
    fs::write(root.join("good.md"), "LOCAL DATA").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("linked")).unwrap();
    std::os::unix::fs::symlink(root.join(".env.example"), root.join("alias.md")).unwrap();
    fs::write(
        root.join("AGENTS.md"),
        "@../outside.md\n@linked/outside.md\n@.env.example\n@alias.md\n@good.md",
    )
    .unwrap();
    let got = load(&root, &root.join("unused-home"));
    assert_eq!(got.files, [root.join("AGENTS.md"), root.join("good.md")]);
    assert_eq!(got.text, "## AGENTS.md\nLOCAL DATA\n\n");
}
