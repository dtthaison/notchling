use super::lease::{lock_path, render, Holder};
use super::list::{account_line, account_of, find};
use super::remove::*;
use crate::sessions::testutil::TempDir;
use crate::transcript::agent::Meta;

const A: &str = "5a1b0001-0000-4000-8000-000000000001";
const A_TEXT: &str = include_str!(
    "../../../tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);
const LATER: i64 = 4_000_000_000_000;

fn dead(_: u32) -> bool {
    false
}

fn alive(pid: u32) -> bool {
    pid == 4_194_399
}

fn world() -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = TempDir::new("agent-remove");
    dir.write(&format!("agent/sessions/2026/12/05/{A}.jsonl"), A_TEXT);
    let home = dir.root().join("agent");
    let trash = dir.root().join("trash");
    (dir, home, trash)
}

#[test]
fn an_idle_session_goes_to_the_trash_with_its_folder_and_stale_lock() {
    let (dir, home, trash) = world();
    dir.write(
        &format!("agent/sessions/2026/12/05/{A}/child.jsonl"),
        "{}\n",
    );
    dir.write(
        &format!("agent/run/{A}.lock"),
        &render(Holder {
            pid: 4_194_399,
            start: 1,
        }),
    );
    assert_eq!(
        remove(&home, &trash, &format!("notchling:{A}"), LATER, &dead),
        Ok(())
    );
    assert_eq!(find(&home, A), None);
    assert!(trash.join(format!("{A}.jsonl")).is_file());
    assert!(trash.join(A).join("child.jsonl").is_file());
    assert!(!lock_path(&home, A).exists());
}

#[test]
fn a_session_with_a_live_lock_is_refused_and_kept() {
    let (dir, home, trash) = world();
    dir.write(
        &format!("agent/run/{A}.lock"),
        &render(Holder {
            pid: 4_194_399,
            start: 1,
        }),
    );
    let alive_with_start = |pid: u32| alive(pid);
    assert_eq!(
        remove(&home, &trash, A, LATER, &alive_with_start),
        Err(Refusal::Running)
    );
    assert!(find(&home, A).is_some());
    assert!(!trash.exists());
}

#[test]
fn a_session_written_a_moment_ago_without_a_lock_counts_as_running() {
    let (_dir, home, trash) = world();
    let now = std::fs::metadata(find(&home, A).unwrap())
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert_eq!(remove(&home, &trash, A, now, &dead), Err(Refusal::Running));
}

#[test]
fn an_unknown_or_unsafe_id_is_no_session() {
    let (_dir, home, trash) = world();
    for id in ["notchling:nosuch", "../x", "", "notchling:"] {
        assert_eq!(
            remove(&home, &trash, id, LATER, &dead),
            Err(Refusal::NoSession),
            "{id:?}"
        );
    }
}

#[test]
fn a_name_already_in_the_trash_is_not_overwritten() {
    let (dir, home, trash) = world();
    dir.write(&format!("trash/{A}.jsonl"), "old\n");
    remove(&home, &trash, A, LATER, &dead).unwrap();
    assert_eq!(
        std::fs::read_to_string(trash.join(format!("{A}.jsonl"))).unwrap(),
        "old\n"
    );
    assert!(trash.join(format!("{A}.jsonl 1")).is_file());
}

fn meta(endpoint: &str, host: &str, model: &str) -> Meta {
    Meta {
        endpoint: endpoint.into(),
        host: host.into(),
        model: model.into(),
        ..Meta::default()
    }
}

#[test]
fn the_account_line_is_the_endpoint_and_the_model() {
    assert_eq!(
        account_of(&meta("qwen-gpu", "10.0.0.5", "qwen3.5-9b")).as_deref(),
        Some("qwen-gpu \u{b7} qwen3.5-9b")
    );
    assert_eq!(
        account_of(&meta("local", "box.lan", "m")).as_deref(),
        Some("box.lan \u{b7} m")
    );
    assert_eq!(
        account_of(&meta("local", "", "m")).as_deref(),
        Some("local \u{b7} m")
    );
    assert_eq!(
        account_of(&meta("vault-entry", "", "")).as_deref(),
        Some("vault-entry")
    );
    assert_eq!(account_of(&meta("", "", "")), None);
}

#[test]
fn the_account_line_of_a_fixture_transcript_names_its_endpoint_and_model() {
    let (_dir, home, _trash) = world();
    let path = find(&home, A).unwrap();
    assert_eq!(
        account_line(&path.to_string_lossy()).as_deref(),
        Some("local-qwen \u{b7} qwen3.5-9b")
    );
}

#[test]
fn the_attachments_folder_goes_to_the_trash_with_the_session() {
    let (dir, home, trash) = world();
    dir.write(&format!("agent/attachments/{A}/pic.png"), "png");
    dir.write("agent/attachments/other/pic.png", "keep");
    remove(&home, &trash, A, LATER, &dead).unwrap();
    assert!(trash
        .join(format!("{A} attachments"))
        .join("pic.png")
        .is_file());
    assert!(!home.join("attachments").join(A).exists());
    assert!(home.join("attachments/other/pic.png").is_file());
}

#[test]
fn moving_by_copy_keeps_a_whole_folder_and_removes_the_source() {
    let dir = TempDir::new("agent-move");
    dir.write("from/a.txt", "a");
    dir.write("from/sub/b.txt", "b");
    let from = dir.root().join("from");
    let to = dir.root().join("to");
    assert_eq!(move_into(&from, &to), Ok(()));
    assert!(!from.exists());
    assert_eq!(std::fs::read_to_string(to.join("sub/b.txt")).unwrap(), "b");
}

#[test]
fn a_session_that_ended_asking_with_no_lock_is_not_running() {
    let dir = TempDir::new("agent-asked");
    let id = "5a1b0002-0000-4000-8000-000000000002";
    dir.write(
        &format!("agent/sessions/2026/12/05/{id}.jsonl"),
        include_str!(
            "../../../tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0002-0000-4000-8000-000000000002.jsonl"
        ),
    );
    let home = dir.root().join("agent");
    assert_eq!(is_running(&home, id, LATER, &dead), Some(false));
    assert_eq!(is_running(&home, "nosuch", LATER, &dead), None);
    let trash = dir.root().join("trash");
    assert_eq!(remove(&home, &trash, id, LATER, &dead), Ok(()));
}
