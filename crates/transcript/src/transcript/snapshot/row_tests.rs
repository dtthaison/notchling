use super::*;
use serde_json::{json, Value};

fn prose(seed: usize, chars: usize) -> String {
    let words = format!("part {seed} of the sổ cái ");
    words.chars().cycle().take(chars).collect()
}

fn reply(n: usize) -> String {
    match n % 6 {
        0 => prose(n, 40),
        1 => prose(n, 699),
        2 => prose(n, 1_900),
        3 => format!("{}\n\n{}", prose(n, 900), prose(n + 1, 60)),
        4 => format!("{}\n\n\n{}\n\n ", prose(n, 20), prose(n + 1, 2_000)),
        _ => format!("{}\n\n{}", prose(n, 5_000), prose(n + 1, 1_200)),
    }
}

fn line(kind: &str, content: Value) -> Vec<u8> {
    json!({"type": kind, "message": {"role": kind, "content": content}})
        .to_string()
        .into_bytes()
}

fn call(n: usize) -> Vec<u8> {
    let input = json!({"command": format!("cargo test part{n}")});
    let call = json!({"type": "tool_use", "id": format!("t{n}"), "name": "Bash", "input": input});
    line("assistant", json!([call]))
}

fn ask(n: usize) -> Vec<u8> {
    let input = json!({"questions": [{"question": format!("Which {n}?"), "header": "Pick",
        "options": [{"label": "a", "description": "the first"}, {"label": "b"}]}]});
    let id = format!("q{n}");
    line(
        "assistant",
        json!([{"type": "tool_use", "id": id, "name": "AskUserQuestion", "input": input}]),
    )
}

fn answered(n: usize) -> Vec<u8> {
    let id = format!("q{n}");
    line(
        "user",
        json!([{"type": "tool_result", "tool_use_id": id, "content": "a"}]),
    )
}

fn conversation() -> Vec<Vec<u8>> {
    let mut lines = vec![call(0), line("user", json!("Begin"))];
    let mut dice = 7usize;
    for n in 0..900 {
        dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        lines.push(match (dice >> 9) % 9 {
            0 | 1 => line("user", json!(prose(n, 20 + dice % 800))),
            2..=4 => line("assistant", json!([{"type": "text", "text": reply(n)}])),
            5 => ask(n),
            6 => answered(n.saturating_sub(1)),
            _ => call(n),
        });
    }
    for n in 0..30 {
        lines.push(call(n));
        lines.push(line("user", json!(format!("And then {n}"))));
    }
    lines
}

fn seen(text: &str) -> String {
    let line = text.replace('\n', " ").trim().to_owned();
    let head: String = line.chars().take(HEAD_CHARS).collect();
    head.trim_end().to_owned()
}

fn end_shown(text: &str) -> String {
    let paragraph = text.rsplit("\n\n").find(|p| !p.trim().is_empty());
    paragraph
        .unwrap_or(text)
        .chars()
        .take(PARAGRAPH_CHARS)
        .collect()
}

#[test]
fn a_row_says_after_every_line_what_the_whole_snapshot_says() {
    let mut whole = SnapshotParser::default();
    let mut brief = RowParser::default();
    let (mut out_of_sight, mut questions) = (0, 0);
    for (n, line) in conversation().iter().enumerate() {
        whole.consume(line);
        brief.consume(line);
        let (shown, row) = (whole.snapshot(), brief.row());
        assert_eq!(row.last_reply().map(seen), shown.last_reply().map(seen));
        assert_eq!(
            row.last_reply().map(end_shown),
            shown.last_reply().map(end_shown),
            "line {n}"
        );
        assert_eq!(
            row.last_prompt.as_deref().map(seen),
            shown.last_prompt.as_deref().map(seen)
        );
        assert_eq!(row.activity, shown.activity);
        assert_eq!(row.question, shown.question);
        assert_eq!(row.lines.is_empty(), shown.lines.is_empty());
        assert!(row.brief && !shown.brief);
        out_of_sight += usize::from(n > 900 && shown.last_reply().is_none());
        questions += usize::from(shown.question.is_some());
    }
    assert!(out_of_sight > 0, "a reply 40 messages back isn't shown");
    assert!(questions > 0);
}

#[test]
fn a_row_and_its_parser_keep_little_of_a_long_conversation() {
    let mut brief = RowParser::default();
    for line in conversation() {
        brief.consume(&line);
        let kept: usize = brief
            .parser
            .messages
            .iter()
            .map(|(_, t)| t.capacity())
            .sum();
        assert!(brief.parser.messages.len() <= 2);
        assert!(kept < 64_000, "{kept} bytes of text");
        let row = Arc::new(brief.row());
        assert!(row.lines.len() <= 3);
        assert!(row_bytes(&row) < 4_000, "{} bytes", row_bytes(&row));
    }
}

#[test]
fn a_long_prompt_is_cut_and_gives_its_room_back() {
    let mut brief = RowParser::default();
    brief.consume(&line("user", json!(prose(1, 60_000))));
    brief.consume(&line("user", json!("and more")));
    let prompt = brief.parser.last_prompt.clone().unwrap_or_default();
    assert_eq!(prompt.chars().count(), HEAD_CHARS);
    assert!(brief.parser.messages[0].1.capacity() < 4 * HEAD_CHARS);
}

fn numbered(from: usize, chars: usize) -> String {
    let words = (from..).flat_map(|n| format!("{n:05} ").into_bytes());
    words.take(chars).map(char::from).collect()
}

#[test]
fn a_long_reply_is_kept_with_no_word_twice() {
    let one = numbered(0, 5_000);
    let mut replies = vec![
        format!("{one}\n\n\n \n\n"),
        format!("{}\n\n{}", numbered(0, 1_200), numbered(1_000, 30)),
        format!("{}\n\n{}", numbered(0, 30), " ".repeat(900)),
        one,
    ];
    for begins in [20, 150, 297, 298, 299, 300, 301, 302, 650, 2_000] {
        let last = numbered(1_000, 900);
        replies.push(format!("{}\n\n{last}", numbered(0, begins)));
    }
    for reply in replies {
        let mut kept = reply.clone();
        shorten(&mut kept);
        let mut words: Vec<&str> = kept.split_whitespace().filter(|w| w.len() == 5).collect();
        let all = words.len();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), all, "{kept:?}");
        assert_eq!(seen(&kept), seen(&reply));
        assert_eq!(end_shown(&kept), end_shown(&reply));
        assert!(kept.chars().count() <= HEAD_CHARS + 2 + PARAGRAPH_CHARS);
    }
}

#[test]
fn a_long_reply_takes_no_more_room_than_its_words() {
    let mut brief = RowParser::default();
    for n in 0..12 {
        let text = json!([{"type": "text", "text": reply(n)}]);
        brief.consume(&line("assistant", text));
        for line in brief.row().lines {
            assert_eq!(line.text.capacity(), line.text.len(), "reply {n}");
        }
    }
}
