use super::*;
use crate::sessions::testutil::TempDir;

fn line(t: &str, ts: i64, rest: &str) -> String {
    let rest = if rest.is_empty() {
        String::new()
    } else {
        format!(",{rest}")
    };
    format!("{{\"v\":1,\"t\":\"{t}\",\"ts\":{ts}{rest}}}\n")
}

fn tail_of(dir: &TempDir, name: &str, lines: &[String]) -> Tail {
    let path = dir.write(name, &lines.concat());
    tail(&path.to_string_lossy())
}

fn start() -> String {
    line("turn_start", 10, "\"turn\":1,\"model\":\"m\"")
}

fn waiting(call: &str) -> String {
    line(
        "permission",
        20,
        &format!("\"call\":\"{call}\",\"tool\":\"Bash\",\"state\":\"waiting\",\"by\":\"terminal\""),
    )
}

fn answered(call: &str) -> String {
    line(
        "permission",
        30,
        &format!("\"call\":\"{call}\",\"tool\":\"Bash\",\"state\":\"allow\",\"by\":\"terminal\""),
    )
}

fn end(reason: &str) -> String {
    line(
        "turn_end",
        40,
        &format!("\"turn\":1,\"reason\":\"{reason}\""),
    )
}

#[test]
fn a_turn_without_an_end_is_open() {
    let dir = TempDir::new("agent-open");
    let t = tail_of(&dir, "a.jsonl", &[start()]);
    assert!(t.turn_open);
    assert_eq!(t.waiting, None);
    assert_eq!(state(&t, true), State::Working);
    assert_eq!(state(&t, false), State::Stopped);
}

#[test]
fn a_waiting_permission_needs_you_until_it_is_answered() {
    let dir = TempDir::new("agent-wait");
    let t = tail_of(&dir, "a.jsonl", &[start(), waiting("c1")]);
    assert_eq!(t.waiting.as_deref(), Some("Bash"));
    assert_eq!(state(&t, true), State::NeedsYou);
    assert_eq!(state(&t, false), State::Stopped);
    let t = tail_of(&dir, "b.jsonl", &[start(), waiting("c1"), answered("c1")]);
    assert_eq!(t.waiting, None);
    assert_eq!(state(&t, true), State::Working);
}

#[test]
fn only_the_last_line_of_each_call_counts() {
    let dir = TempDir::new("agent-calls");
    let t = tail_of(
        &dir,
        "a.jsonl",
        &[start(), waiting("c1"), answered("c1"), waiting("c2")],
    );
    assert_eq!(state(&t, true), State::NeedsYou);
    let result = line(
        "tool_result",
        50,
        "\"call\":\"c2\",\"content\":[],\"error\":false,\"ms\":1",
    );
    let t = tail_of(
        &dir,
        "b.jsonl",
        &[
            start(),
            waiting("c1"),
            answered("c1"),
            waiting("c2"),
            result,
        ],
    );
    assert_eq!(state(&t, true), State::Working);
}

#[test]
fn a_finished_turn_is_idle_whoever_holds_the_lease() {
    let dir = TempDir::new("agent-done");
    let t = tail_of(&dir, "a.jsonl", &[start(), waiting("c1"), end("done")]);
    assert!(!t.turn_open);
    assert_eq!(t.waiting, None);
    for lease in [true, false] {
        assert_eq!(state(&t, lease), State::Idle);
    }
    let t = tail_of(&dir, "b.jsonl", &[start(), end("interrupted")]);
    assert_eq!(state(&t, false), State::Idle);
}

#[test]
fn a_turn_that_ended_to_ask_needs_you_until_the_next_turn_starts() {
    let dir = TempDir::new("agent-ask");
    let t = tail_of(&dir, "a.jsonl", &[start(), end("ask")]);
    assert!(t.asked);
    assert_eq!(state(&t, false), State::NeedsYou);
    let t = tail_of(&dir, "b.jsonl", &[start(), end("ask"), start()]);
    assert!(!t.asked);
    assert_eq!(state(&t, true), State::Working);
}

#[test]
fn an_empty_or_missing_file_is_idle() {
    let dir = TempDir::new("agent-empty");
    let t = tail_of(&dir, "a.jsonl", &[]);
    assert_eq!(state(&t, false), State::Idle);
    assert_eq!(tail("/definitely/not/here.jsonl"), Tail::default());
}

#[test]
fn the_latest_title_and_time_are_kept() {
    let dir = TempDir::new("agent-title");
    let t = tail_of(
        &dir,
        "a.jsonl",
        &[
            line("title", 5, "\"text\":\"First\""),
            end("done"),
            line("title", 60, "\"text\":\"Second\""),
        ],
    );
    assert_eq!(t.title.as_deref(), Some("Second"));
    assert_eq!(t.last_ts, 60);
}

#[test]
fn a_long_turn_is_still_open_when_its_start_is_far_back() {
    let dir = TempDir::new("agent-long");
    let filler = "x".repeat(2_000);
    let mut lines = vec![start()];
    for n in 0..400 {
        lines.push(line(
            "assistant",
            100 + n,
            &format!("\"id\":\"a{n}\",\"turn\":1,\"blocks\":[{{\"type\":\"text\",\"text\":\"{filler}\"}}]"),
        ));
    }
    let t = tail_of(&dir, "a.jsonl", &lines);
    assert!(t.turn_open, "start is beyond the first window");
    let mut done = lines.clone();
    done.push(end("done"));
    let t = tail_of(&dir, "b.jsonl", &done);
    assert!(!t.turn_open);
}

#[test]
fn a_changed_file_is_read_again() {
    let dir = TempDir::new("agent-grow");
    let path = dir.write("a.jsonl", &start());
    let text = path.to_string_lossy().into_owned();
    assert!(tail(&text).turn_open);
    std::fs::write(&path, format!("{}{}", start(), end("done"))).unwrap();
    assert!(!tail(&text).turn_open);
}

#[test]
fn the_last_config_line_gives_the_model_mode_and_effort_in_force() {
    let dir = TempDir::new("tail-config");
    let lines = [
        start(),
        line("config", 40, "\"model\":\"big\",\"effort\":\"low\""),
        line("config", 50, "\"mode\":\"plan\",\"effort\":\"high\""),
        end("done"),
    ];
    let tail = tail_of(&dir, "config.jsonl", &lines);
    assert_eq!(tail.model.as_deref(), Some("big"));
    assert_eq!(tail.mode.as_deref(), Some("plan"));
    assert_eq!(tail.effort.as_deref(), Some("high"));
}

#[test]
fn a_transcript_with_no_config_line_names_none() {
    let dir = TempDir::new("tail-no-config");
    let tail = tail_of(&dir, "plain.jsonl", &[start(), end("done")]);
    assert_eq!((tail.model, tail.mode, tail.effort), (None, None, None));
}
