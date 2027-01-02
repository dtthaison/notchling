use super::asked::Asked;
use super::head_of;
use crate::transcript::model::Timestamp;
use crate::transcript::util::{now_secs, system_time_secs};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

const HEAD_PENDING_FOR: f64 = 60.0;
const MAX_HOPS: usize = 32;
const SAME_CLOCK_TICK: f64 = 0.02;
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

pub(super) struct Search {
    pub found: Option<String>,
    pub settled: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Way {
    Before,
    After,
}

struct Answer {
    file: Option<Box<str>>,
    settled: bool,
}

impl Answer {
    fn nothing(settled: bool) -> Answer {
        Answer {
            file: None,
            settled,
        }
    }
}

struct Trail {
    been: Vec<Box<str>>,
    looked_from: usize,
    settled: bool,
}

#[derive(Default)]
struct Folder {
    changed: Option<SystemTime>,
    may_miss_one: bool,
    files: Vec<File>,
    unread: BTreeSet<usize>,
    open: BTreeSet<usize>,
    cleared: HashMap<Box<str>, BTreeSet<usize>>,
    answers: HashMap<String, Option<Box<str>>>,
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

pub(super) fn search(path: &str, name: &str, way: Way) -> Search {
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
    let answer = folder.answer(dir, &file.to_string_lossy(), &quoted, way);
    let found = answer.file.map(|file| dir.join(&*file));
    Search {
        found: found.map(|path| path.to_string_lossy().into_owned()),
        settled: answer.settled,
    }
}

impl Folder {
    fn answer(&mut self, dir: &Path, file: &str, quoted: &str, way: Way) -> Answer {
        if !self.follow(dir) {
            return Answer::nothing(true);
        }
        let key = format!("{way:?}\n{file}\n{quoted}");
        if let Some(file) = self.answers.get(&key) {
            return Answer {
                file: file.clone(),
                settled: true,
            };
        }
        let answer = match way {
            Way::Before => self.before(dir, file, quoted),
            Way::After => self.after(dir, file, quoted),
        };
        if answer.settled {
            self.answers.insert(key, answer.file.clone());
        }
        answer
    }

    fn follow(&mut self, dir: &Path) -> bool {
        let changed = stat(dir).map(|stat| stat.modified);
        if changed.is_some() && changed == self.changed && !self.may_miss_one {
            return true;
        }
        let now = now_secs();
        self.changed = None;
        let Some(changed) = changed else {
            return false;
        };
        count(|looked| looked.lists += 1);
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        self.changed = Some(changed);
        self.may_miss_one =
            system_time_secs(changed).is_some_and(|at| (now - at).abs() < SAME_CLOCK_TICK);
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
        let Some(file) = self.files.get(at) else {
            return;
        };
        let Some(head) = &file.head else {
            self.unread.insert(at);
            return;
        };
        if !head.full && now_secs() - file.stat.created < HEAD_PENDING_FOR {
            self.open.insert(at);
        }
        for name in head.names.iter().filter(|_| head.clear) {
            self.cleared.entry(name.clone()).or_default().insert(at);
        }
    }

    fn look(&mut self, dir: &Path, at: usize) {
        let Some(file) = self.files.get_mut(at) else {
            return;
        };
        let path = dir.join(&*file.name);
        if file.head.is_some() {
            let now = self.open.contains(&at).then(|| stat(&path)).flatten();
            let Some(now) = now else {
                return;
            };
            if (now.size, now.modified) != (file.stat.size, file.stat.modified) {
                file.stat.size = now.size;
                file.stat.modified = now.modified;
                file.head = None;
                for files in self.cleared.values_mut() {
                    files.remove(&at);
                }
            }
        }
        if file.head.is_none() {
            file.head = Head::read(&path);
        }
        self.place(at);
    }

    fn after(&mut self, dir: &Path, file: &str, quoted: &str) -> Answer {
        let mut trail = Trail {
            been: vec![file.into()],
            looked_from: self.files.len(),
            settled: true,
        };
        for _ in 0..MAX_HOPS {
            let Some(next) = self.next(dir, quoted, &mut trail) else {
                return Answer {
                    file: trail.been.into_iter().skip(1).next_back(),
                    settled: trail.settled,
                };
            };
            trail.been.push(next);
        }
        Answer::nothing(trail.settled)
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
        trail.settled &= !self.open.range(from..until).any(not_been);
        self.files.get(next?).map(|file| file.name.clone())
    }

    fn before(&mut self, dir: &Path, file: &str, quoted: &str) -> Answer {
        let Some(own) = self.files.iter().position(|f| *f.name == *file) else {
            return Answer::nothing(true);
        };
        self.look(dir, own);
        let starts = |file: &&File| {
            let head = file.head.as_ref();
            head.is_some_and(|head| head.clear && head.has(quoted))
        };
        let Some(created) = self.files.get(own).filter(starts).map(|f| f.stat.created) else {
            return Answer::nothing(!self.open.contains(&own));
        };
        let older = self.files.partition_point(|f| f.stat.created < created);
        for at in (0..older).rev() {
            self.look(dir, at);
            let file = self.files.get(at);
            let named = |file: &&File| file.head.as_ref().is_some_and(|head| head.has(quoted));
            if let Some(file) = file.filter(named) {
                return Answer {
                    file: Some(file.name.clone()),
                    settled: true,
                };
            }
        }
        Answer::nothing(true)
    }
}

#[cfg(test)]
#[path = "folder_tests.rs"]
mod tests;
