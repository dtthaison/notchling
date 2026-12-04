#![cfg(unix)]
use super::read::{Read, PAGE_BYTES, PAGE_LINES};
use super::write::Write;
use super::{Tool, ToolContext};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn ctx(dir: &std::path::Path) -> ToolContext {
    ToolContext::new(
        dir.canonicalize().unwrap(),
        Arc::new(AtomicBool::new(false)),
    )
}

fn read(c: &ToolContext, input: Value) -> super::ToolOutput {
    Read.run(&input, c)
}

fn write(c: &ToolContext, path: &str, content: &str) -> super::ToolOutput {
    Write.run(&json!({"file_path": path, "content": content}), c)
}

#[test]
fn read_numbers_lines_and_pages_by_line_count() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    let body: String = (1..=2500).map(|i| format!("l{i}\n")).collect();
    std::fs::write(c.cwd.join("big.txt"), &body).unwrap();
    let first = read(&c, json!({"file_path": "big.txt"}));
    assert!(!first.is_error);
    assert!(first.content.starts_with("     1\tl1\n"));
    assert!(first
        .content
        .contains(&format!("{:>6}\tl{PAGE_LINES}", PAGE_LINES)));
    assert!(first.content.ends_with(&format!(
        "[lines 1-{PAGE_LINES} of 2500; read on with offset {}]",
        PAGE_LINES + 1
    )));
    let next = read(&c, json!({"file_path": "big.txt", "offset": 2001}));
    assert!(next.content.starts_with("  2001\tl2001\n"));
    assert!(next.content.ends_with("2500\tl2500"));
    let few = read(&c, json!({"file_path": "big.txt", "offset": 5, "limit": 2}));
    assert_eq!(
        few.content,
        "     5\tl5\n     6\tl6\n[lines 5-6 of 2500; read on with offset 7]"
    );
}

#[test]
fn read_pages_by_bytes_and_cuts_a_very_long_line() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    let line = "x".repeat(900);
    let body: String = (0..200).map(|_| format!("{line}\n")).collect();
    std::fs::write(c.cwd.join("wide.txt"), body).unwrap();
    let out = read(&c, json!({"file_path": "wide.txt"}));
    assert!(out.content.len() <= PAGE_BYTES + 200);
    assert!(out.content.contains("read on with offset"));
    std::fs::write(c.cwd.join("one.txt"), "y".repeat(5000)).unwrap();
    let one = read(&c, json!({"file_path": "one.txt"}));
    assert!(one.content.contains("[line cut]"));
    assert!(one.content.len() < 2100);
}

#[test]
fn read_lists_a_folder_refuses_images_binaries_and_bad_offsets() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    std::fs::create_dir(c.cwd.join("sub")).unwrap();
    std::fs::write(c.cwd.join("a.txt"), "a\n").unwrap();
    std::fs::write(c.cwd.join("p.PNG"), [1u8, 2, 3]).unwrap();
    std::fs::write(c.cwd.join("b.bin"), [0u8, 1, 2]).unwrap();
    std::fs::write(c.cwd.join("e.txt"), "").unwrap();
    let list = read(&c, json!({"file_path": "."}));
    assert_eq!(list.content, "a.txt\nb.bin\ne.txt\np.PNG\nsub/");
    assert!(read(&c, json!({"file_path": "p.PNG"})).is_error);
    assert!(read(&c, json!({"file_path": "b.bin"}))
        .content
        .contains("binary"));
    assert_eq!(
        read(&c, json!({"file_path": "e.txt"})).content,
        "[the file is empty]"
    );
    assert!(read(&c, json!({"file_path": "a.txt", "offset": 9})).is_error);
    assert!(read(&c, json!({"file_path": "missing"})).is_error);
    assert!(read(&c, json!({})).is_error);
}

#[test]
fn write_creates_a_new_file_and_its_folders() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    let out = write(&c, "deep/er/new.txt", "one\ntwo\n");
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.starts_with("Created ") && out.content.contains("(2 lines)"));
    assert_eq!(
        std::fs::read_to_string(c.cwd.join("deep/er/new.txt")).unwrap(),
        "one\ntwo\n"
    );
}

#[test]
fn write_over_an_existing_file_needs_a_read_and_no_change_since() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    let file = c.cwd.join("f.txt");
    std::fs::write(&file, "old\n").unwrap();
    let refused = write(&c, "f.txt", "new\n");
    assert!(refused.is_error && refused.content.contains("Read it first"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "old\n");
    read(&c, json!({"file_path": "f.txt"}));
    std::fs::write(&file, "changed elsewhere\n").unwrap();
    let stale = write(&c, "f.txt", "new\n");
    assert!(stale.is_error && stale.content.contains("changed since"));
    read(&c, json!({"file_path": "f.txt"}));
    let ok = write(&c, "f.txt", "new\n");
    assert!(!ok.is_error && ok.content.starts_with("Updated "));
    let again = write(&c, "f.txt", "newer\n");
    assert!(!again.is_error, "a write counts as a read of what it wrote");
}

#[test]
fn write_refuses_a_folder_and_a_path_outside() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    let mut roots_only = ToolContext::new(c.cwd.clone(), c.cancel.clone());
    roots_only.roots = vec![c.cwd.clone()];
    std::fs::create_dir(c.cwd.join("d")).unwrap();
    assert!(write(&roots_only, "d", "x").is_error);
    let outside = write(&roots_only, "../escape.txt", "x");
    assert!(outside.is_error && outside.content.contains("outside"));
    assert!(!c.cwd.parent().unwrap().join("escape.txt").exists());
}

#[test]
fn read_refuses_pipes_and_files_over_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let c = ctx(dir.path());
    let huge = c.cwd.join("huge.bin");
    let file = std::fs::File::create(&huge).unwrap();
    file.set_len(super::read::FILE_MAX + 1).unwrap();
    let out = read(&c, json!({"file_path": "huge.bin"}));
    assert!(
        out.is_error && out.content.contains("256 MiB"),
        "{}",
        out.content
    );
    let fifo = c.cwd.join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if made {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx2 = ToolContext::new(c.cwd.clone(), Arc::new(AtomicBool::new(false)));
        std::thread::spawn(move || {
            let _ = tx.send(read(&ctx2, json!({"file_path": "pipe"})));
        });
        let out = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(out.is_error && out.content.contains("not a regular file"));
    }
}

#[test]
fn the_shared_temp_folder_is_not_inside_the_roots() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("x.txt"), "secret").unwrap();
    let c = ctx(dir.path());
    let out = read(
        &c,
        json!({"file_path": other.path().join("x.txt").display().to_string()}),
    );
    assert!(
        out.is_error && out.content.contains("outside"),
        "{}",
        out.content
    );
}
