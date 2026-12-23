use super::status::scan;
use super::*;
use crate::sessions::testutil::TempDir;

const TOOL_USE: &str = r#"{"v":1,"t":"assistant","ts":1,"id":"a1","turn":1,"blocks":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":"ls"}}]}"#;
const TOOL_RESULT: &str = r#"{"v":1,"t":"tool_result","ts":1,"call":"c1","content":[{"type":"text","text":"ok"}],"error":false,"ms":1}"#;

fn user(i: usize) -> String {
    format!(r#"{{"v":1,"t":"user","ts":1,"id":"u{i}","text":"x"}}"#)
}

fn meta_line() -> &'static str {
    r#"{"v":1,"t":"meta","ts":1,"id":"s1","cwd":"/w","endpoint":"e","model":"m","mode":"ask"}"#
}

#[test]
fn the_parser_keeps_a_bounded_number_of_items() {
    let mut parser = Parser::new();
    for i in 0..MAX_ITEMS + 10 {
        parser.consume(user(i).as_bytes());
    }
    let items = parser.conversation().items;
    assert!(items.len() <= MAX_ITEMS);
    assert_eq!(
        items.last().map(|i| i.id.clone()),
        Some(format!("u{}", MAX_ITEMS + 9))
    );
}

#[test]
fn an_open_call_still_finishes_after_old_items_are_dropped() {
    let mut parser = Parser::new();
    for i in 0..MAX_ITEMS - 1 {
        parser.consume(user(i).as_bytes());
    }
    parser.consume(TOOL_USE.as_bytes());
    parser.consume(user(MAX_ITEMS).as_bytes());
    assert!(parser.conversation().items.len() <= KEEP_ITEMS + 1);
    parser.consume(TOOL_RESULT.as_bytes());
    let finished = parser
        .conversation()
        .items
        .iter()
        .find_map(|i| match &i.kind {
            ItemKind::Tools(calls) => calls.first().map(|c| c.finished),
            _ => None,
        });
    assert_eq!(finished, Some(true));
}

#[test]
fn ids_stay_unique_across_a_trim() {
    let mut parser = Parser::new();
    for i in 0..MAX_ITEMS + KEEP_ITEMS {
        parser.consume(format!(r#"{{"v":1,"t":"note","ts":1,"text":"n{i}"}}"#).as_bytes());
    }
    let items = parser.conversation().items;
    let ids: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids.len(), items.len());
}

#[test]
fn a_rewritten_transcript_does_not_serve_the_old_meta() {
    let dir = TempDir::new("agent-meta-stamp");
    let first = format!(
        "{}\n{}\n",
        meta_line(),
        r#"{"v":1,"t":"user","ts":2,"id":"u1","text":"first prompt"}"#
    );
    let path = dir.write("a.jsonl", &first);
    let key = path.to_string_lossy().to_string();
    assert_eq!(
        meta(&key).and_then(|m| m.first_prompt).as_deref(),
        Some("first prompt")
    );
    let second = format!(
        "{}\n{}\n",
        meta_line(),
        r#"{"v":1,"t":"user","ts":2,"id":"u1","text":"a different and longer prompt"}"#
    );
    dir.write("a.jsonl", &second);
    assert_eq!(
        meta(&key).and_then(|m| m.first_prompt).as_deref(),
        Some("a different and longer prompt")
    );
}

#[test]
fn the_tail_scan_stops_at_the_length_it_was_given() {
    let dir = TempDir::new("agent-scan-bound");
    let start = "{\"v\":1,\"t\":\"turn_start\",\"ts\":10,\"turn\":1,\"model\":\"m\"}\n";
    let end = "{\"v\":1,\"t\":\"turn_end\",\"ts\":40,\"turn\":1,\"reason\":\"done\"}\n";
    let path = dir.write("a.jsonl", &format!("{start}{end}"));
    let mut file = File::open(&path).expect("open");
    let (bounded, _) = scan(&mut file, 0, start.len() as u64).expect("scan");
    assert!(bounded.turn_open);
    let (whole, _) = scan(&mut file, 0, u64::MAX).expect("scan");
    assert!(!whole.turn_open);
}
