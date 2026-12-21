use super::*;
use notchling_engine::contract::transcripts::sourced;
use notchling_engine::sessions::testutil::TempDir;

const SAID: &str = "No, I told you: commands go in fenced blocks.";

fn exchange(session: &str, uuid: &str, minute: u32) -> String {
    let reply = json!({"type": "assistant", "uuid": format!("{uuid}-reply"), "sessionId": session,
        "timestamp": format!("2026-12-01T10:{minute:02}:00.000Z"),
        "message": {"role": "assistant", "content": [{"type": "text", "text": "Run `cargo test` to check."}]}});
    let said = json!({"type": "user", "uuid": uuid, "sessionId": session,
        "timestamp": format!("2026-12-01T10:{minute:02}:30.000Z"),
        "message": {"role": "user", "content": SAID}});
    format!("{reply}\n{said}\n")
}

fn read(row: &str, path: &Path) -> Conversation {
    sourced(row, &path.to_string_lossy()).expect("a Claude transcript is readable")
}

fn ids(row: &str, path: &Path) -> Vec<String> {
    candidates(row, &read(row, path))
        .into_iter()
        .map(|c| c.id)
        .collect()
}

fn hour_after(conversation: &Conversation) -> i64 {
    let last = conversation
        .items
        .iter()
        .filter_map(|i| i.date)
        .fold(0.0, f64::max);
    (last * 1000.0) as i64 + 3_600_000
}

#[test]
fn two_claude_transcripts_with_the_same_words_keep_their_own_ids() {
    let dir = TempDir::new("corrections-two-claude");
    let a = dir.write("p/aaaa.jsonl", &exchange("aaaa", "uuid-1", 1));
    let b = dir.write("p/bbbb.jsonl", &exchange("bbbb", "uuid-2", 1));
    let ids_a = ids("aaaa", &a);
    let ids_b = ids("bbbb", &b);
    assert_eq!(ids_a.len(), 1);
    assert_eq!(ids_b.len(), 1);
    assert_ne!(ids_a, ids_b);
    assert_eq!(ids("aaaa", &a), ids_a);
    let user = read("aaaa", &a)
        .items
        .into_iter()
        .find(|i| matches!(i.kind, ItemKind::User { .. }))
        .expect("a user message");
    assert_eq!(user.id, "aaaa/uuid-1");
    let longer = dir.write(
        "p/cccc.jsonl",
        &(exchange("aaaa", "uuid-0", 0) + &exchange("aaaa", "uuid-1", 1)),
    );
    let ids_longer = ids("cccc", &longer);
    assert_eq!(ids_longer.len(), 2);
    assert_eq!(ids_longer[1], ids_a[0]);
}

#[test]
fn a_joined_continued_session_counts_an_earlier_message_once() {
    let dir = TempDir::new("corrections-joined");
    let moved = json!({"type": "continued-in", "timestamp": "2026-12-01T10:05:00.000Z",
        "sessionId": "aaaa", "continuedInSessionId": "bbbb"});
    let a = dir.write(
        "p/aaaa.jsonl",
        &(exchange("aaaa", "uuid-1", 1) + &format!("{moved}\n")),
    );
    let b = dir.write("p/bbbb.jsonl", "");
    let own = read("aaaa", &a);
    let joined = read("bbbb", &b);
    assert!(
        joined.items.iter().any(|i| i.id == "aaaa/uuid-1"),
        "{:?}",
        joined.items
    );
    let own_ids: Vec<String> = candidates("aaaa", &own).into_iter().map(|c| c.id).collect();
    let joined_ids: Vec<String> = candidates("bbbb", &joined)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(own_ids.len(), 1);
    assert_eq!(joined_ids, own_ids);
    let store = temp("joined-store");
    turn_on(&store);
    let now = hour_after(&own);
    let chats = FakeChats::new(vec![("aaaa", own), ("bbbb", joined)]);
    let classifier = FakeClassifier::default();
    assert_eq!(scan(&store, &chats, &classifier, now).read, 1);
    assert_eq!(scan(&store, &chats, &classifier, now + 1).read, 0);
}

#[test]
fn words_after_auth_schemes_names_and_urls_are_masked() {
    for paste in [
        "No, send Bearer ab1 instead",
        "No, the header is Basic dXNlcjpwYXNz now",
        "No, clone https://me:pa55@example.com/repo.git instead",
        "No, use postgres://admin:x@db.local:5432/app here",
        "No, my pin is 4321",
        "No, the passphrase for prod is correcthorse",
        "No, the token for the staging box is q9z",
        "No, use password tiger7",
        "No, the secret = abc",
    ] {
        assert!(looks_like_paste(paste), "{paste}");
        assert!(!looks_like_correction(paste), "{paste}");
    }
    for fine in [
        "No, the key is broken.",
        "No, the key point is tests.",
        "No, the token budget is too small.",
        "No, keep it basic please.",
        "No, the password field is empty.",
        "No, use the key for the cache.",
        "No, read https://example.com/docs first.",
    ] {
        assert!(!looks_like_paste(fine), "{fine}");
    }
    let redacted = redact("Clone https://me:pa55@example.com/repo.git with Bearer ab1 now.");
    assert!(!redacted.contains("pa55"), "{redacted}");
    assert!(!redacted.contains("me:"), "{redacted}");
    assert!(!redacted.contains("ab1"), "{redacted}");
    assert!(
        redacted.contains("https://…@example.com/repo.git"),
        "{redacted}"
    );
    assert!(redacted.contains("now."), "{redacted}");
    assert_eq!(
        masked_url("ssh://git@host/x").as_deref(),
        Some("ssh://…@host/x")
    );
    assert_eq!(masked_url("https://example.com/a@b"), None);
    let far = "No, the token we set up on the box is zq7";
    assert!(!looks_like_paste(far), "{far}");
    const { assert!(NAME_REACH >= 4) };
}

#[test]
fn ing_and_ed_forms_after_long_vowels_and_doubled_e_map_to_one_form() {
    for (form, words) in [
        ("edit", &["edit", "editing", "edited", "edits"][..]),
        ("wait", &["wait", "waiting", "waited", "waits"][..]),
        ("break", &["break", "breaking", "breaks"][..]),
        ("speak", &["speak", "speaking", "speaks"][..]),
        (
            "proceed",
            &["proceed", "proceeding", "proceeds", "proceeded"][..],
        ),
        ("need", &["need", "needing", "needs", "needed"][..]),
        ("meet", &["meet", "meeting", "meets"][..]),
        ("write", &["write", "writing", "writes"][..]),
        ("make", &["make", "making", "makes"][..]),
        ("take", &["take", "taking", "takes"][..]),
    ] {
        for word in words {
            assert_eq!(stem(word), form, "{word}");
        }
    }
}
