use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;

use super::episodes::{Episode, MARK_PRIVATE, MARK_TAINTED};
use super::home::{hex, write_atomic, BotHome};
use super::memory::Store;

pub const MAX_HITS: usize = 8;
pub const MAX_CHARS: usize = 2000;
pub const AUTO_HITS: usize = 3;
pub const AUTO_CHARS: usize = 800;
pub const MAX_SEARCHES: usize = 10;
pub const MAX_BYTES: usize = 50 * 1024 * 1024;
pub const FLOOR: f32 = 0.80;
pub const KIND_EPISODE: &str = "episode";
pub const KIND_CORE: &str = "core";
pub const KIND_ARCHIVE: &str = "archive";
pub const AUTO_HEAD: &str = "## Possibly related (notes from memory)";
pub const OUTSIDE_OPEN: &str = "<outside-data>";
pub const OUTSIDE_CLOSE: &str = "</outside-data>";
const INDEX_FILE: &str = "chunks.json";
const READS_FILE: &str = "reads.jsonl";
const ACTIVE_DIR: &str = "active";
const READS_KEEP: usize = 2000;
const FULL_FILE: &str = "full";
const SEARCHES_FILE: &str = "searches.json";
pub const SEARCHES_KEEP: usize = 500;
const RRF_K: f64 = 60.0;

pub trait RecallEmbed: Send + Sync {
    fn model(&self) -> String;
    fn query(&self, text: &str) -> Option<Vec<f32>>;
    fn index(&self, texts: &[&str]) -> Option<Vec<Vec<f32>>>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    pub kind: String,
    pub source: String,
    pub when: i64,
    pub hash: String,
    #[serde(default)]
    pub marks: Vec<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector: Option<Vec<f32>>,
}

impl Chunk {
    fn key(&self) -> (String, String) {
        (self.kind.clone(), self.source.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceDoc {
    pub kind: String,
    pub source: String,
    pub when: i64,
    pub marks: Vec<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub kind: String,
    pub source: String,
    pub when: i64,
    pub marks: Vec<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub marks: Vec<String>,
    pub hybrid: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub added: usize,
    pub removed: usize,
    pub chunks: usize,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecallError {
    Full,
    Io(String),
}

impl RecallError {
    pub fn code(&self) -> &'static str {
        match self {
            RecallError::Full => "recall_full",
            RecallError::Io(_) => "io",
        }
    }
}

impl From<std::io::Error> for RecallError {
    fn from(e: std::io::Error) -> RecallError {
        RecallError::Io(e.to_string())
    }
}

pub fn dir(home: &BotHome) -> PathBuf {
    home.root().join("memory").join("recall")
}

pub fn episode_doc(ep: &Episode) -> SourceDoc {
    SourceDoc {
        kind: KIND_EPISODE.into(),
        source: ep.id.clone(),
        when: ep.when,
        marks: ep.marks.clone(),
        text: ep.summary.clone(),
    }
}

pub fn core_docs(store: &Store) -> Vec<SourceDoc> {
    let live = store.entries.iter().map(|e| (KIND_CORE, e));
    let old = store.archive.iter().map(|e| (KIND_ARCHIVE, e));
    live.chain(old)
        .map(|(kind, e)| SourceDoc {
            kind: kind.into(),
            source: e.id.clone(),
            when: e.at,
            marks: e.approved_marks().marks(),
            text: e.text.clone(),
        })
        .collect()
}

fn hash_of(doc: &SourceDoc) -> String {
    let mut h = Sha256::new();
    h.update(doc.text.as_bytes());
    for m in &doc.marks {
        h.update([0u8]);
        h.update(m.as_bytes());
    }
    hex(&h.finalize()[..16])
}

pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

fn clean_marks(marks: &[String]) -> Vec<String> {
    let set: BTreeSet<String> = marks
        .iter()
        .filter(|m| m.as_str() == MARK_TAINTED || m.as_str() == MARK_PRIVATE)
        .cloned()
        .collect();
    set.into_iter().collect()
}

pub fn defuse(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        if c == '<' {
            let rest = lower[i + 1..].trim_start();
            let rest = rest.strip_prefix('/').unwrap_or(rest).trim_start();
            if rest.starts_with("outside-data") {
                out.push('\u{2039}');
                continue;
            }
        }
        out.push(c);
    }
    out
}

pub fn frame_marked(text: &str, marks: &[String]) -> String {
    if marks.iter().any(|m| m == MARK_TAINTED) {
        format!("{OUTSIDE_OPEN}\n{}\n{OUTSIDE_CLOSE}", defuse(text))
    } else {
        defuse(text)
    }
}

pub fn framed(hit: &Hit) -> String {
    frame_marked(&hit.text, &hit.marks)
}

pub fn render_auto(hits: &[Hit], day: &dyn Fn(i64) -> String) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let mut out = String::from(AUTO_HEAD);
    out.push('\n');
    for h in hits {
        out.push_str(&format!(
            "- ({}, {}) {}\n",
            day(h.when),
            h.kind,
            defuse(&h.text)
        ));
    }
    out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Searched {
    run: String,
    at: i64,
    n: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ReadRow {
    run: String,
    at: i64,
    marks: Vec<String>,
}

pub struct Recall {
    dir: PathBuf,
    cap: usize,
}

impl Recall {
    pub fn new(home: &BotHome) -> Recall {
        Recall {
            dir: dir(home),
            cap: MAX_BYTES,
        }
    }

    pub fn with_cap(home: &BotHome, cap: usize) -> Recall {
        Recall {
            dir: dir(home),
            cap,
        }
    }

    pub fn chunks(&self) -> Vec<Chunk> {
        std::fs::read(self.dir.join(INDEX_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn full(&self) -> bool {
        self.dir.join(FULL_FILE).exists()
    }

    fn save(&self, chunks: &[Chunk]) -> Result<(), RecallError> {
        let (_, bytes, full) = self.fit(chunks)?;
        std::fs::create_dir_all(&self.dir)?;
        if full {
            write_atomic(&self.dir.join(FULL_FILE), b"1")?;
        }
        write_atomic(&self.dir.join(INDEX_FILE), &bytes)?;
        Ok(())
    }

    fn fit(&self, chunks: &[Chunk]) -> Result<(Vec<Chunk>, Vec<u8>, bool), RecallError> {
        let mut chunks = chunks.to_vec();
        let mut bytes = serde_json::to_vec(&chunks).map_err(|e| RecallError::Io(e.to_string()))?;
        let full = bytes.len() > self.cap;
        if full {
            for c in chunks.iter_mut() {
                c.model = None;
                c.vector = None;
            }
            chunks.sort_by_key(|c| std::cmp::Reverse(c.when));
            let mut used = 2;
            let mut keep = 0;
            for c in &chunks {
                let size = serde_json::to_vec(c).map(|b| b.len()).unwrap_or(usize::MAX) + 1;
                if used + size > self.cap {
                    break;
                }
                used += size;
                keep += 1;
            }
            chunks.truncate(keep);
            bytes = serde_json::to_vec(&chunks).map_err(|e| RecallError::Io(e.to_string()))?;
        }
        Ok((chunks, bytes, full))
    }

    fn fresh(&self, docs: &[SourceDoc]) -> (Vec<Chunk>, usize, usize, usize) {
        let old = self.chunks();
        let before = old.len();
        let mut by_key: HashMap<(String, String), Chunk> =
            old.into_iter().map(|c| (c.key(), c)).collect();
        let mut out: Vec<Chunk> = Vec::with_capacity(docs.len());
        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut added = 0;
        for doc in docs {
            let key = (doc.kind.clone(), doc.source.clone());
            if doc.text.trim().is_empty() || !seen.insert(key.clone()) {
                continue;
            }
            let text = crate::bots::outputs_scan::mask(&doc.text).0;
            let doc = SourceDoc {
                text,
                marks: clean_marks(&doc.marks),
                ..doc.clone()
            };
            let hash = hash_of(&doc);
            match by_key.remove(&key) {
                Some(c) if c.hash == hash => out.push(c),
                _ => {
                    added += 1;
                    out.push(Chunk {
                        kind: doc.kind,
                        source: doc.source,
                        when: doc.when,
                        hash,
                        marks: doc.marks,
                        text: doc.text,
                        model: None,
                        vector: None,
                    });
                }
            }
        }
        (out, added, by_key.len(), before)
    }

    pub fn view(&self, docs: &[SourceDoc]) -> Vec<Chunk> {
        self.fresh(docs).0
    }

    pub fn sync(
        &self,
        docs: &[SourceDoc],
        embed: Option<&dyn RecallEmbed>,
    ) -> Result<Synced, RecallError> {
        let (mut out, added, removed, before) = self.fresh(docs);
        if self.full() {
            let (kept, bytes, _) = self.fit(&out)?;
            let key = |c: &Chunk| (c.kind.clone(), c.source.clone(), c.hash.clone());
            let was: BTreeSet<_> = self.chunks().iter().map(key).collect();
            if kept.iter().map(key).collect::<BTreeSet<_>>() != was {
                write_atomic(&self.dir.join(INDEX_FILE), &bytes)?;
            }
            return Ok(Synced {
                added,
                removed,
                chunks: kept.len(),
                failed: false,
            });
        }
        let mut embedded = false;
        let mut failed = false;
        if let Some(e) = embed {
            let model = e.model();
            let need: Vec<usize> = (0..out.len())
                .filter(|&i| out[i].model.as_deref() != Some(model.as_str()))
                .collect();
            if !need.is_empty() {
                let texts: Vec<&str> = need.iter().map(|&i| out[i].text.as_str()).collect();
                match e.index(&texts).filter(|v| v.len() == need.len()) {
                    Some(vectors) => {
                        for (i, v) in need.into_iter().zip(vectors) {
                            out[i].model = Some(model.clone());
                            out[i].vector = Some(v);
                        }
                        embedded = true;
                    }
                    None => failed = true,
                }
            }
        }
        if added > 0 || removed > 0 || embedded || before != out.len() {
            self.save(&out)?;
        }
        Ok(Synced {
            added,
            removed,
            chunks: out.len(),
            failed,
        })
    }

    pub fn remove(&self, kind: &str, source: &str) -> Result<bool, RecallError> {
        let mut chunks = self.chunks();
        let n = chunks.len();
        chunks.retain(|c| !(c.kind == kind && c.source == source));
        if chunks.len() == n {
            return Ok(false);
        }
        self.save(&chunks)?;
        Ok(true)
    }

    pub fn clear(&self) -> Result<(), RecallError> {
        let _ = std::fs::remove_file(self.dir.join(FULL_FILE));
        match std::fs::remove_file(self.dir.join(INDEX_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn ranked(
        all: Vec<Chunk>,
        query: &str,
        since: Option<i64>,
        embed: Option<&dyn RecallEmbed>,
    ) -> (Vec<Chunk>, bool) {
        let chunks: Vec<Chunk> = all
            .into_iter()
            .filter(|c| since.is_none_or(|s| c.when >= s))
            .collect();
        let terms: BTreeSet<String> = words(query).into_iter().collect();
        let n = chunks.len() as f64;
        let bags: Vec<HashSet<String>> = chunks
            .iter()
            .map(|c| words(&c.text).into_iter().collect())
            .collect();
        let df = |t: &String| bags.iter().filter(|b| b.contains(t)).count() as f64;
        let idf: Vec<(String, f64)> = terms
            .iter()
            .map(|t| (t.clone(), (1.0 + n / (1.0 + df(t))).ln()))
            .collect();
        let mut text: Vec<(usize, f64)> = bags
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let s: f64 = idf
                    .iter()
                    .filter(|(t, _)| b.contains(t))
                    .map(|(_, w)| w)
                    .sum();
                (i, s)
            })
            .filter(|(_, s)| *s > 0.0)
            .collect();
        text.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(chunks[b.0].when.cmp(&chunks[a.0].when))
        });
        let mut lists: Vec<Vec<usize>> = vec![text.iter().map(|(i, _)| *i).collect()];
        let mut hybrid = false;
        if let Some(e) = embed {
            let model = e.model();
            if let Some(q) = e.query(query) {
                hybrid = true;
                let mut near: Vec<(usize, f32)> = chunks
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.model.as_deref() == Some(model.as_str()))
                    .filter_map(|(i, c)| c.vector.as_ref().map(|v| (i, cosine(&q, v))))
                    .filter(|(_, s)| *s >= FLOOR)
                    .collect();
                near.sort_by(|a, b| b.1.total_cmp(&a.1));
                lists.push(near.into_iter().map(|(i, _)| i).collect());
            }
        }
        let mut score: HashMap<usize, f64> = HashMap::new();
        for list in &lists {
            for (rank, i) in list.iter().enumerate() {
                *score.entry(*i).or_default() += 1.0 / (RRF_K + rank as f64 + 1.0);
            }
        }
        let mut order: Vec<(usize, f64)> = score.into_iter().collect();
        order.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(chunks[b.0].when.cmp(&chunks[a.0].when))
        });
        let mut slots: Vec<Option<Chunk>> = chunks.into_iter().map(Some).collect();
        let out = order
            .into_iter()
            .filter_map(|(i, _)| slots[i].take())
            .collect();
        (out, hybrid)
    }

    fn take(chunks: Vec<Chunk>, hits: usize, chars: usize) -> Vec<Hit> {
        let mut out = Vec::new();
        let mut used = 0;
        for c in chunks {
            if out.len() >= hits || used >= chars {
                break;
            }
            let text: String = c.text.chars().take(chars - used).collect();
            used += text.chars().count();
            out.push(Hit {
                kind: c.kind,
                source: c.source,
                when: c.when,
                marks: c.marks,
                text,
            });
        }
        out
    }

    pub fn search(
        &self,
        query: &str,
        since: Option<i64>,
        embed: Option<&dyn RecallEmbed>,
    ) -> Found {
        Self::search_in(self.chunks(), query, since, embed)
    }

    pub fn search_in(
        chunks: Vec<Chunk>,
        query: &str,
        since: Option<i64>,
        embed: Option<&dyn RecallEmbed>,
    ) -> Found {
        let (ranked, hybrid) = Self::ranked(chunks, query, since, embed);
        let hits = Self::take(ranked, MAX_HITS, MAX_CHARS);
        let marks: BTreeSet<String> = hits.iter().flat_map(|h| h.marks.clone()).collect();
        Found {
            hits,
            marks: marks.into_iter().collect(),
            hybrid,
        }
    }

    pub fn auto(&self, query: &str, embed: Option<&dyn RecallEmbed>) -> Vec<Hit> {
        Self::auto_in(self.chunks(), query, embed)
    }

    pub fn auto_in(chunks: Vec<Chunk>, query: &str, embed: Option<&dyn RecallEmbed>) -> Vec<Hit> {
        let (ranked, _) = Self::ranked(chunks, query, None, embed);
        let other = |c: &Chunk| c.kind != KIND_CORE && c.marks.is_empty();
        let clean: Vec<Chunk> = ranked.into_iter().filter(other).collect();
        Self::take(clean, AUTO_HITS, AUTO_CHARS)
    }

    fn rows(&self) -> Vec<ReadRow> {
        std::fs::read_to_string(self.dir.join(READS_FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<ReadRow>(l).ok())
            .collect()
    }

    fn write_rows(&self, rows: &[ReadRow]) -> Result<(), RecallError> {
        let mut text = String::new();
        for r in rows {
            text.push_str(&serde_json::to_string(r).map_err(|e| RecallError::Io(e.to_string()))?);
            text.push('\n');
        }
        write_atomic(&self.dir.join(READS_FILE), text.as_bytes())?;
        Ok(())
    }

    pub fn note_read(&self, run: &str, marks: &[String], at: i64) -> Result<(), RecallError> {
        let marks = clean_marks(marks);
        if run.is_empty() || marks.is_empty() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir)?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(READS_FILE))?;
        let row = ReadRow {
            run: run.to_string(),
            at,
            marks,
        };
        let line = serde_json::to_string(&row).map_err(|e| RecallError::Io(e.to_string()))?;
        writeln!(f, "{line}")?;
        drop(f);
        let rows = self.rows();
        if rows.len() > READS_KEEP {
            self.write_rows(&rows[rows.len() - READS_KEEP / 2..])?;
        }
        Ok(())
    }

    pub fn forget_reads(&self, runs: &[&str]) -> Result<(), RecallError> {
        let rows = self.rows();
        let kept: Vec<ReadRow> = rows
            .iter()
            .filter(|r| !runs.contains(&r.run.as_str()))
            .cloned()
            .collect();
        if kept.len() != rows.len() {
            self.write_rows(&kept)?;
        }
        Ok(())
    }

    fn run_file(&self, run: &str) -> PathBuf {
        let name: String = run
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.dir.join(ACTIVE_DIR).join(name)
    }

    pub fn begin_run(&self, run: &str, boot: &str) -> Result<(), RecallError> {
        std::fs::create_dir_all(self.dir.join(ACTIVE_DIR))?;
        write_atomic(&self.run_file(run), format!("{boot}\n{run}").as_bytes())?;
        Ok(())
    }

    pub fn active_runs(&self, boot: &str) -> Vec<String> {
        let Ok(files) = std::fs::read_dir(self.dir.join(ACTIVE_DIR)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for f in files.flatten() {
            let text = std::fs::read_to_string(f.path()).unwrap_or_default();
            match text.split_once('\n') {
                Some((b, run)) if b == boot && !run.is_empty() => out.push(run.to_string()),
                Some((b, run)) if !b.is_empty() && !run.is_empty() => {
                    let _ = std::fs::remove_file(f.path());
                }
                _ => {}
            }
        }
        out.sort();
        out
    }

    pub fn end_run(&self, run: &str) -> Result<(), RecallError> {
        match std::fs::remove_file(self.run_file(run)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn end_runs(&self) -> Result<(), RecallError> {
        match std::fs::remove_dir_all(self.dir.join(ACTIVE_DIR)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn searched_rows(&self) -> Vec<Searched> {
        std::fs::read(self.dir.join(SEARCHES_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write_searched(&self, rows: &[Searched]) -> Result<(), RecallError> {
        let bytes = serde_json::to_vec(rows).map_err(|e| RecallError::Io(e.to_string()))?;
        std::fs::create_dir_all(&self.dir)?;
        write_atomic(&self.dir.join(SEARCHES_FILE), &bytes)?;
        Ok(())
    }

    pub fn searches(&self, run: &str) -> usize {
        self.searched_rows()
            .iter()
            .find(|r| r.run == run)
            .map_or(0, |r| r.n)
    }

    pub fn count_search(&self, run: &str, at: i64) -> Result<usize, RecallError> {
        let mut rows = self.searched_rows();
        let n = match rows.iter_mut().find(|r| r.run == run) {
            Some(r) => {
                r.n += 1;
                r.at = at;
                r.n
            }
            None => {
                rows.push(Searched {
                    run: run.to_string(),
                    at,
                    n: 1,
                });
                1
            }
        };
        if rows.len() > SEARCHES_KEEP {
            rows.sort_by_key(|r| std::cmp::Reverse(r.at));
            rows.truncate(SEARCHES_KEEP);
        }
        self.write_searched(&rows)?;
        Ok(n)
    }

    pub fn forget_searches(&self, runs: &[&str]) -> Result<(), RecallError> {
        let rows = self.searched_rows();
        let kept: Vec<Searched> = rows
            .iter()
            .filter(|r| !runs.contains(&r.run.as_str()))
            .cloned()
            .collect();
        if kept.len() != rows.len() {
            self.write_searched(&kept)?;
        }
        Ok(())
    }

    pub fn read_marks(&self, runs: &[&str]) -> Vec<String> {
        let wanted: HashSet<&str> = runs.iter().copied().collect();
        let set: BTreeSet<String> = std::fs::read_to_string(self.dir.join(READS_FILE))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<ReadRow>(l).ok())
            .filter(|r| wanted.contains(r.run.as_str()))
            .flat_map(|r| r.marks)
            .collect();
        set.into_iter().collect()
    }
}
