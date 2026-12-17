use super::*;
use crate::checks::ledger::{State, UNCODED_THRESHOLD};
use crate::transcript::model::ChatItem;
use serde_json::json;
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

const T0: i64 = 1_800_000_000_000;
const FENCED: &str = "commands go in fenced code blocks";

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(std::env::temp_dir().join(format!(
        "nl-checks-corrections-{name}-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn chat(turns: &[(&str, &str, i64)]) -> Conversation {
    let items = turns
        .iter()
        .enumerate()
        .map(|(i, (who, text, at_ms))| ChatItem {
            id: format!("i{at_ms}-{i}"),
            kind: match *who {
                "u" => ItemKind::user(text),
                "t" => ItemKind::Tools(Vec::new()),
                _ => ItemKind::Assistant {
                    text: text.to_string(),
                },
            },
            date: Some(*at_ms as f64 / 1000.0),
        })
        .collect();
    Conversation {
        items,
        ..Default::default()
    }
}

fn fenced_chat(n: usize, start_ms: i64) -> Conversation {
    let mut turns: Vec<(&str, &str, i64)> = Vec::new();
    for i in 0..n {
        let at = start_ms + i as i64 * 60_000;
        turns.push(("a", "Run `cargo test` to check.", at));
        turns.push((
            "u",
            "No, I told you: commands go in fenced blocks.",
            at + 1_000,
        ));
    }
    Conversation {
        items: chat(&turns).items,
        ..Default::default()
    }
}

struct FakeChats {
    sessions: Vec<(String, Conversation)>,
    reads: Cell<usize>,
}

impl FakeChats {
    fn new(sessions: Vec<(&str, Conversation)>) -> FakeChats {
        FakeChats {
            sessions: sessions
                .into_iter()
                .map(|(s, c)| (s.to_string(), c))
                .collect(),
            reads: Cell::new(0),
        }
    }
}

impl Chats for FakeChats {
    fn sessions(&self, _project: &str) -> Vec<(String, Conversation)> {
        self.reads.set(self.reads.get() + 1);
        self.sessions.clone()
    }
}

const READER: &str = "fake model";

fn turn_on(dir: &Path) {
    Store::new(dir).approve("/p", READER).unwrap();
}

#[derive(Default)]
struct FakeClassifier {
    calls: AtomicUsize,
    largest: AtomicUsize,
    known: Mutex<Vec<Vec<String>>>,
    readers: Mutex<Vec<String>>,
    fail: bool,
    only_first: bool,
    off_at: Option<(PathBuf, usize)>,
    other_reader: bool,
    unreadable: bool,
}

impl Classifier for FakeClassifier {
    fn reader(&self) -> Option<String> {
        if self.other_reader {
            Some("another model".to_string())
        } else {
            Some(READER.to_string())
        }
    }

    fn classify(
        &self,
        _project: &str,
        reader: &str,
        batch: &[Candidate],
        known: &[String],
    ) -> Result<Vec<Verdict>, String> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        self.readers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(reader.to_string());
        self.largest.fetch_max(batch.len(), Ordering::SeqCst);
        self.known
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(known.to_vec());
        if self.fail {
            return Err("the read role has no pick".to_string());
        }
        if self.unreadable {
            return Err(REPLY_UNREADABLE.to_string());
        }
        if let Some((dir, at)) = &self.off_at {
            if call == *at {
                Store::new(dir).set_on("/p", false).unwrap();
            }
        }
        let answered = if self.only_first { 1 } else { batch.len() };
        Ok(batch
            .iter()
            .take(answered)
            .map(|c| {
                let label = if c.said.contains("fenced") {
                    Some(FENCED.to_string())
                } else if c.said.contains("main") {
                    Some("never commit to main".to_string())
                } else {
                    None
                };
                Verdict {
                    id: c.id.clone(),
                    correction: label.is_some(),
                    label,
                }
            })
            .collect())
    }
}

fn scan(dir: &Path, chats: &FakeChats, classifier: &FakeClassifier, now_ms: i64) -> Scanned {
    let store = Store::new(dir);
    let ledger = Ledger::new(dir);
    Scan {
        store: &store,
        ledger: &ledger,
        classifier,
        chats,
        now_ms,
    }
    .project("/p", "/p")
}

#[test]
fn candidates_are_corrections_typed_after_an_agent_turn() {
    let conversation = chat(&[
        ("u", "No tests yet, add one.", T0),
        ("a", "Added it, and ran `cargo test` inline.", T0 + 1_000),
        (
            "u",
            "No, I told you to put commands in fenced blocks.",
            T0 + 2_000,
        ),
        ("a", "Fixed.", T0 + 3_000),
        ("u", "Thanks, that looks good.", T0 + 4_000),
        ("t", "", T0 + 5_000),
        ("u", "Don\u{2019}t commit to main again.", T0 + 6_000),
        ("a", "Ok.", T0 + 7_000),
        ("u", "Notes for the next step: the parser.", T0 + 8_000),
        ("a", "Ok.", T0 + 9_000),
        ("u", "/compact", T0 + 10_000),
    ]);
    let found = candidates("s1", &conversation);
    let said: Vec<&str> = found.iter().map(|c| c.said.as_str()).collect();
    assert_eq!(
        said,
        [
            "No, I told you to put commands in fenced blocks.",
            "Don\u{2019}t commit to main again."
        ]
    );
    assert_eq!(found[0].after, "Added it, and ran `cargo test` inline.");
    assert_eq!(found[0].at_ms, T0 + 2_000);
    assert_eq!(found[0].session, "s1");
    assert_eq!(found[1].after, "");
    assert_ne!(found[0].id, found[1].id);
    assert_eq!(candidates("s1", &conversation), found);
}

#[test]
fn the_cheap_filter_needs_a_word_boundary() {
    for yes in [
        "No, use the fenced block.",
        "Why did you delete the test?",
        "Stop.",
        "You keep adding comments.",
        "Đừng thêm comment.",
        "It is wrong again",
    ] {
        assert!(looks_like_correction(yes), "{yes}");
    }
    for no in [
        "Now add the parser.",
        "Notes: keep going.",
        "Nothing else, ship it.",
        "Great work.",
        "<system-reminder>no</system-reminder>",
        "",
    ] {
        assert!(!looks_like_correction(no), "{no}");
    }
    assert!(!looks_like_correction(&format!(
        "no {}",
        "x".repeat(MAX_LONG)
    )));
}

#[test]
fn a_long_message_is_cut_before_the_model_sees_it() {
    let line = "word ".repeat(35);
    let long = format!("No, {}\n{}", line.trim(), line.trim());
    assert!(long.chars().count() > MAX_SAID && long.chars().count() <= MAX_LONG);
    let conversation = chat(&[("a", "ok", T0), ("u", &long, T0 + 1)]);
    let found = candidates("s", &conversation);
    assert_eq!(found[0].said.chars().count(), MAX_SAID + 1);
    let longer = format!("No, {}", "word ".repeat(100));
    let conversation = chat(&[("a", "ok", T0), ("u", &longer, T0 + 1)]);
    assert!(candidates("s", &conversation).is_empty());
}

#[test]
fn pastes_are_left_out() {
    let long_line = format!("No, it said {}", "error ".repeat(40));
    for paste in [
        "No, run this:\n```\ncargo test\n```",
        long_line.as_str(),
        "No, use sk-abc123 instead",
        "No, the token is ghp_abcdef",
        "No, send Bearer abc",
        "No, set api_key=abc",
        "No, the hash is 0123456789abcdef0123456789abcdef01234567",
        "No, it is dGhpcyBpcyBhIHNlY3JldCB0aGF0IGlzIGxvbmc=",
    ] {
        assert!(looks_like_paste(paste), "{paste}");
        assert!(!looks_like_correction(paste), "{paste}");
    }
    assert!(!looks_like_paste(
        "No, I told you: commands go in fenced blocks."
    ));
    assert!(!looks_like_paste("No, the task-list is wrong."));
}

#[test]
fn the_agent_text_keeps_its_last_words_without_secrets() {
    let reply = format!("{} the end with sk-live-123 here", "start ".repeat(100));
    let conversation = chat(&[("a", &reply, T0), ("u", "No, not like that.", T0 + 1)]);
    let found = candidates("s", &conversation);
    assert_eq!(found[0].after.chars().count(), MAX_AFTER + 1);
    assert!(
        found[0].after.ends_with("the end with … here"),
        "{}",
        found[0].after
    );
    assert!(!found[0].after.contains("sk-"));
}

#[test]
fn a_continued_session_counts_its_messages_once() {
    let dir = temp("continued");
    turn_on(&dir);
    let chat = fenced_chat(2, T0 - 600_000);
    let chats = FakeChats::new(vec![("s1", chat.clone()), ("s2", chat)]);
    let out = scan(&dir, &chats, &FakeClassifier::default(), T0);
    assert_eq!(out.read, 2);
    assert_eq!(out.found, 2);
}

#[test]
fn errors_are_kept_as_short_codes() {
    assert_eq!(code_of("no_pick"), "no_pick");
    assert_eq!(code_of("out of quota for sk-123"), CLASSIFY_FAILED);
    assert_eq!(code_of(""), CLASSIFY_FAILED);
    assert_eq!(code_of(&"a".repeat(MAX_CODE + 1)), CLASSIFY_FAILED);
    let state = ProjectState {
        last_error: Some("the reply said: secret text".to_string()),
        ..Default::default()
    };
    assert_eq!(state.json("/p", T0)["lastError"], CLASSIFY_FAILED);
}

fn batch_of(n: usize) -> Vec<Candidate> {
    (0..n)
        .map(|i| Candidate {
            id: format!("c{i}"),
            session: "s".to_string(),
            at_ms: T0,
            said: format!("no {i}"),
            after: String::new(),
        })
        .collect()
}

#[test]
fn the_reply_maps_numbered_ids_back() {
    let batch = batch_of(3);
    let reply = "Here you go:\n[{\"id\": 1, \"correction\": true, \"label\": \"Use fenced blocks\"}, {\"id\": \"2\", \"correction\": false, \"label\": null}, {\"id\": 1, \"correction\": false}, {\"id\": 9, \"correction\": true, \"label\": \"x\"}, {\"id\": 3, \"correction\": true, \"label\": \"  \"}]\nDone.";
    let verdicts = parse_reply(reply, &batch).unwrap();
    assert_eq!(
        verdicts,
        vec![
            Verdict {
                id: "c0".to_string(),
                correction: true,
                label: Some("Use fenced blocks".to_string()),
            },
            Verdict {
                id: "c1".to_string(),
                correction: false,
                label: None,
            },
            Verdict {
                id: "c2".to_string(),
                correction: true,
                label: None,
            },
        ]
    );
    assert!(parse_reply("no array here", &batch).is_err());
    assert!(parse_reply("[not json]", &batch).is_err());
}

#[test]
fn the_prompt_numbers_messages_and_lists_known_labels() {
    let batch = batch_of(2);
    let text = prompt(&batch, &[FENCED.to_string()]);
    assert!(text.contains(t::inbox::corrections_prompt_goal()));
    assert!(text.contains(&format!("- {FENCED}")));
    assert!(text.contains("\"userSaid\": \"no 1\""));
    assert!(text.contains("\"id\": 2"));
    assert!(!text.contains("c1"));
    assert!(!prompt(&batch, &[]).contains(t::inbox::corrections_prompt_known()));
}

#[test]
fn labels_group_on_their_words() {
    let a = print_of("Commands go in fenced code blocks").unwrap();
    let b = print_of("commands go in the fenced  code-blocks.").unwrap();
    assert_eq!(a, b);
    assert_eq!(a.key, "correction:block-code-command-fence-go");
    assert!(!a.coded);
    assert_eq!(
        label_of(&a.key).as_deref(),
        Some("block code command fence go")
    );
    assert_eq!(print_of(&label_of(&a.key).unwrap()), Some(a));
    assert!(print_of(" the a ").is_none());
    let long = print_of("one two three four five six seven eight nine ten").unwrap();
    assert_eq!(
        long.key,
        "correction:eight-five-four-one-seven-six-three-two"
    );
    assert!(print_of(&"x".repeat(400)).unwrap().key.len() <= MAX_KEY);
}

#[test]
fn labels_normalize_word_forms_and_order() {
    let a = print_of("Stop adding comments").unwrap();
    for same in [
        "stop added comment",
        "Comments: stop adding comments",
        "comment adding stops",
    ] {
        assert_eq!(print_of(same).map(|p| p.key), Some(a.key.clone()), "{same}");
    }
    assert_eq!(stem("boxes"), "box");
    assert_eq!(stem("class"), "class");
    assert_eq!(stem("testing"), "test");
    assert_eq!(stem("is"), "is");
}

#[test]
fn common_endings_map_to_one_form() {
    for (form, words) in [
        ("run", &["run", "running", "runs", "ran"][..]),
        ("stop", &["stop", "stopped", "stopping", "stops"][..]),
        (
            "write",
            &["write", "writing", "writes", "wrote", "written"][..],
        ),
        ("fence", &["fence", "fenced", "fences", "fencing"][..]),
        ("use", &["use", "used", "using", "uses"][..]),
        ("commit", &["commit", "commits", "committed"][..]),
        ("pass", &["pass", "passes", "passed", "passing"][..]),
        ("string", &["string", "strings"][..]),
    ] {
        for word in words {
            assert_eq!(stem(word), form, "{word}");
        }
    }
    assert_eq!(
        print_of("Never run tests without fences").map(|p| p.key),
        print_of("never running the test without fenced").map(|p| p.key)
    );
}

#[test]
fn off_reads_nothing() {
    let dir = temp("off");
    let chats = FakeChats::new(vec![("s1", fenced_chat(3, T0 - 600_000))]);
    let classifier = FakeClassifier::default();
    let out = scan(&dir, &chats, &classifier, T0);
    assert_eq!(out, Scanned::default());
    assert_eq!(chats.reads.get(), 0);
    assert_eq!(classifier.calls.load(Ordering::SeqCst), 0);
    assert!(!dir.join(FILE).exists());
    assert!(Ledger::new(&dir).rows(None).is_empty());
}

#[test]
fn corrections_group_across_sessions_up_to_the_threshold() {
    let dir = temp("group");
    turn_on(&dir);
    let start = T0 - 3_600_000;
    let one = FakeChats::new(vec![("s1", fenced_chat(UNCODED_THRESHOLD, start))]);
    let classifier = FakeClassifier::default();
    let out = scan(&dir, &one, &classifier, T0);
    assert_eq!(out.read, UNCODED_THRESHOLD);
    assert_eq!(out.found, UNCODED_THRESHOLD);
    assert!(out.raised.is_empty(), "one session is not enough");
    let key = print_of(FENCED).unwrap().key;
    let row = Ledger::new(&dir).get("/p", &key).unwrap();
    assert_eq!(row.hits.len(), UNCODED_THRESHOLD);
    assert!(row.hits.iter().all(|h| h.source == Source::Correction));
    assert!(row.hits.iter().all(|h| h.example == Example::default()));

    let two = FakeChats::new(vec![
        ("s1", fenced_chat(UNCODED_THRESHOLD, start)),
        ("s2", fenced_chat(1, start + 30_000)),
    ]);
    let out = scan(&dir, &two, &classifier, T0 + 1);
    assert_eq!(out.read, 1, "seen messages are not read again");
    assert_eq!(out.raised.len(), 1);
    assert_eq!(out.raised[0].fingerprint, key);
    assert_eq!(out.raised[0].state, State::Proposed);
    let known = classifier.known.lock().unwrap().last().cloned().unwrap();
    assert_eq!(known, vec![FENCED.to_string()]);
}

#[test]
fn the_model_label_is_kept_for_display_and_prompts() {
    let dir = temp("label-text");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(2, T0 - 600_000))]);
    let classifier = FakeClassifier::default();
    scan(&dir, &chats, &classifier, T0);
    let key = print_of(FENCED).unwrap().key;
    let state = Store::new(&dir).get("/p");
    assert_eq!(state.names[&key].label, FENCED);
    assert_eq!(state.names[&key].at_ms, T0);
    assert_eq!(state.label(&key).as_deref(), Some(FENCED));
    assert_eq!(state.shown(&key), FENCED);
    assert_eq!(state.json("/p", T0)["labels"], json!([FENCED]));
    assert_eq!(
        classifier.known.lock().unwrap().last().cloned().unwrap(),
        Vec::<String>::new()
    );
    let more = FakeChats::new(vec![("s2", fenced_chat(1, T0 - 300_000))]);
    scan(&dir, &more, &classifier, T0 + 1);
    assert_eq!(
        classifier.known.lock().unwrap().last().cloned().unwrap(),
        vec![FENCED.to_string()]
    );
    assert_eq!(ProjectState::default().label(&key), None);
    assert_eq!(
        ProjectState::default().shown(&key),
        t::inbox::corrections_unnamed()
    );
}

#[test]
fn a_row_with_no_kept_label_is_left_out_of_the_prompt() {
    let dir = temp("no-label");
    turn_on(&dir);
    let ledger = Ledger::new(&dir);
    let print = print_of(FENCED).unwrap();
    let hit = Hit {
        at_ms: T0 - 900_000,
        session: "s0".to_string(),
        source: Source::Correction,
        example: Example::default(),
    };
    ledger.record_quiet("/p", &print, hit).unwrap();
    let chats = FakeChats::new(vec![("s1", fenced_chat(1, T0 - 600_000))]);
    let classifier = FakeClassifier::default();
    scan(&dir, &chats, &classifier, T0);
    assert_eq!(
        classifier.known.lock().unwrap()[0],
        Vec::<String>::new()
    );
    let names = Store::new(&dir).get("/p").names;
    assert_eq!(names[&print.key].label, FENCED);
}

#[test]
fn below_the_threshold_nothing_is_raised() {
    let dir = temp("below");
    turn_on(&dir);
    let start = T0 - 3_600_000;
    let chats = FakeChats::new(vec![
        ("s1", fenced_chat(UNCODED_THRESHOLD - 2, start)),
        ("s2", fenced_chat(1, start + 30_000)),
    ]);
    let out = scan(&dir, &chats, &FakeClassifier::default(), T0);
    assert_eq!(out.found, UNCODED_THRESHOLD - 1);
    assert!(out.raised.is_empty());
    assert_eq!(Ledger::new(&dir).rows(Some("/p"))[0].state, State::Seen);
}

#[test]
fn the_daily_cap_holds_and_resets_the_next_day() {
    let dir = temp("cap");
    turn_on(&dir);
    let chats = FakeChats::new(vec![
        ("s1", fenced_chat(30, T0 - 3 * 3_600_000)),
        ("s2", fenced_chat(15, T0 - 2 * 3_600_000)),
    ]);
    let classifier = FakeClassifier::default();
    let out = scan(&dir, &chats, &classifier, T0);
    assert_eq!(out.read, DAILY_CAP);
    assert_eq!(classifier.calls.load(Ordering::SeqCst), DAILY_CAP / BATCH);
    assert_eq!(classifier.largest.load(Ordering::SeqCst), BATCH);
    let again = scan(&dir, &chats, &classifier, T0 + 60_000);
    assert_eq!(again.read, 0);
    assert_eq!(classifier.calls.load(Ordering::SeqCst), DAILY_CAP / BATCH);
    let state = Store::new(&dir).get("/p");
    assert_eq!(state.read_on(day_of(T0)), DAILY_CAP);
    let tomorrow = scan(&dir, &chats, &classifier, T0 + DAY_MS);
    assert_eq!(tomorrow.read, 45 - DAILY_CAP);
}

#[test]
fn a_failed_batch_counts_toward_the_cap_and_is_tried_again() {
    let dir = temp("fail");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(3, T0 - 600_000))]);
    let failing = FakeClassifier {
        fail: true,
        ..Default::default()
    };
    let out = scan(&dir, &chats, &failing, T0);
    assert_eq!(out.read, 3);
    assert_eq!(out.found, 0);
    assert!(out.error.is_some());
    let state = Store::new(&dir).get("/p");
    assert!(state.seen.is_empty());
    assert_eq!(state.last_error.as_deref(), Some(CLASSIFY_FAILED));
    let out = scan(&dir, &chats, &FakeClassifier::default(), T0 + DAY_MS);
    assert_eq!(out.found, 3);
    assert_eq!(Store::new(&dir).get("/p").last_error, None);
}

#[test]
fn old_messages_are_left_out() {
    let dir = temp("old");
    turn_on(&dir);
    let chats = FakeChats::new(vec![(
        "s1",
        fenced_chat(2, T0 - (WINDOW_DAYS + 1) * DAY_MS),
    )]);
    let classifier = FakeClassifier::default();
    let out = scan(&dir, &chats, &classifier, T0);
    assert_eq!(out.read, 0);
    assert_eq!(classifier.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn turning_off_during_a_scan_drops_that_batch_and_keeps_the_ones_before() {
    let dir = temp("flip");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(25, T0 - 3 * 3_600_000))]);
    let flipping = FakeClassifier {
        off_at: Some((dir.clone(), 2)),
        ..Default::default()
    };
    let out = scan(&dir, &chats, &flipping, T0);
    assert_eq!(flipping.calls.load(Ordering::SeqCst), 2);
    assert_eq!(out.read, 2 * BATCH);
    assert_eq!(out.found, BATCH);
    let state = Store::new(&dir).get("/p");
    assert!(!state.on);
    assert_eq!(state.seen.len(), BATCH);
    assert_eq!(state.found, BATCH);
    assert_eq!(state.read_on(day_of(T0)), 2 * BATCH);
    assert_eq!(state.last_scan_ms, Some(T0));
    let key = print_of(FENCED).unwrap().key;
    let row = Ledger::new(&dir).get("/p", &key).unwrap();
    assert_eq!(row.hits.len(), BATCH);
}

#[test]
fn turning_off_during_the_first_batch_records_no_verdict() {
    let dir = temp("flip-first");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(3, T0 - 600_000))]);
    let flipping = FakeClassifier {
        off_at: Some((dir.clone(), 1)),
        ..Default::default()
    };
    let out = scan(&dir, &chats, &flipping, T0);
    assert_eq!(out.found, 0);
    assert!(out.raised.is_empty());
    assert!(Ledger::new(&dir).rows(None).is_empty());
    let state = Store::new(&dir).get("/p");
    assert!(state.seen.is_empty());
    assert_eq!(state.found, 0);
    assert!(!state.on);
}

#[test]
fn messages_left_out_of_a_reply_are_tried_twice_then_set_aside() {
    let dir = temp("dropped");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(3, T0 - 600_000))]);
    let partial = FakeClassifier {
        only_first: true,
        ..Default::default()
    };
    let out = scan(&dir, &chats, &partial, T0);
    assert_eq!(out.read, 3);
    assert_eq!(out.found, 1);
    let state = Store::new(&dir).get("/p");
    assert_eq!(state.seen.len(), 1);
    let tries: Vec<(u8, i64)> = state
        .attempts
        .values()
        .map(|a| (a.tries, a.at_ms))
        .collect();
    assert_eq!(tries, [(1, T0), (1, T0)]);
    let again = scan(&dir, &chats, &partial, T0 + 60_000);
    assert_eq!(again.read, 2);
    assert_eq!(again.found, 1);
    let state = Store::new(&dir).get("/p");
    assert_eq!(state.seen.len(), 3);
    assert!(state.attempts.is_empty());
    let last = scan(&dir, &chats, &FakeClassifier::default(), T0 + 120_000);
    assert_eq!(last.read, 0);
}

#[test]
fn a_failed_call_is_not_counted_as_a_try() {
    let dir = temp("fail-tries");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(2, T0 - 600_000))]);
    let failing = FakeClassifier {
        fail: true,
        ..Default::default()
    };
    scan(&dir, &chats, &failing, T0);
    scan(&dir, &chats, &failing, T0 + 1);
    let state = Store::new(&dir).get("/p");
    assert!(state.attempts.is_empty());
    assert!(state.seen.is_empty());
}

#[test]
fn an_unreadable_reply_counts_a_try() {
    let dir = temp("unreadable");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(2, T0 - 600_000))]);
    let garbled = FakeClassifier {
        unreadable: true,
        ..Default::default()
    };
    let out = scan(&dir, &chats, &garbled, T0);
    assert_eq!(out.error.as_deref(), Some(REPLY_UNREADABLE));
    let state = Store::new(&dir).get("/p");
    assert_eq!(state.attempts.len(), 2);
    assert!(state.seen.is_empty());
    scan(&dir, &chats, &garbled, T0 + 1);
    let state = Store::new(&dir).get("/p");
    assert!(state.attempts.is_empty());
    assert_eq!(state.seen.len(), 2);
    assert_eq!(scan(&dir, &chats, &garbled, T0 + 2).read, 0);
}

#[test]
fn trimming_drops_the_oldest_and_keeps_labels_of_ledger_rows() {
    let mut state = ProjectState::default();
    for i in 0..MAX_SEEN + 2 {
        let at_ms = if i < 2 { T0 + 1_000 } else { T0 };
        state.attempts.insert(
            format!("a{i}"),
            Attempt { tries: 1, at_ms },
        );
        state.names.insert(
            format!("correction:n{i}"),
            Named {
                label: format!("rule {i}"),
                at_ms: T0 - i as i64,
            },
        );
    }
    let old_live = format!("correction:n{}", MAX_SEEN + 1);
    let live: BTreeSet<String> = [old_live.clone()].into_iter().collect();
    trim(&mut state, &live);
    assert_eq!(state.attempts.len(), MAX_SEEN);
    assert!(state.attempts.contains_key("a0"));
    assert!(state.attempts.contains_key("a1"));
    assert_eq!(state.names.len(), MAX_SEEN);
    assert!(state.names.contains_key(&old_live));
    assert!(state.names.contains_key("correction:n0"));
    assert!(!state.names.contains_key(&format!("correction:n{MAX_SEEN}")));
    assert!(!state.names.contains_key(&format!("correction:n{}", MAX_SEEN - 1)));
}

#[test]
fn the_reader_is_pinned_at_consent() {
    let dir = temp("pinned");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", fenced_chat(2, T0 - 600_000))]);
    let other = FakeClassifier {
        other_reader: true,
        ..Default::default()
    };
    let out = scan(&dir, &chats, &other, T0);
    assert_eq!(other.calls.load(Ordering::SeqCst), 0);
    assert_eq!(out.error.as_deref(), Some(READER_CHANGED));
    assert_eq!(out.read, 0);
    let state = Store::new(&dir).get("/p");
    assert_eq!(state.last_error.as_deref(), Some(READER_CHANGED));
    assert_eq!(state.json("/p", T0)["approvedReader"], READER);
    let same = FakeClassifier::default();
    let out = scan(&dir, &chats, &same, T0 + 1);
    assert_eq!(out.read, 2);
    assert_eq!(*same.readers.lock().unwrap(), vec![READER.to_string()]);

    let unpinned = temp("unpinned");
    Store::new(&unpinned).set_on("/p", true).unwrap();
    let out = scan(&unpinned, &chats, &same, T0);
    assert_eq!(out.error.as_deref(), Some(READER_CHANGED));
    assert_eq!(same.calls.load(Ordering::SeqCst), 1);
}

fn ordinal_chat(start_ms: i64) -> Conversation {
    let mut chat = fenced_chat(1, start_ms);
    for (i, item) in chat.items.iter_mut().enumerate() {
        item.id = format!("codex-{i}");
    }
    chat
}

#[test]
fn ordinals_from_different_rollouts_stay_apart() {
    let a = ordinal_chat(T0 - 600_000);
    let b = ordinal_chat(T0 - 300_000);
    let ids_a: Vec<String> = candidates("s1", &a).into_iter().map(|c| c.id).collect();
    let ids_b: Vec<String> = candidates("s2", &b).into_iter().map(|c| c.id).collect();
    assert_eq!(ids_a.len(), 1);
    assert_ne!(ids_a, ids_b);
    assert_ne!(lineage_root(&a), lineage_root(&b));
    let mut continued = a.clone();
    let more = ordinal_chat(T0 - 100_000).items.into_iter().enumerate();
    continued.items.extend(more.map(|(i, mut item)| {
        item.id = format!("codex-{}", i + 2);
        item
    }));
    assert_eq!(lineage_root(&continued), lineage_root(&a));
    let ids_c: Vec<String> = candidates("s3", &continued)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids_c[0], ids_a[0]);
    let dir = temp("rollouts");
    turn_on(&dir);
    let chats = FakeChats::new(vec![("s1", a.clone()), ("s2", b), ("s3", a)]);
    assert_eq!(scan(&dir, &chats, &FakeClassifier::default(), T0).read, 2);
}

#[test]
fn a_sliding_tail_keeps_the_ids_of_messages_with_their_own_ids() {
    let whole = fenced_chat(3, T0 - 600_000);
    let mut tail = whole.clone();
    tail.items.drain(..2);
    assert_ne!(lineage_root(&whole), lineage_root(&tail));
    let ids = |c: &Conversation| -> Vec<String> {
        candidates("s1", c).into_iter().map(|c| c.id).collect()
    };
    let all = ids(&whole);
    assert_eq!(all.len(), 3);
    assert_eq!(ids(&tail), all[1..].to_vec());
    assert_eq!(item_root(&whole, &whole.items[1].id), "");
    assert_ne!(item_root(&whole, "codex-1"), "");
    let numbered = ordinal_chat(T0 - 600_000);
    assert_eq!(
        item_root(&numbered, "codex-1"),
        lineage_root(&numbered)
    );
}

#[test]
fn tokens_with_dots_colons_and_names_are_pastes() {
    for paste in [
        "No, use eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abc_-123",
        "No, the id is ab12cd34ef56:gh78ij90kl12",
        "No, it was v1.abcdef1234567890xyz",
        "No, set password: hunter2",
        "No, set password:hunter2",
        "No, set api_key = abc",
        "No, the token: xyz",
        "No, use secret=abc",
    ] {
        assert!(looks_like_paste(paste), "{paste}");
        assert!(!looks_like_correction(paste), "{paste}");
    }
    for fine in [
        "No, read config.toml.example first.",
        "No, the key point is tests.",
        "No, the token budget is too small.",
        "No, it is 12:30 now.",
    ] {
        assert!(!looks_like_paste(fine), "{fine}");
    }
    let reply = "Done. I set password: hunter2 and token=abc in the file.";
    let redacted = redact(reply);
    assert!(!redacted.contains("hunter2"), "{redacted}");
    assert!(!redacted.contains("abc"), "{redacted}");
    assert!(redacted.contains("in the file."), "{redacted}");
}

#[test]
fn quoted_names_phrases_and_caps_keys_are_masked() {
    for paste in [
        "No, it was {\"password\":\"hunter2\"} there",
        "No, send {\"api_key\": \"abc\"} instead",
        "No, the \"token\" : \"xyz\" one",
        "No, my password is hunter2",
        "No, the token was xyz",
        "No, use AKIAIOSFODNN7EXAMPLE here",
    ] {
        assert!(looks_like_paste(paste), "{paste}");
        assert!(!looks_like_correction(paste), "{paste}");
    }
    assert!(!looks_like_paste("No, USE THE FENCED BLOCKS FOR COMMANDS."));
    assert!(!looks_like_paste("No, the build is broken."));
    let reply = "Set {\"password\": \"hunter2\"}, my token is abc123 and AKIAIOSFODNN7EXAMPLE works.";
    let redacted = redact(reply);
    for gone in ["hunter2", "abc123", "AKIA"] {
        assert!(!redacted.contains(gone), "{redacted}");
    }
    assert!(redacted.contains("works."), "{redacted}");
}

#[test]
fn endings_after_a_dropped_e_or_y_map_to_one_form() {
    for (form, words) in [
        ("create", &["create", "created", "creating", "creates"][..]),
        ("update", &["update", "updated", "updating"][..]),
        ("delete", &["delete", "deleted", "deleting"][..]),
        ("remove", &["remove", "removed", "removing"][..]),
        ("make", &["make", "making", "makes"][..]),
        ("change", &["change", "changed", "changing", "changes"][..]),
        ("try", &["try", "tried", "tries", "trying"][..]),
        ("apply", &["apply", "applied", "applies"][..]),
    ] {
        for word in words {
            assert_eq!(stem(word), form, "{word}");
        }
    }
    assert_eq!(stem("testing"), "test");
    assert_eq!(stem("using"), "use");
    assert_eq!(
        print_of("Never delete the tests you created").map(|p| p.key),
        print_of("never deleting tests you create").map(|p| p.key)
    );
}

#[test]
fn the_reply_array_is_found_among_brackets_in_prose() {
    let batch = batch_of(2);
    let reply = "Sorted [as asked], see [1] below:\n[{\"id\": 2, \"correction\": true, \"label\": \"x [y]\"}]\nThat is all [done].";
    let verdicts = parse_reply(reply, &batch).unwrap();
    assert_eq!(verdicts.len(), 1);
    assert_eq!(verdicts[0].id, "c1");
    assert_eq!(verdicts[0].label.as_deref(), Some("x [y]"));
    assert_eq!(
        parse_reply("Nothing [here]: []", &batch).unwrap(),
        Vec::new()
    );
}

#[test]
fn undated_messages_are_skipped() {
    let dir = temp("undated");
    turn_on(&dir);
    let mut undated = fenced_chat(2, T0 - 600_000);
    for item in &mut undated.items {
        item.date = None;
    }
    assert!(candidates("s1", &undated).iter().all(|c| c.at_ms == 0));
    let chats = FakeChats::new(vec![("s1", undated)]);
    let classifier = FakeClassifier::default();
    let out = scan(&dir, &chats, &classifier, T0);
    assert_eq!(out.read, 0);
    assert_eq!(classifier.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn turning_off_keeps_the_counts() {
    let dir = temp("toggle");
    let store = Store::new(&dir);
    assert!(!store.get("/p").on);
    store.set_on("/p", true).unwrap();
    store.update("/p", |s| s.found = 4).unwrap();
    let state = store.set_on("/p", false).unwrap();
    assert!(!state.on);
    assert_eq!(state.found, 4);
    let shown = state.json("/p", T0);
    assert_eq!(shown["on"], false);
    assert_eq!(shown["cap"], DAILY_CAP);
    assert_eq!(shown["role"], ROLE);
}
