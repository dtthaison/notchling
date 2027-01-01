use super::episodes::{Episode, Episodes, MARK_PRIVATE, MARK_TAINTED};
use super::home_tests::temp_dir;
use super::recall::{
    core_docs, episode_doc, framed, render_auto, Recall, RecallEmbed, SourceDoc, AUTO_HEAD,
    AUTO_HITS, KIND_CORE, KIND_EPISODE, MAX_CHARS, MAX_HITS, OUTSIDE_OPEN,
};
use super::threads::{Threads, MAX_CHARS as NOTE_CHARS};
use super::BotHome;
use notchling_engine::search::embed::{Embedder, HashEmbedder};

fn home(data: &std::path::Path, bot: &str) -> BotHome {
    let h = BotHome::new(data, "personal", bot).expect("home");
    h.lay_out().expect("lay out");
    h
}

fn doc(kind: &str, source: &str, when: i64, marks: &[&str], text: &str) -> SourceDoc {
    SourceDoc {
        kind: kind.into(),
        source: source.into(),
        when,
        marks: marks.iter().map(|m| m.to_string()).collect(),
        text: text.into(),
    }
}

fn episode(id: &str, when: i64, marks: &[&str], summary: &str) -> Episode {
    Episode {
        id: id.into(),
        source: format!("chat:{id}"),
        when,
        ended: when + 1,
        turns: 2,
        marks: marks.iter().map(|m| m.to_string()).collect(),
        pinned: false,
        summary: summary.into(),
    }
}

struct Hashed(HashEmbedder);

impl RecallEmbed for Hashed {
    fn model(&self) -> String {
        self.0.model().0.clone()
    }
    fn query(&self, text: &str) -> Option<Vec<f32>> {
        self.0.embed(&[text]).ok()?.pop()
    }
    fn index(&self, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        self.0.embed(texts).ok()
    }
}

#[test]
fn keyword_recall_finds_an_episode_with_no_model() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let r = Recall::new(&h);
    r.sync(
        &[
            doc(
                KIND_EPISODE,
                "e1",
                10,
                &[],
                "Booked the dentist for Tuesday",
            ),
            doc(KIND_EPISODE, "e2", 20, &[], "Picked a recipe for soup"),
        ],
        None,
    )
    .expect("sync");
    let found = r.search("When is the dentist?", None, None);
    assert!(!found.hybrid);
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits[0].source, "e1");
    assert!(found.marks.is_empty());
    assert!(r.search("dentist", Some(15), None).hits.is_empty());
}

#[test]
fn a_recalled_tainted_episode_marks_the_reading_run() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let eps = Episodes::new(&h);
    eps.write(episode(
        "e1",
        10,
        &[MARK_TAINTED],
        "A web page about the flight to Hanoi",
    ))
    .expect("write");
    eps.write(episode(
        "e2",
        20,
        &[MARK_PRIVATE],
        "Salary talk, flight budget",
    ))
    .expect("write");
    let r = Recall::new(&h);
    let docs: Vec<SourceDoc> = eps.list().iter().map(episode_doc).collect();
    r.sync(&docs, None).expect("sync");
    let found = r.search("flight", None, None);
    assert_eq!(found.hits.len(), 2);
    assert_eq!(
        found.marks,
        vec![MARK_PRIVATE.to_string(), MARK_TAINTED.to_string()]
    );
    let tainted = found
        .hits
        .iter()
        .find(|h| h.marks.contains(&MARK_TAINTED.to_string()))
        .expect("tainted hit");
    assert!(framed(tainted).starts_with(OUTSIDE_OPEN));
    r.note_read("t1", &found.marks, 30).expect("note");
    assert_eq!(
        r.read_marks(&["t1"]),
        vec![MARK_PRIVATE.to_string(), MARK_TAINTED.to_string()]
    );
    assert!(r.read_marks(&["t2"]).is_empty());
    assert!(r.auto("flight", None).is_empty());
}

#[test]
fn one_bots_search_never_returns_another_bots_chunk() {
    let data = temp_dir();
    let a = Recall::new(&home(&data, "assistant"));
    let b = Recall::new(&home(&data, "helper"));
    a.sync(
        &[doc(KIND_EPISODE, "a1", 10, &[], "Secret garden plans")],
        None,
    )
    .expect("sync a");
    b.sync(
        &[doc(KIND_EPISODE, "b1", 10, &[], "Garden shed paint")],
        None,
    )
    .expect("sync b");
    let from_b = b.search("garden", None, None);
    assert_eq!(from_b.hits.len(), 1);
    assert_eq!(from_b.hits[0].source, "b1");
    let from_a = a.search("garden", None, None);
    assert!(from_a.hits.iter().all(|h| h.source == "a1"));
}

#[test]
fn a_forgotten_entry_is_gone_from_search() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let r = Recall::new(&h);
    let docs = vec![
        doc(KIND_EPISODE, "e1", 10, &[], "Talked about the piano lesson"),
        doc(KIND_CORE, "m1", 11, &[], "Owner plays piano on Sundays"),
    ];
    r.sync(&docs, None).expect("sync");
    assert_eq!(r.search("piano", None, None).hits.len(), 2);
    assert!(r.remove(KIND_EPISODE, "e1").expect("remove"));
    let left = r.search("piano", None, None);
    assert_eq!(left.hits.len(), 1);
    assert_eq!(left.hits[0].source, "m1");
    let synced = r.sync(&docs[..0], None).expect("sync again");
    assert_eq!(synced.removed, 1);
    assert!(r.search("piano", None, None).hits.is_empty());
}

#[test]
fn hybrid_recall_uses_vectors_when_a_model_is_given() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let r = Recall::new(&h);
    let e = Hashed(HashEmbedder::new("hash"));
    r.sync(
        &[doc(KIND_EPISODE, "e1", 10, &[], "Morning walk")],
        Some(&e),
    )
    .expect("sync");
    assert!(r.chunks()[0].vector.is_some());
    let found = r.search("Morning walk", None, Some(&e));
    assert!(found.hybrid);
    assert_eq!(found.hits[0].source, "e1");
    let again = r.sync(
        &[doc(KIND_EPISODE, "e1", 10, &[], "Morning walk")],
        Some(&e),
    );
    assert_eq!(again.expect("sync").added, 0);
}

#[test]
fn search_is_capped_in_hits_and_characters() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let r = Recall::new(&h);
    let long = "tea ".repeat(200);
    let docs: Vec<SourceDoc> = (0..20)
        .map(|i| doc(KIND_EPISODE, &format!("e{i}"), i, &[], &long))
        .collect();
    r.sync(&docs, None).expect("sync");
    let found = r.search("tea", None, None);
    assert!(found.hits.len() <= MAX_HITS);
    let chars: usize = found.hits.iter().map(|h| h.text.chars().count()).sum();
    assert!(chars <= MAX_CHARS);
    let auto = r.auto("tea", None);
    assert!(auto.len() <= AUTO_HITS);
    let text = render_auto(&auto, &|_| "2026-12-11".into());
    assert!(text.starts_with(AUTO_HEAD));
}

#[test]
fn automatic_recall_leaves_out_core_notes_and_search_keeps_them() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let r = Recall::new(&h);
    let docs = vec![
        doc(KIND_CORE, "m1", 11, &[], "Owner plays piano on Sundays"),
        doc(KIND_EPISODE, "e1", 10, &[], "Talked about the piano lesson"),
    ];
    r.sync(&docs, None).expect("sync");
    let auto = r.auto("piano", None);
    let found: Vec<&str> = auto.iter().map(|h| h.source.as_str()).collect();
    assert_eq!(found, ["e1"]);
    assert_eq!(r.search("piano", None, None).hits.len(), 2);
}

#[test]
fn indexed_text_is_masked() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let r = Recall::new(&h);
    let planted = format!("key sk-ant-api03-{}", "x".repeat(40));
    r.sync(&[doc(KIND_EPISODE, "e1", 10, &[], &planted)], None)
        .expect("sync");
    assert!(!r.chunks()[0].text.contains("xxxxxxxxxxxxxxxx"));
}

#[test]
fn core_entries_and_archive_are_indexed() {
    use super::memory::{Core, Entry, Source, Store};
    let entry = |id: &str, text: &str| Entry {
        id: id.into(),
        core: Core::Memory,
        text: text.into(),
        from: Source::Owner,
        at: 5,
        card: None,
        marks: None,
    };
    let store = Store {
        entries: vec![entry("m1", "Likes green tea")],
        archive: vec![entry("m0", "Liked black tea")],
        ..Store::default()
    };
    let docs = core_docs(&store);
    assert_eq!(docs.len(), 2);
}

#[test]
fn conversation_notes_are_capped_masked_and_forgotten() {
    let data = temp_dir();
    let h = home(&data, "assistant");
    let t = Threads::new(&h);
    assert_eq!(t.frame("t1"), "");
    t.set("t1", "Planning the trip").expect("set");
    assert!(t.frame("t1").contains("Planning the trip"));
    assert!(t.set("t1", &"a".repeat(NOTE_CHARS + 1)).is_err());
    assert!(t.set("../x", "no").is_err());
    assert!(t.forget("t1").expect("forget"));
    assert_eq!(t.get("t1"), "");
}
