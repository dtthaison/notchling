use super::home_tests::{installed, load, temp_dir};
use super::recall::{self, Recall, RecallEmbed, SourceDoc, KIND_EPISODE, SEARCHES_KEEP};
use super::turns::{conversation_path, BrainEvent, Conversation};
use super::{check_run, BotHome};
use std::sync::atomic::{AtomicUsize, Ordering};

fn home(data: &std::path::Path) -> BotHome {
    let h = BotHome::new(data, "personal", "assistant").expect("home");
    h.lay_out().expect("lay out");
    h
}

fn doc(source: &str, when: i64, text: &str) -> SourceDoc {
    SourceDoc {
        kind: KIND_EPISODE.into(),
        source: source.into(),
        when,
        marks: Vec::new(),
        text: text.into(),
    }
}

struct Counted(AtomicUsize);

impl RecallEmbed for Counted {
    fn model(&self) -> String {
        "counted".into()
    }
    fn query(&self, _text: &str) -> Option<Vec<f32>> {
        None
    }
    fn index(&self, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Some(texts.iter().map(|_| vec![0.5; 64]).collect())
    }
}

#[test]
fn an_index_past_its_cap_is_not_embedded_or_written_again() {
    let data = temp_dir();
    let h = home(&data);
    let r = Recall::with_cap(&h, 6_000);
    let embed = Counted(AtomicUsize::new(0));
    let docs: Vec<SourceDoc> = (0..40)
        .map(|i| doc(&format!("e{i}"), i, &format!("note {i} about the garden")))
        .collect();
    r.sync(&docs, Some(&embed)).expect("first");
    assert!(r.full());
    let path = recall::dir(&h).join("chunks.json");
    let first = std::fs::read(&path).expect("index");
    std::fs::write(&path, &first).expect("same bytes");
    let at = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("time");
    r.sync(&docs, Some(&embed)).expect("second");
    r.sync(&docs, Some(&embed)).expect("third");
    assert_eq!(embed.0.load(Ordering::SeqCst), 1);
    let now = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("time");
    assert_eq!(at, now);
    let mut more = docs.clone();
    more.push(doc("e40", 40, "a new note about the garden"));
    r.sync(&more, Some(&embed)).expect("newer");
    assert!(r.chunks().iter().any(|c| c.source == "e40"));
    assert_eq!(embed.0.load(Ordering::SeqCst), 1);
    r.clear().expect("clear");
    assert!(!r.full());
}

#[test]
fn a_run_entry_that_does_not_parse_yet_is_left_alone() {
    let data = temp_dir();
    let h = home(&data);
    let r = Recall::new(&h);
    r.begin_run("routine-a-1", "boot1").expect("begin");
    let active = recall::dir(&h).join("active");
    std::fs::write(active.join("half"), "").expect("empty");
    std::fs::write(active.join("partial"), "boot1").expect("partial");
    assert_eq!(r.active_runs("boot1"), vec!["routine-a-1".to_string()]);
    assert!(active.join("half").exists());
    assert!(active.join("partial").exists());
    let names: Vec<String> = std::fs::read_dir(&active)
        .expect("dir")
        .flatten()
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.contains("tmp")), "{names:?}");
}

#[test]
fn search_counts_survive_a_restart_and_stay_bounded() {
    let data = temp_dir();
    let h = home(&data);
    for i in 0..3 {
        Recall::new(&h).count_search("t1", i).expect("count");
    }
    assert_eq!(Recall::new(&h).searches("t1"), 3);
    for i in 0..SEARCHES_KEEP + 5 {
        Recall::new(&h)
            .count_search(&format!("r{i}"), 100 + i as i64)
            .expect("count");
    }
    let r = Recall::new(&h);
    assert_eq!(r.searches("t1"), 0);
    assert_eq!(r.searches(&format!("r{}", SEARCHES_KEEP + 4)), 1);
    let bytes = std::fs::read(recall::dir(&h).join("searches.json")).expect("file");
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&bytes).expect("rows");
    assert_eq!(rows.len(), SEARCHES_KEEP);
    r.forget_searches(&["r504"]).expect("forget");
    assert_eq!(r.searches("r504"), 0);
}

#[test]
fn a_forget_clears_only_matching_prefaces_and_a_running_turn_settles_clean() {
    let data = temp_dir();
    installed(&data);
    let (h, st) = load(&data, "Personal", "assistant").expect("load");
    let pins = check_run(&h, &st, "opus", "high").expect("pins");
    let path = conversation_path(&data, &h);
    let mut c = Conversation::open(path.clone(), 1).expect("open");
    c.begin("t1", "plan the day", &pins, 10).expect("begin");
    c.preface("t1", "The ferry leaves at nine")
        .expect("preface");
    c.feed("t1", BrainEvent::Text("Done.".into()), 11)
        .expect("text");
    c.feed("t1", BrainEvent::Done, 12).expect("done");
    c.begin("t2", "what next", &pins, 20).expect("begin");
    c.preface("t2", "Piano lesson on Sunday").expect("preface");
    let hit = |t: &str| t.to_lowercase().contains("piano");
    c.scrub(&hit).expect("scrub");
    assert_eq!(
        c.get("t1").expect("t1").sent,
        "The ferry leaves at nine\nplan the day"
    );
    assert_eq!(c.get("t2").expect("t2").sent, "what next");
    c.feed("t2", BrainEvent::Text("Sure.".into()), 21)
        .expect("text");
    c.feed("t2", BrainEvent::Done, 22).expect("done");
    let text = std::fs::read_to_string(&path).expect("turns");
    assert!(!text.to_lowercase().contains("piano"), "{text}");
    assert!(text.contains("ferry"));
}
