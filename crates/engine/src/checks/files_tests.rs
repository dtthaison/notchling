use super::{rebuilt, DiskFiles, Files, MemFiles, MAX_COUNTED, MAX_READ};

#[test]
fn lines_are_counted_past_what_is_read_and_up_to_a_bound() {
    let name = format!("nl-checks-files-lines-{}", std::process::id());
    let root = crate::test_tmp::sweep_at_exit(std::env::temp_dir().join(name));
    std::fs::create_dir_all(&root).unwrap();
    let long = "x\n".repeat(MAX_READ);
    let most = "x".repeat(MAX_COUNTED);
    let over = format!("{most}x");
    for (text, lines) in [
        ("", Some(0)),
        ("a", Some(1)),
        ("a\nb\n\n", Some(3)),
        (long.as_str(), Some(MAX_READ)),
        (most.as_str(), Some(1)),
        (over.as_str(), None),
    ] {
        std::fs::write(root.join("a.rs"), text).unwrap();
        let (disk, mem) = (DiskFiles::new(&root), MemFiles::new(&[("a.rs", text)]));
        assert_eq!(disk.lines("a.rs"), lines, "{} bytes", text.len());
        assert_eq!(mem.lines("a.rs"), lines, "{} bytes", text.len());
    }
    let disk = DiskFiles::new(&root);
    assert_eq!((disk.lines("none.rs"), disk.lines("../a.rs")), (None, None));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_build_output_and_caches_are_made_again() {
    for path in [
        "target/",
        "web/node_modules/",
        "app/.dart_tool/",
        "py/pkg/__pycache__/",
        ".DS_Store",
        "web/.DS_Store",
    ] {
        assert!(rebuilt(path), "{path}");
    }
    for path in [
        "target",
        "node_modules",
        "target/debug/app",
        "src/target/.env",
        "src/target/keys/",
        "web/node_modules/a/index.js",
        ".env",
        ".secrets/",
        ".venv/",
        "dist/",
        "build/notes.md",
        "vendor/",
        "my-target/notes.md",
        "notes.DS_Store",
    ] {
        assert!(!rebuilt(path), "{path}");
    }
}
