use super::*;
use crate::sessions::testutil::TempDir;
use serde_json::json;

fn words(n: usize) -> String {
    json!({"timestamp": "2026-12-26T07:00:01.000Z", "type": "response_item",
           "payload": {"type": "message", "role": "assistant",
                       "content": [{"type": "output_text",
                                    "text": format!("{n} {}", "long words ".repeat(400))}]}})
    .to_string()
        + "\n"
}

fn all(from: usize, to: usize) -> String {
    (from..to).map(words).collect()
}

fn text(dir: &TempDir, name: &str, body: &str) -> String {
    dir.write(name, body).to_string_lossy().into_owned()
}

#[test]
fn a_conversation_that_goes_on_in_another_file_keeps_its_items() {
    let dir = TempDir::new("codex-moved");
    let head = json!({"timestamp": "2026-12-26T07:00:00.000Z", "type": "session_meta",
                      "payload": {"id": "moved-1", "cwd": "/work/app"}});
    let first = format!("{head}\n{}", all(0, 1_200));
    assert!(first.len() as u64 > crate::transcript::tail::CHAT_TAIL_BYTES);
    let home = text(&dir, "home.jsonl", &first);
    let shown = read(&home).items;
    assert_eq!(latest(&home).items.last(), shown.last());

    let longer = format!("{first}{}", all(1_200, 1_500));
    let lane = text(&dir, "lane.jsonl", &longer);
    goes_on_in(&home, &lane);
    let there = read(&lane).items;
    assert_eq!(there.len(), shown.len() + 300);
    assert!(there[..shown.len()] == shown[..], "the same items first");
    let last = latest(&lane).items.last().cloned();
    assert!(last.as_ref() == there.last(), "the notch says the same");

    std::fs::remove_file(&home).expect("gone");
    let home = text(&dir, "home.jsonl", &longer);
    goes_on_in(&lane, &home);
    assert!(read(&home).items == there, "and back at home");
}

#[test]
fn a_file_nobody_read_changes_nothing() {
    let dir = TempDir::new("codex-moved-new");
    let home = text(&dir, "home.jsonl", &all(0, 3));
    let lane = text(&dir, "lane.jsonl", &all(0, 4));
    goes_on_in(&home, &lane);
    goes_on_in(&home, "nowhere.jsonl");
    assert_eq!(read(&lane).items.len(), 4);
}

#[test]
fn a_conversation_that_went_another_way_is_read_as_one_just_opened() {
    for home_stays in [true, false] {
        let dir = TempDir::new(&format!("codex-moved-apart-{home_stays}"));
        let home = text(&dir, "home.jsonl", &all(0, 1_200));
        assert!(!read(&home).items.is_empty());
        assert!(!latest(&home).items.is_empty());
        let other = all(0, 700) + &all(10_000, 10_520);
        let lane = text(&dir, "lane.jsonl", &other);
        let opened = text(&dir, "opened.jsonl", &other);
        if !home_stays {
            std::fs::remove_file(&home).expect("gone");
        }
        goes_on_in(&home, &lane);
        assert!(read(&lane).items == read(&opened).items, "{home_stays}");
        assert!(latest(&lane).items == latest(&opened).items, "{home_stays}");
    }
}
