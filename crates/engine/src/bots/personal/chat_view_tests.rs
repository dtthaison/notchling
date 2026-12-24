use super::chat_view::{
    cached, chats, conversation_file, parse_row, read, read_file, segments, transcript,
    transcript_of,
};
use super::turn_log::IDLE_MS;
use crate::transcript::model::ItemKind;

fn temp_dir() -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-chat-view-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn line(id: &str, text: &str, state: &str, started: i64, reply: &str) -> String {
    serde_json::json!({
        "id": id,
        "text": text,
        "sent": "owner",
        "phase": "after-accept",
        "state": state,
        "active": !reply.is_empty(),
        "reply": reply,
        "started": started,
        "ended": started + 10,
        "configHash": "h",
        "soulVersion": 1,
        "note": if id == "t2" { Some("rebuilt") } else { None },
    })
    .to_string()
}

fn cut(at: i64) -> String {
    serde_json::json!({ "newChat": at }).to_string()
}

#[test]
fn new_chat_and_a_day_of_quiet_split_the_turns_into_conversations() {
    let text = [
        line("t1", "first", "answered", 1_000, "one"),
        line("t2", "second", "answered", 2_000, "two"),
        cut(3_000),
        line("t3", "third", "answered", 4_000, "three"),
        line("t4", "fourth", "answered", 4_000 + IDLE_MS + 20, "four"),
    ]
    .join("\n");
    let (turns, cuts) = read(&text);
    assert_eq!(turns.len(), 4);
    assert_eq!(cuts, vec![2]);
    assert_eq!(segments(&turns, &cuts), vec![(0, 2), (2, 3), (3, 4)]);
}

#[cfg(unix)]
fn own_work() -> std::time::Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the call only fills the timespec it is given.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
    assert_eq!(read, 0);
    std::time::Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

#[cfg(not(unix))]
fn own_work() -> std::time::Duration {
    std::time::Duration::ZERO
}

#[test]
fn a_long_history_of_updates_reads_in_one_pass_with_the_latest_line_winning() {
    let n = 30_000;
    let mut lines: Vec<String> = (0..n)
        .map(|i| line(&format!("x{i}"), "q", "running", i as i64, ""))
        .collect();
    lines.extend((0..n).map(|i| line(&format!("x{i}"), "q", "answered", i as i64, "done")));
    let text = lines.join("\n");
    let begun = own_work();
    let (turns, _) = read(&text);
    let took = own_work() - begun;
    assert_eq!(turns.len(), n);
    assert_eq!(turns[0].id, "x0");
    assert_eq!(turns[n - 1].id, format!("x{}", n - 1));
    assert!(turns.iter().all(|t| t.reply == "done"));
    assert!(took < std::time::Duration::from_secs(4), "{took:?}");
}

#[test]
fn a_conversation_reads_as_chat_items_with_its_notes() {
    let text = [
        line("t1", "hello", "answered", 1_000, "hi"),
        line("t2", "again", "running", 2_000, ""),
    ]
    .join("\n");
    let (turns, _) = read(&text);
    let notes = |t: &super::turn_log::Turn| -> Vec<String> {
        t.note.iter().map(|n| format!("note {n}")).collect()
    };
    let got = transcript(&turns, &notes);
    let kinds: Vec<&ItemKind> = got.items.iter().map(|i| &i.kind).collect();
    assert!(matches!(kinds[0], ItemKind::User { text, .. } if text == "hello"));
    assert!(matches!(kinds[1], ItemKind::Assistant { text } if text == "hi"));
    assert!(matches!(kinds[2], ItemKind::User { text, .. } if text == "again"));
    assert!(matches!(kinds[3], ItemKind::Notice { text, .. } if text == "note rebuilt"));
    assert_eq!(kinds.len(), 4);
    assert_eq!(got.turn_start, Some(2.0));
}

#[test]
fn bot_conversations_are_listed_from_the_history_folder_newest_first() {
    let dir = temp_dir();
    let path = conversation_file(&dir, "personal", "wren");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = [
        line("t1", "old question\nmore", "answered", 1_000, "a"),
        cut(2_000),
        line("t2", "new question", "answered", 3_000, "b"),
    ]
    .join("\n");
    std::fs::write(&path, text).unwrap();
    let got = chats(&dir, 3_100);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].title, "new question");
    assert!(got[0].current);
    assert_eq!(got[1].title, "old question");
    assert!(!got[1].current);
    let row = parse_row(&got[1].row_id()).unwrap();
    assert_eq!(
        (row.organization.as_str(), row.bot.as_str(), row.from),
        ("personal", "wren", 0)
    );
    let old = transcript_of(&row, &path, &|_| Vec::new());
    assert_eq!(old.items.len(), 2);
    assert!(parse_row("bot:personal/wren").is_none());
    assert!(parse_row("codex:abc").is_none());
}

#[test]
fn a_new_chat_with_no_turn_yet_leaves_no_conversation_current() {
    let dir = temp_dir();
    let path = conversation_file(&dir, "personal", "wren");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        [line("t1", "q", "answered", 1_000, "a"), cut(1_500)].join("\n"),
    )
    .unwrap();
    let got = chats(&dir, 2_000);
    assert_eq!(got.len(), 1);
    assert!(!got[0].current);
}

#[test]
fn an_unchanged_history_file_is_not_read_again() {
    let dir = temp_dir();
    let path = dir.join("turns.jsonl");
    std::fs::write(&path, line("t1", "first", "answered", 1_000, "one")).expect("write");
    let first = read_file(&path).expect("read");
    let again = read_file(&path).expect("read");
    assert!(std::sync::Arc::ptr_eq(&first, &again));
    let more = [
        line("t1", "first", "answered", 1_000, "one"),
        line("t2", "second", "answered", 2_000, "two"),
    ]
    .join("\n");
    std::fs::write(&path, more).expect("write");
    let changed = read_file(&path).expect("read");
    assert!(!std::sync::Arc::ptr_eq(&first, &changed));
    assert_eq!(changed.0.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_removed_history_leaves_the_cache() {
    let dir = temp_dir();
    let gone = dir.join("gone.jsonl");
    let kept = dir.join("kept.jsonl");
    std::fs::write(&gone, line("t1", "first", "answered", 1_000, "one")).expect("write");
    std::fs::write(&kept, line("t1", "first", "answered", 1_000, "one")).expect("write");
    read_file(&gone).expect("read");
    read_file(&kept).expect("read");
    assert!(cached(&gone));
    std::fs::remove_file(&gone).expect("remove");
    std::fs::write(
        &kept,
        [
            line("t1", "first", "answered", 1_000, "one"),
            line("t2", "second", "answered", 2_000, "two"),
        ]
        .join("\n"),
    )
    .expect("write");
    read_file(&kept).expect("read");
    assert!(!cached(&gone));
    assert!(cached(&kept));
    std::fs::remove_file(&kept).expect("remove");
    assert!(read_file(&kept).is_none());
    assert!(!cached(&kept));
    let _ = std::fs::remove_dir_all(&dir);
}
