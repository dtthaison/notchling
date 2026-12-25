use super::lanes::{config_dirs, Roots};
use crate::search::{
    claude_line, codex_line, first_line_title, notchling_line, usable_title, SessionRole,
    TranscriptLine, MAX_LINE_BYTES,
};
use crate::tool::Tool;
use crate::transcript::{agent, codex};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

pub const PAGE: usize = 30;
pub const HEAD_BYTES: u64 = 128 * 1024;
pub const TAIL_BYTES: u64 = 32 * 1024;
const CACHE_MAX: usize = 4_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ended,
    Past,
}

impl Kind {
    fn rank(self) -> u8 {
        match self {
            Kind::Ended => 0,
            Kind::Past => 1,
        }
    }

    fn mark(self) -> char {
        match self {
            Kind::Ended => 'e',
            Kind::Past => 'p',
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub folder: String,
    pub config_dir: Option<String>,
    pub path: Option<String>,
    pub modified_ms: i64,
}

type Key = (u8, Reverse<i64>, String);

impl Item {
    fn key(&self) -> Key {
        (self.kind.rank(), Reverse(self.modified_ms), self.id.clone())
    }

    pub fn cursor(&self) -> String {
        format!("{}{}:{}", self.kind.mark(), self.modified_ms, self.id)
    }
}

fn parse_cursor(text: &str) -> Option<Key> {
    let mut chars = text.chars();
    let rank = match chars.next()? {
        'e' => 0,
        'p' => 1,
        _ => return None,
    };
    let (ms, id) = chars.as_str().split_once(':')?;
    Some((rank, Reverse(ms.parse().ok()?), id.to_string()))
}

pub fn valid_cursor(text: &str) -> bool {
    parse_cursor(text).is_some()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub tool: Tool,
    pub dir: PathBuf,
    pub config_dir: Option<String>,
}

impl Source {
    pub fn claude(projects: PathBuf, config_dir: Option<String>) -> Source {
        Source {
            tool: Tool::Claude,
            dir: projects,
            config_dir,
        }
    }

    pub fn codex(sessions: PathBuf) -> Source {
        Source {
            tool: Tool::Codex,
            dir: sessions,
            config_dir: None,
        }
    }

    pub fn notchling(sessions: PathBuf) -> Source {
        Source {
            tool: Tool::Notchling,
            dir: sessions,
            config_dir: None,
        }
    }
}

pub fn sources(roots: &Roots) -> Vec<Source> {
    config_dirs(roots)
        .into_iter()
        .map(|c| {
            Source::claude(
                c.dir.join("projects"),
                c.lane.map(|_| c.dir.to_string_lossy().into_owned()),
            )
        })
        .collect()
}

#[derive(Clone, Debug)]
struct Entry {
    tool: Tool,
    id: String,
    path: PathBuf,
    config_dir: Option<String>,
    modified_ms: i64,
    size: u64,
}

fn real_inside(path: &Path, root: &Path) -> Option<PathBuf> {
    fs::canonicalize(path)
        .ok()
        .filter(|real| real.starts_with(root))
}

fn folders_in(dir: &Path, root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            let path = if kind.is_dir() {
                entry.path()
            } else if kind.is_symlink() {
                real_inside(&entry.path(), root)?
            } else {
                return None;
            };
            Some((entry.file_name().to_string_lossy().into_owned(), path))
        })
        .collect()
}

fn leaf_folders(root: &Path, tool: Tool) -> Vec<PathBuf> {
    match tool {
        Tool::Claude => folders_in(root, root)
            .into_iter()
            .map(|(_, path)| path)
            .collect(),
        Tool::Codex | Tool::Notchling => [4, 2, 2].into_iter().fold(
            vec![root.to_path_buf()],
            |parents: Vec<PathBuf>, digits: usize| {
                parents
                    .iter()
                    .flat_map(|parent| folders_in(parent, root))
                    .filter(|(name, _)| {
                        name.len() == digits && name.bytes().all(|b| b.is_ascii_digit())
                    })
                    .map(|(_, path)| path)
                    .collect()
            },
        ),
        Tool::Antigravity => Vec::new(),
    }
}

fn row_id(tool: Tool, name: &str) -> Option<String> {
    let stem = name.strip_suffix(".jsonl")?;
    let id = match tool {
        Tool::Claude => (!stem.starts_with("agent-")).then_some(stem),
        Tool::Codex => codex::rollout_session(name),
        Tool::Notchling => Some(stem),
        Tool::Antigravity => None,
    }?;
    (!id.is_empty()).then(|| format!("{}{id}", tool.row_prefix()))
}

fn scan<'a>(sources: impl Iterator<Item = &'a Source>, since_ms: Option<i64>) -> Vec<Entry> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut by_id: HashMap<String, Entry> = HashMap::new();
    for source in sources {
        let Ok(root) = fs::canonicalize(&source.dir) else {
            continue;
        };
        for folder in leaf_folders(&root, source.tool) {
            let Ok(files) = fs::read_dir(&folder) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                let Some(id) = row_id(source.tool, &name) else {
                    continue;
                };
                let Ok(kind) = file.file_type() else {
                    continue;
                };
                let path = if kind.is_file() {
                    folder.join(&name)
                } else if kind.is_symlink() {
                    let Some(real) = real_inside(&file.path(), &root) else {
                        continue;
                    };
                    real
                } else {
                    continue;
                };
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_file() || meta.len() == 0 {
                    continue;
                }
                let Some(modified_ms) = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_millis()).ok())
                else {
                    continue;
                };
                if since_ms.is_some_and(|since| modified_ms < since) {
                    continue;
                }
                if !path.starts_with(&root) || !seen.insert(path.clone()) {
                    continue;
                }
                if by_id.get(&id).is_some_and(|e| e.modified_ms >= modified_ms) {
                    continue;
                }
                by_id.insert(
                    id.clone(),
                    Entry {
                        tool: source.tool,
                        id,
                        path,
                        config_dir: source.config_dir.clone(),
                        modified_ms,
                        size: meta.len(),
                    },
                );
            }
        }
    }
    let mut out: Vec<Entry> = by_id.into_values().collect();
    out.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Head {
    title: String,
    folder: String,
}

fn open_plain(path: &Path) -> Option<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path).ok()
}

fn window(path: &Path, size: u64) -> Option<Vec<u8>> {
    let mut file = open_plain(path)?;
    if size <= HEAD_BYTES + TAIL_BYTES {
        let mut all = Vec::new();
        file.take(size).read_to_end(&mut all).ok()?;
        return Some(all);
    }
    let mut head = Vec::new();
    (&mut file).take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    head.truncate(head.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1));
    file.seek(SeekFrom::Start(size - TAIL_BYTES)).ok()?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
    if let Some(cut) = tail.iter().position(|&b| b == b'\n') {
        head.extend_from_slice(&tail[cut + 1..]);
    }
    Some(head)
}

fn summary_of(line: &[u8]) -> Option<String> {
    let marker = br#""type":"summary""#;
    if !line.windows(marker.len()).any(|w| w == marker) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(line).ok()?;
    let text = value.get("summary")?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn unnamed(tool: Tool, id: &str, folder: &str) -> Option<String> {
    let short = || -> String {
        id.strip_prefix(tool.row_prefix())
            .unwrap_or(id)
            .chars()
            .take(8)
            .collect()
    };
    match tool {
        Tool::Codex | Tool::Notchling => Some(format!("{} {}", tool.title(), short())),
        Tool::Claude | Tool::Antigravity => Path::new(folder)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
    }
}

fn is_agent_meta(line: &[u8]) -> bool {
    let marker = br#""t":"meta""#;
    line.windows(marker.len()).any(|w| w == marker)
        && serde_json::from_slice::<serde_json::Value>(line)
            .is_ok_and(|v| v.get("t").and_then(serde_json::Value::as_str) == Some("meta"))
}

fn head_of(tool: Tool, id: &str, path: &Path, data: &[u8]) -> Option<Head> {
    let (mut custom, mut ai, mut summary, mut prompt, mut folder) = (None, None, None, None, None);
    let reader: fn(&[u8]) -> Option<TranscriptLine> = match tool {
        Tool::Claude => claude_line,
        Tool::Codex => {
            let text = path.to_string_lossy();
            if codex::lineage(&text).is_some() {
                return None;
            }
            folder = codex::started_in(&text);
            codex_line
        }
        Tool::Notchling => {
            let meta = agent::meta(&path.to_string_lossy())?;
            if meta.parent.is_some() {
                return None;
            }
            folder = Some(meta.cwd).filter(|c| !c.is_empty());
            notchling_line
        }
        Tool::Antigravity => return None,
    };
    let mut messages = 0usize;
    for line in data.split(|&b| b == b'\n') {
        if line.is_empty() || line.len() > MAX_LINE_BYTES {
            continue;
        }
        if tool == Tool::Claude {
            if let Some(text) = summary_of(line).filter(|t| usable_title(t)) {
                summary = Some(text);
                continue;
            }
        }
        if tool == Tool::Notchling && is_agent_meta(line) {
            continue;
        }
        match reader(line) {
            Some(TranscriptLine::CustomTitle(t)) if usable_title(&t) => custom = Some(t),
            Some(TranscriptLine::AiTitle(t)) if usable_title(&t) => ai = Some(t),
            Some(TranscriptLine::CustomTitle(_) | TranscriptLine::AiTitle(_)) => {}
            Some(TranscriptLine::Message { role, text, cwd }) => {
                messages += 1;
                if folder.is_none() {
                    folder = cwd.filter(|c| !c.is_empty());
                }
                if role == SessionRole::User && prompt.is_none() && usable_title(&text) {
                    prompt = Some(text);
                }
            }
            None => {}
        }
    }
    if messages == 0 {
        return None;
    }
    let folder = folder.unwrap_or_default();
    let title = custom
        .or(ai)
        .or(summary)
        .or(prompt)
        .map(|t| first_line_title(t.trim()))
        .filter(|t| !t.is_empty())
        .or_else(|| unnamed(tool, id, &folder))
        .unwrap_or_default();
    Some(Head { title, folder })
}

pub fn title_of(path: &Path) -> Option<String> {
    let size = fs::metadata(path).ok()?.len();
    let head = head_of(Tool::Claude, "", path, &window(path, size)?)?;
    Some(head.title).filter(|t| usable_title(t))
}

type Cached = (i64, u64, Option<Head>);

#[derive(Default)]
pub struct History {
    heads: Mutex<HashMap<PathBuf, Cached>>,
    reads: AtomicUsize,
}

pub struct Query<'a> {
    pub sources: &'a [Source],
    pub ended: Vec<Item>,
    pub skip: &'a HashSet<String>,
    pub since_ms: Option<i64>,
    pub keep: &'a dyn Fn(&str, i64) -> bool,
    pub after: Option<&'a str>,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub items: Vec<Item>,
    pub next: Option<String>,
}

impl History {
    pub fn new() -> History {
        History::default()
    }

    pub fn head_reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    fn head(&self, entry: &Entry) -> Option<Head> {
        let heads = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((modified, size, head)) = heads.get(&entry.path) {
            if *modified == entry.modified_ms && *size == entry.size {
                return head.clone();
            }
        }
        drop(heads);
        self.reads.fetch_add(1, Ordering::Relaxed);
        let head = window(&entry.path, entry.size)
            .and_then(|data| head_of(entry.tool, &entry.id, &entry.path, &data));
        let mut heads = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        if heads.len() >= CACHE_MAX {
            heads.clear();
        }
        heads.insert(
            entry.path.clone(),
            (entry.modified_ms, entry.size, head.clone()),
        );
        head
    }

    pub fn page(&self, q: &Query) -> Page {
        let after = q.after.and_then(parse_cursor);
        let mut items: Vec<Item> = q
            .ended
            .iter()
            .filter(|i| (q.keep)(&i.folder, i.modified_ms))
            .filter(|i| q.since_ms.is_none_or(|s| i.modified_ms >= s))
            .filter(|i| after.as_ref().is_none_or(|k| i.key() > *k))
            .cloned()
            .collect();
        items.sort_by_key(Item::key);
        let want = q.limit + 1;
        if items.len() < want {
            for entry in scan(q.sources.iter(), q.since_ms) {
                if q.skip.contains(&entry.id) {
                    continue;
                }
                let key = (
                    Kind::Past.rank(),
                    Reverse(entry.modified_ms),
                    entry.id.clone(),
                );
                if after.as_ref().is_some_and(|k| key <= *k) {
                    continue;
                }
                let Some(head) = self.head(&entry) else {
                    continue;
                };
                if !(q.keep)(&head.folder, entry.modified_ms) {
                    continue;
                }
                items.push(Item {
                    kind: Kind::Past,
                    id: entry.id,
                    title: head.title,
                    folder: head.folder,
                    config_dir: entry.config_dir,
                    path: Some(entry.path.to_string_lossy().into_owned()),
                    modified_ms: entry.modified_ms,
                });
                if items.len() >= want {
                    break;
                }
            }
        }
        let next = (items.len() > q.limit).then(|| {
            items.truncate(q.limit);
            items.last().map(Item::cursor)
        });
        Page {
            items,
            next: next.flatten(),
        }
    }

    pub fn find(&self, sources: &[Source], id: &str) -> Option<Item> {
        let tool = Tool::of_session(id)?;
        if id.is_empty()
            || id.starts_with("agent-")
            || id.contains('/')
            || id.contains('\\')
            || id.contains("..")
        {
            return None;
        }
        let entry = scan(sources.iter().filter(|s| s.tool == tool), None)
            .into_iter()
            .find(|e| e.id == id)?;
        let head = self.head(&entry)?;
        (!head.folder.is_empty()).then(|| Item {
            kind: Kind::Past,
            id: entry.id,
            title: head.title,
            folder: head.folder,
            config_dir: entry.config_dir,
            path: Some(entry.path.to_string_lossy().into_owned()),
            modified_ms: entry.modified_ms,
        })
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
