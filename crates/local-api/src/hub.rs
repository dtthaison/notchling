use crate::framing::MAX_LINE;
use crate::outgoing::{EventLines, Outgoing};
use crate::transport::Stream;
use crate::wire::{ClientCounts, ClientKind, Tier};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::net::Shutdown;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

struct Entry {
    kind: Option<ClientKind>,
    tier: Tier,
    topics: Vec<String>,
    owner: Option<String>,
    reads_as_app: bool,
    max_line: usize,
    out: Outgoing,
    stream: Arc<Stream>,
}

#[derive(Default)]
pub(crate) struct Hub {
    entries: Mutex<HashMap<u64, Entry>>,
    next: AtomicU64,
}

impl Hub {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn add(&self, tier: Tier, out: Outgoing, stream: Arc<Stream>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        self.entries().insert(
            id,
            Entry {
                kind: None,
                tier,
                topics: Vec::new(),
                owner: None,
                reads_as_app: false,
                max_line: MAX_LINE,
                out,
                stream,
            },
        );
        id
    }

    pub(crate) fn hello(&self, id: u64, kind: ClientKind, tier: Tier, max_line: usize) {
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.max_line = max_line;
            entry.kind = Some(kind);
            entry.tier = tier;
        }
    }

    pub(crate) fn subscribe(
        &self,
        id: u64,
        topics: &[String],
        owner: Option<&str>,
        reads_as_app: bool,
    ) {
        if let Some(entry) = self.entries().get_mut(&id) {
            entry.reads_as_app = reads_as_app;
            if let Some(owner) = owner {
                entry.owner = Some(owner.to_string());
            }
            for topic in topics {
                if !entry.topics.contains(topic) {
                    entry.topics.push(topic.clone());
                }
            }
        }
    }

    pub(crate) fn forget(&self, id: u64) {
        self.entries().remove(&id);
    }

    pub(crate) fn len(&self) -> usize {
        self.entries().len()
    }

    pub(crate) fn there_and_gone(&self) -> (usize, usize) {
        let entries = self.entries();
        let there = entries
            .values()
            .filter(|e| crate::still_there::peer_there(&e.stream))
            .count();
        (there, entries.len() - there)
    }

    pub(crate) fn app_attached(&self) -> bool {
        self.entries()
            .values()
            .any(|e| e.kind.is_some() && e.tier == Tier::App)
    }

    pub(crate) fn app_client_attached(&self) -> bool {
        self.entries()
            .values()
            .any(|e| e.kind == Some(ClientKind::App) && e.tier == Tier::App)
    }

    pub(crate) fn app_client_following(&self, topic: &str) -> bool {
        self.entries().values().any(|e| {
            e.kind == Some(ClientKind::App)
                && e.tier == Tier::App
                && e.topics.iter().any(|t| t == topic)
        })
    }

    pub(crate) fn followed(&self, topic: &str) -> bool {
        self.entries()
            .values()
            .any(|e| e.topics.iter().any(|t| t == topic))
    }

    pub(crate) fn counts(&self) -> ClientCounts {
        let mut counts = ClientCounts::default();
        for entry in self.entries().values() {
            match entry.kind {
                Some(ClientKind::App) => counts.app += 1,
                Some(ClientKind::Cli) => counts.cli += 1,
                Some(ClientKind::Hook) => counts.hook += 1,
                Some(ClientKind::Node) | None => {}
            }
        }
        counts
    }

    pub(crate) fn publish(&self, topic: &str, event: &str, data: &Value) -> usize {
        if topic.starts_with(crate::wire::topics::MINE_PREFIX) {
            return 0;
        }
        self.publish_where(topic, event, data, |_| true)
    }

    pub(crate) fn publish_to(&self, owner: &str, topic: &str, event: &str, data: &Value) -> usize {
        self.publish_where(topic, event, data, |e| e.owner.as_deref() == Some(owner))
    }

    pub(crate) fn publish_by_tier(
        &self,
        topic: &str,
        event: &str,
        app: &Value,
        agents: &Value,
    ) -> usize {
        if topic.starts_with(crate::wire::topics::MINE_PREFIX) {
            return 0;
        }
        let is_app = |e: &Entry| e.reads_as_app && e.tier == Tier::App;
        self.publish_where(topic, event, app, is_app)
            + self.publish_where(topic, event, agents, |e| !is_app(e))
    }

    fn publish_where(
        &self,
        topic: &str,
        event: &str,
        data: &Value,
        wanted: impl Fn(&Entry) -> bool,
    ) -> usize {
        let follows = |e: &Entry| wanted(e) && e.topics.iter().any(|t| t == topic);
        let lengths: BTreeSet<usize> = self
            .entries()
            .values()
            .filter(|e| follows(e))
            .map(|e| e.max_line)
            .collect();
        if lengths.is_empty() {
            return 0;
        }
        let mut lines = EventLines::new(event, data);
        for length in lengths {
            lines.within(length);
        }
        let mut entries = self.entries();
        let mut sent = 0;
        let mut dropped = Vec::new();
        for (id, entry) in entries.iter().filter(|(_, e)| follows(e)) {
            let Some(line) = lines.within(entry.max_line) else {
                continue;
            };
            match entry.out.offer(line) {
                true => sent += 1,
                false => dropped.push(*id),
            }
        }
        for id in dropped {
            if let Some(entry) = entries.remove(&id) {
                let _ = entry.stream.shutdown(Shutdown::Both);
            }
        }
        sent
    }

    pub(crate) fn close_all(&self) {
        for (_, entry) in self.entries().drain() {
            let _ = entry.stream.shutdown(Shutdown::Both);
        }
    }
}
