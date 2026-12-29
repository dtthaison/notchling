use crate::bridge::foreign::ForeignRow;
use crate::removed_sessions::Count;
use crate::sessions::iso::parse_iso_ms;
use crate::sessions::own_runs::is_own_run;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};
#[cfg(test)]
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

pub const RECENT_SECS: f64 = 14.0 * 86_400.0;

const LIMIT: usize = 200;

pub const DB_NAME: &str = "conversation_summaries.db";

const COPY_NAME: &str = "summaries.db";

const STORE: &str = "cli";

const COPY_LASTS: Duration = Duration::from_secs(300);

const MAX_CHILDREN_CACHED: usize = 128;

const MAX_STEPS_CACHED: usize = 256;

const MAX_CHILD_ROWS_PER_PARENT: usize = 200;

type Stamp = Option<(SystemTime, u64)>;

#[cfg(test)]
thread_local! {
    static COPY_MAKES: Cell<usize> = const { Cell::new(0) };
    static COPY_OPENS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(super) fn take_counts() -> (usize, usize) {
    let makes = COPY_MAKES.with(|n| n.replace(0));
    let opens = COPY_OPENS.with(|n| n.replace(0));
    (makes, opens)
}

struct Bounded<V> {
    max: usize,
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V> Bounded<V> {
    fn new(max: usize) -> Self {
        Self {
            max,
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, key: &str) -> Option<&V> {
        self.map.get(key)
    }

    fn insert(&mut self, key: String, value: V) {
        if let Some(existing) = self.map.get_mut(&key) {
            *existing = value;
            return;
        }
        if self.map.len() >= self.max {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }
}

pub(super) struct Parsed {
    copy_stamps: [Stamp; 2],
    rows: Option<(&'static str, Vec<Row>)>,
    children: Bounded<Vec<ChildRow>>,
    steps: Bounded<Option<u64>>,
}

impl Parsed {
    fn new(copy_stamps: [Stamp; 2]) -> Self {
        Self {
            copy_stamps,
            rows: None,
            children: Bounded::new(MAX_CHILDREN_CACHED),
            steps: Bounded::new(MAX_STEPS_CACHED),
        }
    }

    pub(super) fn rows_with(
        &mut self,
        store: &'static str,
        now_secs: f64,
        load: impl FnOnce() -> Result<Vec<Row>, rusqlite::Error>,
    ) -> Option<Vec<Row>> {
        if !matches!(&self.rows, Some((s, _)) if *s == store) {
            self.rows = Some((store, load().ok()?));
        }
        self.rows
            .as_ref()
            .map(|(_, rows)| recent_rows(rows, now_secs))
    }
}

fn recent_rows(rows: &[Row], now_secs: f64) -> Vec<Row> {
    rows.iter()
        .filter(|row| now_secs - row.modified < RECENT_SECS)
        .take(LIMIT)
        .cloned()
        .collect()
}

struct Made {
    at: Instant,
    from: Option<[Stamp; 2]>,
    parsed: Option<Parsed>,
}

impl Made {
    fn serves(&self, age: Duration, reuse: Duration, source: [Stamp; 2]) -> bool {
        age < reuse || (age < COPY_LASTS && self.from == Some(source))
    }
}

static COPIES: OnceLock<Mutex<HashMap<PathBuf, Made>>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub modified: f64,
    pub running: bool,
    pub steps: Option<Count>,
}

impl Row {
    pub fn row_id(&self) -> String {
        format!("agy:{}", self.id)
    }

    pub fn to_foreign(&self, working: bool) -> ForeignRow {
        ForeignRow {
            id: self.row_id(),
            name: self.title.clone(),
            project: Path::new(&self.folder)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            cwd: self.folder.clone(),
            since_ms: self.modified * 1000.0,
            working,
            needs_input: false,
            transcript_path: None,
            turn_failed: None,
        }
    }
}

pub fn rows(root: &Path, copy_dir: &Path, now_secs: f64) -> Vec<Row> {
    rows_cached(root, copy_dir, now_secs, Duration::ZERO)
}

pub fn rows_cached(root: &Path, copy_dir: &Path, now_secs: f64, reuse: Duration) -> Vec<Row> {
    rows_checked(root, copy_dir, now_secs, reuse).unwrap_or_default()
}

pub fn rows_checked(
    root: &Path,
    copy_dir: &Path,
    now_secs: f64,
    reuse: Duration,
) -> Option<Vec<Row>> {
    if !root.join(DB_NAME).is_file() {
        return Some(Vec::new());
    }
    with_copy_cache(root, copy_dir, reuse, |copy, whole, parsed| {
        parsed.rows_with(STORE, now_secs, || read_copy(copy, whole))
    })?
}

pub fn children_cached(
    root: &Path,
    copy_dir: &Path,
    reuse: Duration,
    parent: &str,
) -> Vec<ChildRow> {
    with_copy_cache(root, copy_dir, reuse, |copy, _, parsed| {
        if let Some(found) = parsed.children.get(parent) {
            return found.clone();
        }
        let Ok(found) = read_children(copy, parent) else {
            return Vec::new();
        };
        if found.len() <= MAX_CHILD_ROWS_PER_PARENT {
            parsed.children.insert(parent.to_owned(), found.clone());
        }
        found
    })
    .unwrap_or_default()
}

pub fn steps(root: &Path, copy_dir: &Path, reuse: Duration, id: &str) -> Option<u64> {
    let query = "SELECT step_count FROM conversation_summaries WHERE conversation_id = ?1";
    with_copy_cache(root, copy_dir, reuse, |copy, _, parsed| {
        if let Some(found) = parsed.steps.get(id) {
            return *found;
        }
        let read = open_copy(copy)
            .and_then(|db| db.query_row(query, [id], |row| row.get::<_, Option<i64>>(0)));
        let found = match read {
            Ok(steps) => steps.and_then(|n| u64::try_from(n).ok()),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(_) => return None,
        };
        parsed.steps.insert(id.to_owned(), found);
        found
    })?
}

pub fn copy_file(copy_dir: &Path) -> PathBuf {
    copy_dir.join(COPY_NAME)
}

pub(super) fn open_copy(copy: &Path) -> Result<Connection, rusqlite::Error> {
    #[cfg(test)]
    COPY_OPENS.with(|n| n.set(n.get() + 1));
    let db = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    db.execute_batch("PRAGMA locking_mode = EXCLUSIVE; PRAGMA query_only = ON;")?;
    Ok(db)
}

pub(super) fn with_copy_cache<T>(
    root: &Path,
    copy_dir: &Path,
    reuse: Duration,
    read: impl FnOnce(&Path, bool, &mut Parsed) -> T,
) -> Option<T> {
    let source = root.join(DB_NAME);
    let copy = copy_file(copy_dir);
    let mut made = COPIES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !source.is_file() {
        made.remove(&copy);
        return None;
    }
    notchling_platform::files::ensure_private_dir(copy_dir).ok()?;
    let source_now = stamps(&source);
    let good = made
        .get(&copy)
        .is_some_and(|made| made.serves(made.at.elapsed(), reuse, source_now));
    if !good || !copy.is_file() {
        #[cfg(test)]
        COPY_MAKES.with(|n| n.set(n.get() + 1));
        let mut whole = true;
        for suffix in ["", "-wal", "-shm"] {
            let to = with_suffix(&copy, suffix);
            let _ = std::fs::remove_file(&to);
            let from = with_suffix(&source, suffix);
            if suffix != "-shm" && from.is_file() {
                whole &= std::fs::copy(&from, &to).is_ok();
            }
        }
        let from = (whole && source_now == stamps(&source)).then_some(source_now);
        let at = Instant::now();
        made.insert(
            copy.clone(),
            Made {
                at,
                from,
                parsed: None,
            },
        );
    }
    let entry = made.get_mut(&copy)?;
    let whole = entry.from.is_some();
    let copy_stamps = stamps(&copy);
    if entry
        .parsed
        .as_ref()
        .is_none_or(|parsed| parsed.copy_stamps != copy_stamps)
    {
        entry.parsed = Some(Parsed::new(copy_stamps));
    }
    let parsed = entry.parsed.as_mut()?;
    Some(read(&copy, whole, parsed))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChildRow {
    pub id: String,
    pub agent_name: String,
    pub status: String,
    pub killed: bool,
    pub depth: u8,
    pub modified: f64,
}

pub fn children(copy: &Path, parent: &str) -> Vec<ChildRow> {
    read_children(copy, parent).unwrap_or_default()
}

fn read_children(copy: &Path, parent: &str) -> Result<Vec<ChildRow>, rusqlite::Error> {
    if !copy.is_file() {
        return Ok(Vec::new());
    }
    let db = open_copy(copy)?;
    let mut statement = db.prepare(
        "SELECT conversation_id, agent_name, status, killed, nesting_depth, last_modified_time \
         FROM conversation_summaries WHERE parent_conversation_id = ?1 \
         ORDER BY last_modified_time",
    )?;
    let mapped = statement.query_map([parent], |row| {
        let text = |i: usize| -> String {
            row.get::<_, Option<String>>(i)
                .ok()
                .flatten()
                .unwrap_or_default()
        };
        let killed = match row.get::<_, rusqlite::types::Value>(3)? {
            rusqlite::types::Value::Integer(n) => n != 0,
            rusqlite::types::Value::Text(t) => matches!(t.as_str(), "1" | "true" | "TRUE"),
            _ => false,
        };
        let depth = row.get::<_, Option<i64>>(4).ok().flatten().unwrap_or(1);
        Ok(ChildRow {
            id: text(0),
            agent_name: text(1),
            status: text(2),
            killed,
            depth: depth.clamp(1, 255) as u8,
            modified: date(&text(5)).unwrap_or(0.0),
        })
    })?;
    Ok(mapped.flatten().filter(|c| !c.id.is_empty()).collect())
}

fn stamps(source: &Path) -> [Stamp; 2] {
    ["", "-wal"].map(|suffix| {
        let meta = std::fs::metadata(with_suffix(source, suffix)).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    })
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn read_copy(copy: &Path, whole: bool) -> Result<Vec<Row>, rusqlite::Error> {
    let db = open_copy(copy)?;
    let mut statement = db.prepare(&format!(
        "SELECT conversation_id, substr(title, 1, 80), substr(preview, 1, 80), workspace_uris, \
         status, last_modified_time, {} FROM conversation_summaries WHERE nesting_depth = 0 \
         ORDER BY last_modified_time DESC",
        steps_column(&db)
    ))?;
    let text = |row: &rusqlite::Row<'_>, i: usize| -> String {
        row.get::<_, Option<String>>(i)
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    let mapped = statement.query_map([], |row| {
        Ok((
            text(row, 0),
            text(row, 1),
            text(row, 2),
            text(row, 3),
            text(row, 4),
            text(row, 5),
            counted(row, 6, STORE).filter(|_| whole),
        ))
    })?;
    let mut out = Vec::new();
    for entry in mapped.flatten() {
        let (id, title, preview, uris, status, modified, steps) = entry;
        let Some(modified) = date(&modified) else {
            continue;
        };
        if out.len() >= LIMIT {
            break;
        }
        let folder = folder(&uris);
        if id.is_empty() || is_own_run(&folder) {
            continue;
        }
        let title = [title, preview]
            .into_iter()
            .find(|t| !t.is_empty())
            .unwrap_or_else(|| "Antigravity Session".to_string());
        out.push(Row {
            id,
            title: title.chars().take(80).collect(),
            folder,
            modified,
            running: status.contains("RUNNING"),
            steps,
        });
    }
    Ok(out)
}

pub(super) fn steps_column(db: &Connection) -> &'static str {
    match db.prepare("SELECT step_count FROM conversation_summaries LIMIT 0") {
        Ok(_) => "step_count",
        Err(_) => "NULL",
    }
}

pub(super) fn counted(row: &rusqlite::Row<'_>, at: usize, store: &'static str) -> Option<Count> {
    let steps = row.get::<_, Option<i64>>(at).ok().flatten()?;
    let steps = u64::try_from(steps).ok()?;
    Some(Count { store, steps })
}

pub fn date(text: &str) -> Option<f64> {
    let head: String = text.chars().take(19).collect();
    let (day, clock) = head.split_once(' ')?;
    parse_iso_ms(&format!("{day}T{clock}Z")).map(|ms| ms as f64 / 1000.0)
}

pub fn folder(uris: &str) -> String {
    let Ok(list) = serde_json::from_str::<Vec<String>>(uris) else {
        return String::new();
    };
    list.first()
        .and_then(|u| u.strip_prefix("file://"))
        .map(percent_decode)
        .filter(|p| p.starts_with('/'))
        .map(|p| match on_a_drive(&p) {
            Some(path) => path.to_string(),
            None => p,
        })
        .unwrap_or_default()
}

fn on_a_drive(path: &str) -> Option<&str> {
    let path = path.strip_prefix('/')?;
    let (drive, rest) = path.split_once(':')?;
    let letter = drive.len() == 1 && drive.bytes().all(|b| b.is_ascii_alphabetic());
    (letter && rest.starts_with('/')).then_some(path)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(b) = hex {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn title(text: &str) -> String {
    let line = text.lines().next().unwrap_or(text);
    if line.chars().count() > 60 {
        let cut: String = line.chars().take(57).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

#[cfg(test)]
#[path = "summaries_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "summaries_children_tests.rs"]
mod children_tests;

#[cfg(test)]
#[path = "summaries_writes_tests.rs"]
mod writes_tests;
