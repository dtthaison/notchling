use std::path::{Path, PathBuf};

use super::session::{CutLine, IDLE_MS};
use super::turns::{Turn, TurnState};
use crate::transcript::model::{ChatItem, Conversation as Transcript, ItemKind};

#[cfg(test)]
#[path = "chat_view_keep_tests.rs"]
mod keep_tests;

pub const ROW_PREFIX: &str = "bot:";
pub const NOTE_SYMBOL: &str = "info.circle";
pub const CUT_SYMBOL: &str = "arrow.clockwise";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotChat {
    pub organization: String,
    pub bot: String,
    pub path: PathBuf,
    pub from: usize,
    pub to: usize,
    pub title: String,
    pub started: i64,
    pub last: i64,
    pub running: bool,
    pub current: bool,
    pub latest: bool,
}

impl BotChat {
    pub fn row_id(&self) -> String {
        format!(
            "{ROW_PREFIX}{}/{}/{}",
            self.organization, self.bot, self.from
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowRef {
    pub organization: String,
    pub bot: String,
    pub from: usize,
}

pub fn parse_row(id: &str) -> Option<RowRef> {
    let rest = id.strip_prefix(ROW_PREFIX)?;
    let mut parts = rest.splitn(3, '/');
    let organization = parts.next()?.to_string();
    let bot = parts.next()?.to_string();
    let from = parts.next()?.parse().ok()?;
    if organization.is_empty() || bot.is_empty() {
        return None;
    }
    Some(RowRef {
        organization,
        bot,
        from,
    })
}

pub fn read(text: &str) -> (Vec<Turn>, Vec<usize>) {
    let mut turns: Vec<Turn> = Vec::new();
    let mut cuts = Vec::new();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(t) = serde_json::from_str::<Turn>(line) else {
            if serde_json::from_str::<CutLine>(line).is_ok() {
                cuts.push(turns.len());
            }
            continue;
        };
        match index.get(&t.id) {
            Some(&i) => turns[i] = t,
            None => {
                index.insert(t.id.clone(), turns.len());
                turns.push(t);
            }
        }
    }
    (turns, cuts)
}

pub fn segments(turns: &[Turn], cuts: &[usize]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut last_end: Option<i64> = None;
    for (i, t) in turns.iter().enumerate() {
        let cut = cuts.contains(&i) && i > start;
        let idle = last_end.is_some_and(|e| t.started - e >= IDLE_MS);
        if cut || idle {
            out.push((start, i));
            start = i;
        }
        last_end = Some(t.ended.unwrap_or(t.started).max(t.started));
    }
    if start < turns.len() {
        out.push((start, turns.len()));
    }
    out
}

fn title_of(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(80).collect()
}

pub type History = std::sync::Arc<(Vec<Turn>, Vec<usize>)>;

type Stamp = (u64, Option<std::time::SystemTime>);

type Cache = std::collections::HashMap<PathBuf, (Stamp, History)>;

pub const HISTORY_KEEP: usize = 16;

fn cache() -> &'static std::sync::Mutex<Cache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Cache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn read_file(path: &Path) -> Option<History> {
    let Ok(meta) = std::fs::metadata(path) else {
        cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(path);
        return None;
    };
    let stamp = (meta.len(), meta.modified().ok());
    {
        let cached = cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((seen, read)) = cached.get(path) {
            if *seen == stamp {
                return Some(read.clone());
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    let fresh: History = std::sync::Arc::new(read(&text));
    let mut cached = cache().lock().unwrap_or_else(|e| e.into_inner());
    cached.retain(|p, _| p.as_path() == path || p.exists());
    if !cached.contains_key(path) && cached.len() >= HISTORY_KEEP {
        cached.clear();
    }
    cached.insert(path.to_path_buf(), (stamp, fresh.clone()));
    Some(fresh)
}

pub fn cached(path: &Path) -> bool {
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(path)
}

pub fn chats_in(path: &Path, organization: &str, bot: &str, now: i64) -> Vec<BotChat> {
    let Some(file) = read_file(path) else {
        return Vec::new();
    };
    let (turns, cuts) = (&file.0, &file.1);
    let spans = segments(turns, cuts);
    let tail_cut = cuts.last().is_some_and(|&c| c >= turns.len());
    let count = spans.len();
    spans
        .into_iter()
        .enumerate()
        .map(|(n, (from, to))| {
            let part = &turns[from..to];
            let last = part
                .iter()
                .map(|t| t.ended.unwrap_or(t.started).max(t.started))
                .max()
                .unwrap_or(0);
            BotChat {
                organization: organization.to_string(),
                bot: bot.to_string(),
                path: path.to_path_buf(),
                from,
                to,
                title: title_of(&part[0].text),
                started: part[0].started,
                last,
                running: part.iter().any(|t| t.state == TurnState::Running),
                current: n + 1 == count && !tail_cut && now - last < IDLE_MS,
                latest: n + 1 == count,
            }
        })
        .collect()
}

pub fn chats(data: &Path, now: i64) -> Vec<BotChat> {
    let root = data.join("bot-history");
    let mut out = Vec::new();
    for org in dirs(&root) {
        for bot in dirs(&root.join(&org)) {
            let path = root.join(&org).join(&bot).join("turns.jsonl");
            out.extend(chats_in(&path, &org, &bot, now));
        }
    }
    out.sort_by(|a, b| b.last.cmp(&a.last).then(a.row_id().cmp(&b.row_id())));
    out
}

fn dirs(path: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    names.sort();
    names
}

fn seconds(ms: i64) -> Option<f64> {
    Some(ms as f64 / 1000.0)
}

pub fn transcript(turns: &[Turn], notes: &dyn Fn(&Turn) -> Vec<String>) -> Transcript {
    let mut items = Vec::new();
    for t in turns {
        items.push(ChatItem {
            id: format!("{}-user", t.id),
            kind: ItemKind::User {
                text: t.text.clone(),
                images: 0,
                merged: false,
                pastes: Vec::new(),
            },
            date: seconds(t.started),
        });
        for (n, text) in notes(t).into_iter().enumerate() {
            items.push(ChatItem {
                id: format!("{}-note-{n}", t.id),
                kind: ItemKind::Notice {
                    text,
                    symbol: NOTE_SYMBOL.to_string(),
                },
                date: seconds(t.started),
            });
        }
        let reply = t.visible_reply();
        if !reply.is_empty() {
            items.push(ChatItem {
                id: format!("{}-reply", t.id),
                kind: ItemKind::Assistant {
                    text: reply.to_string(),
                },
                date: t.ended.and_then(seconds),
            });
        }
    }
    let mut out = Transcript {
        items,
        ..Transcript::default()
    };
    if let Some(t) = turns.iter().find(|t| t.state == TurnState::Running) {
        out.turn_start = seconds(t.started);
    }
    out
}

pub fn transcript_of(
    row: &RowRef,
    path: &Path,
    notes: &dyn Fn(&Turn) -> Vec<String>,
) -> Transcript {
    let Some(file) = read_file(path) else {
        return Transcript::default();
    };
    let (turns, cuts) = (&file.0, &file.1);
    let Some(&(from, to)) = segments(turns, cuts).iter().find(|(f, _)| *f == row.from) else {
        return Transcript::default();
    };
    transcript(&turns[from..to], notes)
}

pub fn conversation_file(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bot-history")
        .join(organization)
        .join(bot)
        .join("turns.jsonl")
}
