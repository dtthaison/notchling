use super::landed::{landed, Landed};
use std::path::PathBuf;

fn file(name: &str, lines: &[&str]) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("nl-landed-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.jsonl");
    std::fs::write(&path, lines.join("\n")).unwrap();
    let text = path.to_string_lossy().into_owned();
    (dir, text)
}

const META: &str = r#"{"t":"meta","id":"a"}"#;
const QUEUED: &str =
    r#"{"t":"queued","id":"q1","text":"hi","delivery":"queue","source":"chat","outbox":"ob-1"}"#;
const USER: &str = r#"{"t":"user","id":"q1","text":"hi","source":"chat","outbox":"ob-1"}"#;
const DROPPED: &str = r#"{"t":"dropped","id":"q1","reason":"taken back"}"#;

#[test]
fn a_missing_file_or_line_has_not_landed() {
    assert_eq!(landed("/nonexistent/x.jsonl", "ob-1"), Landed::No);
    let (dir, path) = file("none", &[META, USER]);
    assert_eq!(landed(&path, "ob-2"), Landed::No);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_queued_line_is_queued_and_a_user_line_is_taken() {
    let (dir, path) = file("queued", &[META, QUEUED]);
    assert_eq!(landed(&path, "ob-1"), Landed::Queued);
    std::fs::remove_dir_all(dir).unwrap();
    let (dir, path) = file("taken", &[META, QUEUED, USER]);
    assert_eq!(landed(&path, "ob-1"), Landed::Taken);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_dropped_queued_line_is_dropped() {
    let (dir, path) = file("dropped", &[META, QUEUED, DROPPED]);
    assert_eq!(landed(&path, "ob-1"), Landed::Dropped);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_resent_outbox_id_after_a_drop_is_queued_again() {
    let resent = r#"{"t":"queued","id":"q2","text":"hi","delivery":"queue","source":"chat","outbox":"ob-1"}"#;
    let (dir, path) = file("resent", &[META, QUEUED, DROPPED, resent]);
    assert_eq!(landed(&path, "ob-1"), Landed::Queued);
    std::fs::remove_dir_all(dir).unwrap();
    let dropped_again = r#"{"t":"dropped","id":"q2","reason":"taken back"}"#;
    let (dir, path) = file(
        "resent-dropped",
        &[META, QUEUED, DROPPED, resent, dropped_again],
    );
    assert_eq!(landed(&path, "ob-1"), Landed::Dropped);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_queued_line_whose_host_died_is_lost() {
    let gone = r#"{"t":"dropped","id":"q1","reason":"host_gone"}"#;
    let (dir, path) = file("lost", &[META, QUEUED, gone]);
    assert_eq!(landed(&path, "ob-1"), Landed::Lost);
    std::fs::remove_dir_all(dir).unwrap();
}
