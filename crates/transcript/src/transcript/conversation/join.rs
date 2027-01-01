use super::{held, session_cursors};
use crate::transcript::continued;
use crate::transcript::limits;
use crate::transcript::model::{ChatItem, Conversation, ItemKind, SessionFacts};
use crate::transcript::open;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const MAX_EARLIER_ITEMS: usize = 1000;
const MAX_JOINED: usize = 100;

struct Joined {
    own: Arc<Conversation>,
    earlier: Vec<Arc<Conversation>>,
    result: Arc<Conversation>,
    weight: usize,
    used: u64,
}

#[derive(Default)]
struct Cache {
    joined: HashMap<String, Joined>,
    clock: u64,
}

impl Cache {
    fn known(
        &mut self,
        path: &str,
        own: &Arc<Conversation>,
        earlier: &[Arc<Conversation>],
    ) -> Option<Arc<Conversation>> {
        self.clock += 1;
        let known = self.joined.get_mut(path)?;
        if !Arc::ptr_eq(&known.own, own) || !same(&known.earlier, earlier) {
            return None;
        }
        known.used = self.clock;
        Some(known.result.clone())
    }

    fn keep(&mut self, path: &str, mut joined: Joined) {
        joined.used = self.clock;
        self.joined.insert(path.to_string(), joined);
        let mut bytes: usize = self.joined.values().map(|j| j.weight).sum();
        while self.joined.len() > MAX_JOINED || bytes > limits::current().joined_bytes {
            let others = self.joined.iter();
            let others = others.filter(|(k, _)| k.as_str() != path && !open::is_open(k));
            let oldest = others.min_by_key(|(_, j)| j.used).map(|(k, _)| k.clone());
            let Some(removed) = oldest.and_then(|k| self.joined.remove(&k)) else {
                break;
            };
            bytes = bytes.saturating_sub(removed.weight);
        }
    }
}

pub(super) fn held() -> (usize, usize) {
    let cache = cache();
    let bytes = cache.joined.values().map(|j| j.weight).sum();
    (cache.joined.len(), bytes)
}

fn cache() -> MutexGuard<'static, Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

fn empty() -> Arc<Conversation> {
    static EMPTY: OnceLock<Arc<Conversation>> = OnceLock::new();
    EMPTY.get_or_init(Arc::default).clone()
}

fn same(a: &[Arc<Conversation>], b: &[Arc<Conversation>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Arc::ptr_eq(x, y))
}

pub(super) fn is_message_item(kind: &ItemKind) -> bool {
    matches!(kind, ItemKind::User { .. } | ItemKind::Assistant { .. })
}

fn has_messages(conversation: &Conversation) -> bool {
    conversation.items.iter().any(|i| is_message_item(&i.kind))
}

pub fn earlier_message_paths(path: &str) -> Vec<String> {
    let own = session_cursors().read(path).unwrap_or_else(empty);
    earlier_sources(path, &own).0
}

fn earlier_sources(path: &str, own: &Conversation) -> (Vec<String>, Vec<Arc<Conversation>>) {
    if has_messages(own) {
        return (Vec::new(), Vec::new());
    }
    let mut before = continued::earlier(path);
    let mut earlier: Vec<Arc<Conversation>> = Vec::new();
    for earlier_path in before.iter().rev() {
        let read = session_cursors().read(earlier_path).unwrap_or_else(empty);
        let messages = has_messages(&read);
        earlier.push(read);
        if messages {
            break;
        }
    }
    earlier.reverse();
    before.drain(..before.len() - earlier.len());
    (before, earlier)
}

pub(super) fn read(path: &str) -> Arc<Conversation> {
    let own = session_cursors().read(path).unwrap_or_else(empty);
    let (before, earlier) = earlier_sources(path, &own);
    open::joined_with(path, &before);
    if earlier.is_empty() {
        cache().joined.remove(path);
        return own;
    }
    if let Some(result) = cache().known(path, &own, &earlier) {
        return result;
    }
    let result = Arc::new(join(&own, &before, &earlier));
    let weight = held::bytes(&result) + earlier.iter().map(held::bytes).sum::<usize>();
    let mut cache = cache();
    if let Some(result) = cache.known(path, &own, &earlier) {
        return result;
    }
    let joined = Joined {
        own,
        earlier,
        result: result.clone(),
        weight,
        used: 0,
    };
    cache.keep(path, joined);
    result
}

fn join(own: &Conversation, paths: &[String], earlier: &[Arc<Conversation>]) -> Conversation {
    let mut items: Vec<ChatItem> = Vec::new();
    for (path, before) in paths.iter().zip(earlier) {
        let from = Path::new(path)
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        items.extend(before.items.iter().map(|item| earlier_item(&from, item)));
    }
    if items.len() > MAX_EARLIER_ITEMS {
        items.drain(..items.len() - MAX_EARLIER_ITEMS);
    }
    items.extend(own.items.iter().cloned());
    let mut joined = own.clone();
    joined.items = items;
    joined.facts = facts(&own.facts, earlier);
    let mut finished = HashMap::new();
    for before in earlier {
        finished.extend(before.finished_agents.clone());
    }
    finished.extend(own.finished_agents.clone());
    joined.finished_agents = finished;
    joined
}

fn earlier_item(from: &str, item: &ChatItem) -> ChatItem {
    let mut item = item.clone();
    item.id = format!("{from}:{}", item.id);
    if let ItemKind::Tools(calls) = &mut item.kind {
        for call in calls {
            call.finished = true;
        }
    }
    item
}

fn facts(own: &SessionFacts, earlier: &[Arc<Conversation>]) -> SessionFacts {
    let mut facts = own.clone();
    let mut files: Vec<String> = Vec::new();
    for before in earlier {
        let f = &before.facts;
        facts.input_tokens = facts.input_tokens.saturating_add(f.input_tokens);
        facts.output_tokens = facts.output_tokens.saturating_add(f.output_tokens);
        facts.cached_tokens = facts.cached_tokens.saturating_add(f.cached_tokens);
        facts.turns = facts.turns.saturating_add(f.turns);
        facts.commands = facts.commands.saturating_add(f.commands);
        for file in &f.files {
            if !files.contains(file) {
                files.push(file.clone());
            }
        }
    }
    for file in &own.files {
        if !files.contains(file) {
            files.push(file.clone());
        }
    }
    facts.files = files;
    for before in earlier.iter().rev() {
        let f = &before.facts;
        if facts.model.is_none() {
            facts.model.clone_from(&f.model);
        }
        if facts.effort.is_none() {
            facts.effort.clone_from(&f.effort);
        }
        if facts.mode.is_none() {
            facts.mode.clone_from(&f.mode);
        }
        if facts.branch.is_none() {
            facts.branch.clone_from(&f.branch);
        }
        if facts.context_tokens == 0 {
            facts.context_tokens = f.context_tokens;
        }
    }
    facts
}
