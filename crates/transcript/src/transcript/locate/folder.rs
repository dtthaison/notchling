use super::asked::Asked;
use super::head_of;
use crate::transcript::model::Timestamp;
use crate::transcript::util::system_time_secs;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

const HEAD_PENDING_FOR: f64 = 60.0;
const MAX_HOPS: usize = 32;
const SAME_CLOCK_TICK: f64 = 0.02;
const SLOWEST_CLOCK_TICK: f64 = 2.0;
const SHORT_AGAIN_AFTER: f64 = 2.0;
const NAME_KEY: &str = "\"agentName\":";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    pub lists: usize,
    pub stats: usize,
    pub heads: usize,
}

thread_local! {
    static LOOKED: Cell<Looked> = Cell::default();
}

pub fn looked_on_this_thread() -> Looked {
    LOOKED.with(Cell::get)
}

fn count(add: impl FnOnce(&mut Looked)) {
    LOOKED.with(|cell| {
        let mut looked = cell.get();
        add(&mut looked);
        cell.set(looked);
    });
}

#[derive(Clone, Copy, PartialEq)]
struct Stat {
    created: Timestamp,
    modified: SystemTime,
    size: u64,
}

fn stat(path: &Path) -> Option<Stat> {
    count(|looked| looked.stats += 1);
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let created = meta.created().ok().and_then(system_time_secs);
    Some(Stat {
        created: created.or_else(|| system_time_secs(modified))?,
        modified,
        size: meta.len(),
    })
}

struct Head {
    names: Box<[Box<str>]>,
    clear: bool,
    full: bool,
}

impl Head {
    fn read(path: &Path) -> Option<Head> {
        count(|looked| looked.heads += 1);
        let (text, full) = head_of(path)?;
        Some(Head {
            names: names_in(&text),
            clear: text.contains("SessionStart:clear"),
            full,
        })
    }

    fn has(&self, quoted: &str) -> bool {
        self.names.iter().any(|name| **name == *quoted)
    }
}

fn names_in(head: &str) -> Box<[Box<str>]> {
    let mut names: Vec<Box<str>> = Vec::new();
    for (at, key) in head.match_indices(NAME_KEY) {
        let name = head.get(at + key.len()..).and_then(quoted_text);
        if let Some(name) = name.filter(|name| !names.iter().any(|known| **known == **name)) {
            names.push(name.into());
        }
    }
    names.into()
}

fn quoted_text(text: &str) -> Option<&str> {
    let mut escaped = false;
    let end = text.strip_prefix('"')?.find(|c| {
        let ends = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        ends
    })?;
    text.get(..end + 2)
}

struct File {
    name: Box<str>,
    stat: Stat,
    head: Option<Head>,
}

pub struct Search {
    pub found: Option<String>,
    pub settled: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Way {
    Before,
    After,
}

#[derive(Clone, Default)]
struct Answer {
    file: Option<Box<str>>,
    open: bool,
    shut: bool,
    passed: Box<[(Box<str>, SystemTime)]>,
}

impl Answer {
    fn holds(&self, dir: &Path) -> bool {
        self.passed.iter().all(|(name, modified)| {
            let now = stat(&dir.join(&**name));
            now.is_some_and(|now| now.modified == *modified)
        })
    }
}

struct Trail {
    been: Vec<Box<str>>,
    left_at: Vec<SystemTime>,
    looked_from: usize,
    open: bool,
    shut: bool,
}

impl Trail {
    fn answer(self, file: Option<Box<str>>) -> Answer {
        Answer {
            file,
            open: self.open,
            shut: self.shut,
            passed: self.been.into_iter().zip(self.left_at).collect(),
        }
    }
}

#[derive(Default)]
struct Folder {
    now: Timestamp,
    changed: Option<SystemTime>,
    may_miss_one: bool,
    list_again_at: Option<Timestamp>,
    short_seen: Timestamp,
    files: Vec<File>,
    unread: BTreeSet<usize>,
    open: BTreeSet<usize>,
    short: BTreeSet<usize>,
    shut: BTreeSet<usize>,
    cleared: HashMap<Box<str>, BTreeSet<usize>>,
    answers: HashMap<String, Answer>,
}

fn folder(dir: &Path) -> Arc<Mutex<Folder>> {
    static FOLDERS: OnceLock<Mutex<Asked<Arc<Mutex<Folder>>>>> = OnceLock::new();
    let folders = FOLDERS.get_or_init(Mutex::default);
    let mut folders = folders.lock().unwrap_or_else(|e| e.into_inner());
    let (key, now) = (dir.to_string_lossy(), Instant::now());
    if let Some(folder) = folders.get(&key, now) {
        return folder.clone();
    }
    let folder = Arc::<Mutex<Folder>>::default();
    folders.put(key.into_owned(), folder.clone(), now);
    folder
}

pub fn search_at(path: &str, name: &str, way: Way, clock: impl FnOnce() -> Timestamp) -> Search {
    let path = Path::new(path);
    let place = path.parent().zip(path.file_name());
    let quoted = serde_json::to_string(name).ok();
    let asked = place.zip(quoted).filter(|_| !name.is_empty());
    let Some(((dir, file), quoted)) = asked else {
        return Search {
            found: None,
            settled: true,
        };
    };
    let folder = folder(dir);
    let mut folder = folder.lock().unwrap_or_else(|e| e.into_inner());
    folder.now = clock();
    let answer = folder.answer(dir, &file.to_string_lossy(), &quoted, way);
    let found = answer.file.map(|file| dir.join(&*file));
    Search {
        found: found.map(|path| path.to_string_lossy().into_owned()),
        settled: !answer.open && !answer.shut,
    }
}

impl Folder {
    fn answer(&mut self, dir: &Path, file: &str, quoted: &str, way: Way) -> Answer {
        if !self.follow(dir) {
            return Answer::default();
        }
        if (self.now - self.short_seen).abs() >= SHORT_AGAIN_AFTER {
            self.short_seen = self.now;
            for at in self.short.clone() {
                self.forget_if_grown(dir, at);
            }
            for at in self.shut.clone() {
                self.read(dir, at);
                if !self.shut.contains(&at) {
                    self.answers.clear();
                }
            }
        }
        let key = format!("{way:?}\n{file}\n{quoted}");
        if let Some(kept) = self.answers.get(&key).filter(|kept| kept.holds(dir)) {
            return kept.clone();
        }
        let answer = match way {
            Way::Before => self.before(dir, file, quoted),
            Way::After => self.after(dir, file, quoted),
        };
        if !answer.open {
            self.answers.insert(key, answer.clone());
        }
        answer
    }

    fn follow(&mut self, dir: &Path) -> bool {
        let changed = stat(dir).map(|stat| stat.modified);
        let same = changed.is_some() && changed == self.changed;
        let again = self.list_again_at.is_some_and(|at| self.now >= at);
        if same && !self.may_miss_one && !again {
            return true;
        }
        let was_known = self.changed.take().is_some();
        let Some(changed) = changed else {
            return false;
        };
        count(|looked| looked.lists += 1);
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        self.changed = Some(changed);
        let age = system_time_secs(changed).map(|at| (self.now - at).abs());
        self.may_miss_one = age.is_some_and(|age| age < SAME_CLOCK_TICK);
        if !same {
            let just_now = was_known || age.is_some_and(|age| age < SLOWEST_CLOCK_TICK);
            self.list_again_at = just_now.then_some(self.now + SLOWEST_CLOCK_TICK);
        } else if again {
            self.list_again_at = None;
        }
        self.short_seen = self.now;
        let known = std::mem::take(&mut self.files).into_iter();
        let mut known: HashMap<Box<str>, File> = known.map(|f| (f.name.clone(), f)).collect();
        self.files = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|path| {
                let name: Box<str> = path.file_name()?.to_string_lossy().into();
                let stat = stat(&path)?;
                let same = known.remove(&name).filter(|file| file.stat == stat);
                let head = same.and_then(|file| file.head);
                Some(File { name, stat, head })
            })
            .collect();
        self.files.shrink_to_fit();
        self.files.sort_by(|a, b| {
            let created = a.stat.created.total_cmp(&b.stat.created);
            created.then_with(|| a.name.cmp(&b.name))
        });
        self.unread.clear();
        self.open.clear();
        self.short.clear();
        self.shut.clear();
        self.cleared.clear();
        self.answers.clear();
        for at in 0..self.files.len() {
            self.place(at);
        }
        true
    }

    fn place(&mut self, at: usize) {
        self.unread.remove(&at);
        self.open.remove(&at);
        self.short.remove(&at);
        self.shut.remove(&at);
        let Some(file) = self.files.get(at) else {
            return;
        };
        let Some(head) = &file.head else {
            self.unread.insert(at);
            return;
        };
        if !head.full {
            self.short.insert(at);
            if self.now - file.stat.created < HEAD_PENDING_FOR {
                self.open.insert(at);
            }
        }
        for name in head.names.iter().filter(|_| head.clear) {
            self.cleared.entry(name.clone()).or_default().insert(at);
        }
    }

    fn forget_if_grown(&mut self, dir: &Path, at: usize) {
        let Some(file) = self.files.get_mut(at) else {
            return;
        };
        let Some(now) = stat(&dir.join(&*file.name)) else {
            return;
        };
        if (now.size, now.modified) == (file.stat.size, file.stat.modified) {
            return;
        }
        file.stat.size = now.size;
        file.stat.modified = now.modified;
        file.head = None;
        for files in self.cleared.values_mut() {
            files.remove(&at);
        }
        self.answers.clear();
        self.place(at);
    }

    fn look(&mut self, dir: &Path, at: usize) {
        let open = self.open.contains(&at);
        if open {
            self.forget_if_grown(dir, at);
        }
        if self.unread.contains(&at) {
            self.read(dir, at);
        } else if open {
            self.place(at);
        }
    }

    fn read(&mut self, dir: &Path, at: usize) {
        let Some(file) = self.files.get_mut(at) else {
            return;
        };
        file.head = Head::read(&dir.join(&*file.name));
        let shut = file.head.is_none();
        self.place(at);
        if shut {
            self.unread.remove(&at);
            self.shut.insert(at);
        }
    }

    fn after(&mut self, dir: &Path, file: &str, quoted: &str) -> Answer {
        let mut trail = Trail {
            been: vec![file.into()],
            left_at: Vec::new(),
            looked_from: self.files.len(),
            open: false,
            shut: false,
        };
        for _ in 0..MAX_HOPS {
            let Some(next) = self.next(dir, quoted, &mut trail) else {
                let last = trail.been.iter().skip(1).next_back().cloned();
                return trail.answer(last);
            };
            trail.been.push(next);
        }
        trail.answer(None)
    }

    fn next(&mut self, dir: &Path, quoted: &str, trail: &mut Trail) -> Option<Box<str>> {
        let current = stat(&dir.join(&**trail.been.last()?))?;
        let since = system_time_secs(current.modified)? - 10.0;
        let from = self.files.partition_point(|f| f.stat.created <= since);
        let new = from..trail.looked_from.max(from);
        let unread = self.unread.range(new.clone());
        let due: Vec<usize> = unread.chain(self.open.range(new)).copied().collect();
        trail.looked_from = trail.looked_from.min(from);
        for at in due {
            self.look(dir, at);
        }
        let not_been = |at: &usize| {
            let file = self.files.get(*at);
            file.is_some_and(|file| !trail.been.contains(&file.name))
        };
        let cleared = self.cleared.get(quoted);
        let next = cleared.and_then(|files| files.range(from..).copied().find(not_been));
        let until = next.unwrap_or(self.files.len());
        trail.open |= self.open.range(from..until).any(not_been);
        trail.shut |= self.shut.range(from..until).any(not_been);
        let next = self.files.get(next?)?.name.clone();
        trail.left_at.push(current.modified);
        Some(next)
    }

    fn before(&mut self, dir: &Path, file: &str, quoted: &str) -> Answer {
        let Some(own) = self.files.iter().position(|f| *f.name == *file) else {
            return Answer::default();
        };
        self.look(dir, own);
        let starts = |file: &&File| {
            let head = file.head.as_ref();
            head.is_some_and(|head| head.clear && head.has(quoted))
        };
        let Some(created) = self.files.get(own).filter(starts).map(|f| f.stat.created) else {
            return Answer {
                open: self.open.contains(&own),
                shut: self.shut.contains(&own),
                ..Answer::default()
            };
        };
        let older = self.files.partition_point(|f| f.stat.created < created);
        let mut answer = Answer::default();
        for at in (0..older).rev() {
            self.look(dir, at);
            answer.shut |= self.shut.contains(&at);
            let file = self.files.get(at);
            let named = |file: &&File| file.head.as_ref().is_some_and(|head| head.has(quoted));
            if let Some(file) = file.filter(named) {
                answer.file = Some(file.name.clone());
                break;
            }
        }
        answer
    }
}

#[cfg(test)]
#[path = "folder_tests.rs"]
mod tests;
