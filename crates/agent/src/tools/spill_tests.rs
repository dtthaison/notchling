#![cfg(unix)]
use super::spill::{cap, fits, MAX_BYTES, MAX_LINES};

#[test]
fn small_output_passes_through() {
    let dir = tempfile::tempdir().unwrap();
    assert!(fits("short"));
    assert!(cap("short", "c1", dir.path()).is_none());
    assert!(!dir.path().join("c1.txt").exists());
}

#[test]
fn too_many_lines_keeps_head_and_tail_and_spills_everything() {
    let dir = tempfile::tempdir().unwrap();
    let text: String = (1..=5000).map(|i| format!("line {i}\n")).collect();
    let capped = cap(&text, "call-1", dir.path()).unwrap();
    let path = capped.spill.clone().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(capped.text.starts_with("line 1\nline 2\n"));
    assert!(capped.text.ends_with("line 5000\n"));
    assert!(capped.text.contains(&path.display().to_string()));
    assert!(capped.text.contains("bytes cut here"));
    assert!(capped.text.lines().count() <= MAX_LINES + 2);
    assert!(capped.text.len() <= MAX_BYTES + 400);
}

#[test]
fn one_huge_line_is_cut_on_a_character_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let text = "é".repeat(MAX_BYTES);
    let capped = cap(&text, "c/2", dir.path()).unwrap();
    assert!(capped.text.starts_with('é') && capped.text.ends_with('é'));
    assert!(capped.text.len() <= MAX_BYTES + 400);
    let path = capped.spill.unwrap();
    assert_eq!(path.file_name().unwrap(), "c_2.txt");
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}

#[test]
fn a_spill_that_cannot_be_saved_still_cuts() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-folder");
    std::fs::write(&file, "x").unwrap();
    let text = "a\n".repeat(MAX_LINES + 10);
    let capped = cap(&text, "c", &file.join("sub")).unwrap();
    assert!(capped.spill.is_none());
    assert!(capped.text.contains("couldn't be saved"));
}

#[cfg(unix)]
#[test]
fn the_spill_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let text = "a\n".repeat(MAX_LINES + 10);
    let path = cap(&text, "c", dir.path()).unwrap().spill.unwrap();
    assert_eq!(
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[cfg(unix)]
#[test]
fn the_spill_folder_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("nl-agent-spill-x");
    let text = "line\n".repeat(5000);
    let capped = cap(&text, "c1", &dir).unwrap();
    assert!(capped.spill.is_some());
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}
