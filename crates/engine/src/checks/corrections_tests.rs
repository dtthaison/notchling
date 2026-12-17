use super::*;
use crate::checks::ledger::{State, UNCODED_THRESHOLD};
use crate::transcript::model::ChatItem;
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
            id: format!("i{i}"),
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

#[derive(Default)]
struct FakeClassifier {
    calls: AtomicUsize,
    largest: AtomicUsize,
    known: Mutex<Vec<Vec<String>>>,
    fail: bool,
}

impl Classifier for FakeClassifier {
    fn classify(
        &self,
        _project: &str,
        batch: &[Candidate],
        known: &[String],
    ) -> Result<Vec<Verdict>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.largest.fetch_max(batch.len(), Ordering::SeqCst);
        self.known
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(known.to_vec());
        if self.fail {
            return Err("the read role has no pick".to_string());
        }
        Ok(batch
            .iter()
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
    let long = format!("No, {}", "a".repeat(MAX_SAID * 2));
    let conversation = chat(&[("a", "ok", T0), ("u", &long, T0 + 1)]);
    let found = candidates("s", &conversation);
    assert_eq!(found[0].said.chars().count(), MAX_SAID + 1);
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
    assert_eq!(a.key, "correction:commands-go-fenced-code-blocks");
    assert!(!a.coded);
    assert_eq!(
        label_of(&a.key).as_deref(),
        Some("commands go fenced code blocks")
    );
    assert_eq!(print_of(&label_of(&a.key).unwrap()), Some(a));
    assert!(print_of(" the a ").is_none());
    let long = print_of("one two three four five six seven eight nine ten").unwrap();
    assert_eq!(
        long.key,
        "correction:one-two-three-four-five-six-seven-eight"
    );
    assert!(print_of(&"x".repeat(400)).unwrap().key.len() <= MAX_KEY);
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
    Store::new(&dir).set_on("/p", true).unwrap();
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
        ("s2", fenced_chat(1, start)),
    ]);
    let out = scan(&dir, &two, &classifier, T0 + 1);
    assert_eq!(out.read, 1, "seen messages are not read again");
    assert_eq!(out.raised.len(), 1);
    assert_eq!(out.raised[0].fingerprint, key);
    assert_eq!(out.raised[0].state, State::Proposed);
    let known = classifier.known.lock().unwrap().last().cloned().unwrap();
    assert_eq!(known, vec![label_of(&key).unwrap()]);
}

#[test]
fn below_the_threshold_nothing_is_raised() {
    let dir = temp("below");
    Store::new(&dir).set_on("/p", true).unwrap();
    let start = T0 - 3_600_000;
    let chats = FakeChats::new(vec![
        ("s1", fenced_chat(UNCODED_THRESHOLD - 2, start)),
        ("s2", fenced_chat(1, start)),
    ]);
    let out = scan(&dir, &chats, &FakeClassifier::default(), T0);
    assert_eq!(out.found, UNCODED_THRESHOLD - 1);
    assert!(out.raised.is_empty());
    assert_eq!(Ledger::new(&dir).rows(Some("/p"))[0].state, State::Seen);
}

#[test]
fn the_daily_cap_holds_and_resets_the_next_day() {
    let dir = temp("cap");
    Store::new(&dir).set_on("/p", true).unwrap();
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
    Store::new(&dir).set_on("/p", true).unwrap();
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
    assert_eq!(
        state.last_error.as_deref(),
        Some("the read role has no pick")
    );
    let out = scan(&dir, &chats, &FakeClassifier::default(), T0 + DAY_MS);
    assert_eq!(out.found, 3);
    assert_eq!(Store::new(&dir).get("/p").last_error, None);
}

#[test]
fn old_messages_are_left_out() {
    let dir = temp("old");
    Store::new(&dir).set_on("/p", true).unwrap();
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
