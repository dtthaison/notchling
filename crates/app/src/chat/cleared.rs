use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use notchling_engine::transcript::conversation;
use notchling_engine::transcript::locate::predecessor;
use notchling_engine::transcript::model::Conversation;
use notchling_engine::transcript::subagents::MAX_BACK;

fn earlier_model(path: &str, name: &str) -> Option<(String, Option<String>)> {
    let mut current = path.to_string();
    for _ in 0..MAX_BACK {
        let before = predecessor(&current, name)?;
        let read = conversation::read_shared(&before);
        if let Some(model) = &read.facts.model {
            return Some((model.clone(), read.facts.effort.clone()));
        }
        current = before;
    }
    None
}

struct Copied {
    source: Arc<Conversation>,
    model: String,
    result: Arc<Conversation>,
    bytes: usize,
    used: u64,
}

type Carried = HashMap<String, Copied>;

pub const CARRIED_KEEP: usize = 16;

const CARRIED_BYTES: usize = 8_000_000;

fn tick() -> u64 {
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    CLOCK.fetch_add(1, Ordering::Relaxed)
}

fn keep_copy(
    cache: &mut Carried,
    path: &str,
    source: Arc<Conversation>,
    model: String,
    result: Arc<Conversation>,
) {
    make_room(cache, path);
    let bytes = conversation::weight(&source) + conversation::weight(&result);
    let copied = Copied {
        source,
        model,
        result,
        bytes,
        used: tick(),
    };
    cache.insert(path.to_string(), copied);
    while bytes_of(cache) > CARRIED_BYTES {
        let others = cache.iter().filter(|(other, _)| other.as_str() != path);
        let oldest = others.min_by_key(|(_, copied)| copied.used);
        let Some(oldest) = oldest.map(|(other, _)| other.clone()) else {
            break;
        };
        cache.remove(&oldest);
    }
}

fn bytes_of(cache: &Carried) -> usize {
    cache.values().map(|copied| copied.bytes).sum()
}

pub fn held() -> (usize, usize) {
    let cache = carried_cache().lock().unwrap_or_else(|e| e.into_inner());
    (cache.len(), bytes_of(&cache))
}

fn make_room<V>(cache: &mut HashMap<String, V>, path: &str) {
    if !cache.contains_key(path) && cache.len() >= CARRIED_KEEP {
        cache.clear();
    }
}

fn carried_cache() -> &'static Mutex<Carried> {
    static CACHE: OnceLock<Mutex<Carried>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn with_model(path: &str, name: &str, read: Arc<Conversation>) -> Arc<Conversation> {
    if read.facts.model.is_some() {
        return read;
    }
    let Some((model, effort)) = earlier_model(path, name) else {
        return read;
    };
    let mut cache = carried_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(copied) = cache.get_mut(path) {
        if Arc::ptr_eq(&copied.source, &read) && copied.model == model {
            copied.used = tick();
            return copied.result.clone();
        }
    }
    let mut copy = (*read).clone();
    copy.facts.model = Some(model.clone());
    if copy.facts.effort.is_none() {
        copy.facts.effort = effort;
    }
    let result = Arc::new(copy);
    keep_copy(&mut cache, path, read, model, result.clone());
    result
}

pub use notchling_engine::transcript::subagents::chain;
pub use notchling_engine::transcript::subagents::list_across_clears as subagents;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;
    use notchling_engine::transcript::subagents::{Status, Subagent};
    use std::time::Duration;

    fn tick() {
        std::thread::sleep(Duration::from_millis(50));
    }

    fn named(agent: &str) -> String {
        format!(r#"{{"type":"agent-name","agentName":"{agent}"}}"#) + "\n"
    }

    fn cleared(agent: &str) -> String {
        format!(r#"{{"type":"system","agentName":"{agent}","content":"SessionStart:clear"}}"#)
            + "\n"
    }

    fn reply(model: &str) -> String {
        format!(
            r#"{{"type":"assistant","uuid":"a1","timestamp":"2026-11-12T10:00:00Z","message":{{"id":"m1","role":"assistant","model":"{model}","content":[{{"type":"text","text":"hi"}}]}}}}"#
        ) + "\n"
    }

    #[test]
    fn a_cleared_session_keeps_the_model_it_ran_with() {
        let s = Scratch::new("cleared-model");
        s.write(
            "p/old.jsonl",
            &(named("worker") + &reply("claude-opus-5-5")),
        );
        tick();
        let new = s.write("p/new.jsonl", &cleared("worker"));
        let path = new.to_string_lossy().into_owned();
        let read = conversation::read_shared(&path);
        assert_eq!(read.facts.model, None, "the new transcript names no model");
        let shown = with_model(&path, "worker", read.clone());
        assert_eq!(shown.facts.model.as_deref(), Some("claude-opus-5-5"));
        assert!(Arc::ptr_eq(&shown, &with_model(&path, "worker", read)));
    }

    #[test]
    fn the_carried_copies_never_pass_their_budget() {
        let mut cache: HashMap<String, u8> = HashMap::new();
        for n in 0..(CARRIED_KEEP * 3) {
            let path = format!("p/{n}.jsonl");
            make_room(&mut cache, &path);
            cache.insert(path, 0);
            assert!(cache.len() <= CARRIED_KEEP);
        }
        let kept = cache.keys().next().cloned().expect("one kept");
        let before = cache.len();
        make_room(&mut cache, &kept);
        assert_eq!(
            cache.len(),
            before,
            "a path already kept is replaced in place"
        );
    }

    fn of_size(bytes: usize) -> Arc<Conversation> {
        use notchling_engine::transcript::model::{ChatItem, ItemKind};
        let mut conversation = Conversation::default();
        conversation.items.push(ChatItem {
            id: "a".to_owned(),
            kind: ItemKind::Assistant {
                text: "x".repeat(bytes),
            },
            date: None,
        });
        Arc::new(conversation)
    }

    #[test]
    fn the_carried_copies_are_held_under_their_bytes_and_the_newest_stays() {
        let mut cache = Carried::new();
        for n in 0..6 {
            let path = format!("p/{n}.jsonl");
            let size = of_size(1_500_000);
            keep_copy(&mut cache, &path, size.clone(), "m".to_owned(), size);
        }
        assert!(bytes_of(&cache) <= 8_000_000, "{}", bytes_of(&cache));
        assert!(cache.contains_key("p/5.jsonl"), "the newest stays");
        assert!(cache.contains_key("p/4.jsonl"), "then the one before");
        assert!(!cache.contains_key("p/0.jsonl"), "the oldest goes first");

        let huge = of_size(20_000_000);
        keep_copy(
            &mut cache,
            "p/huge.jsonl",
            huge.clone(),
            "m".to_owned(),
            huge,
        );
        assert_eq!(cache.keys().collect::<Vec<_>>(), ["p/huge.jsonl"]);
    }

    #[test]
    fn a_session_with_its_own_model_or_no_clear_is_left_alone() {
        let s = Scratch::new("cleared-own");
        s.write(
            "p/old.jsonl",
            &(named("worker") + &reply("claude-opus-5-5")),
        );
        tick();
        let new = s.write(
            "p/new.jsonl",
            &(cleared("worker") + &reply("claude-sonnet-5-5")),
        );
        let path = new.to_string_lossy().into_owned();
        let read = conversation::read_shared(&path);
        let shown = with_model(&path, "worker", read.clone());
        assert!(Arc::ptr_eq(&shown, &read));
        assert_eq!(shown.facts.model.as_deref(), Some("claude-sonnet-5-5"));

        let lone = s.write("q/lone.jsonl", &named("worker"));
        let lone = lone.to_string_lossy().into_owned();
        let read = conversation::read_shared(&lone);
        assert_eq!(with_model(&lone, "worker", read).facts.model, None);
    }

    fn now() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64()
    }

    fn agent(s: &Scratch, folder: &str, id: &str, description: &str, tail: &str) {
        s.write(
            &format!("{folder}/subagents/agent-{id}.jsonl"),
            &format!("{{}}\n{tail}"),
        );
        s.write(
            &format!("{folder}/subagents/agent-{id}.meta.json"),
            &format!(r#"{{"description":"{description}","requestShape":"background"}}"#),
        );
    }

    fn notified(id: &str) -> String {
        format!(
            r#"{{"type":"queue-operation","operation":"enqueue","content":"<task-notification>\n<task-id>{id}</task-id>\n<status>completed</status>\n</task-notification>"}}"#
        ) + "\n"
    }

    fn status_of(list: &[Subagent], id: &str) -> Status {
        list.iter()
            .find(|a| a.own_id() == id)
            .expect("listed")
            .status
    }

    #[test]
    fn every_subagent_of_the_cleared_transcript_carries_over_not_only_the_running_ones() {
        let s = Scratch::new("cleared-subagents");
        s.write("p/old.jsonl", &named("worker"));
        agent(&s, "p/old", "run", "Still going", "");
        agent(
            &s,
            "p/old",
            "done",
            "Port it",
            "Report delivered to your caller\n",
        );
        tick();
        let new = s.write("p/new.jsonl", &cleared("worker"));
        let carried = subagents(&new.to_string_lossy(), "worker", &HashMap::new(), now());
        let mut ids: Vec<&str> = carried.iter().map(|a| a.own_id()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["done", "run"]);
        assert_eq!(status_of(&carried, "done"), Status::Completed);
        assert_eq!(status_of(&carried, "run"), Status::Running);
    }

    #[test]
    fn a_completion_noted_in_a_later_transcript_ends_an_earlier_subagent() {
        let s = Scratch::new("cleared-finished");
        s.write("p/a.jsonl", &(named("worker") + &notified("viaold")));
        agent(&s, "p/a", "viaold", "Noted in its own transcript", "");
        agent(&s, "p/a", "viacurrent", "Noted after the clears", "");
        agent(&s, "p/a", "open", "Not noted", "");
        tick();
        s.write("p/b.jsonl", &cleared("worker"));
        agent(&s, "p/b", "viamiddle", "Noted after the first clear", "");
        tick();
        let current = s.write("p/c.jsonl", &cleared("worker"));
        let mut finished = HashMap::new();
        finished.insert("viacurrent".to_string(), "completed".to_string());
        finished.insert("viamiddle".to_string(), "failed".to_string());
        let list = subagents(&current.to_string_lossy(), "worker", &finished, now());
        assert_eq!(status_of(&list, "viaold"), Status::Completed);
        assert_eq!(status_of(&list, "viacurrent"), Status::Completed);
        assert_eq!(status_of(&list, "viamiddle"), Status::Failed);
        assert_eq!(status_of(&list, "open"), Status::Running);
    }

    #[cfg(unix)]
    #[test]
    fn a_subagent_continued_in_the_new_folder_keeps_the_description_of_the_old_one() {
        let s = Scratch::new("cleared-continued-agent");
        s.write("p/old.jsonl", &named("worker"));
        agent(&s, "p/old", "go", "Port it", "");
        tick();
        let new = s.write("p/new.jsonl", &cleared("worker"));
        let continued = s.write("p/new/subagents/agent-go.jsonl", "{}\n");
        let list = subagents(&new.to_string_lossy(), "worker", &HashMap::new(), now());
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, continued.to_string_lossy());
        assert_eq!(list[0].description, "Port it");
        assert!(list[0].background);
    }

    #[test]
    fn without_a_clear_the_list_is_the_transcripts_own() {
        let s = Scratch::new("cleared-none");
        let lone = s.write("p/lone.jsonl", &named("worker"));
        agent(&s, "p/lone", "mine", "Mine", "");
        let list = subagents(&lone.to_string_lossy(), "worker", &HashMap::new(), now());
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].description, "Mine");
    }
}

#[cfg(test)]
#[path = "cleared_continued_tests.rs"]
mod continued_tests;
