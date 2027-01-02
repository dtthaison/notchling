mod asked;
mod folder;

use super::model::Timestamp;
use super::util::{modified_secs, now_secs};
use asked::Asked;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use folder::{looked_on_this_thread, search_at, Looked, Search, Way};

pub fn project_folder(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

pub fn project_folders(cwd: &str) -> Vec<String> {
    let mut cwds = vec![cwd.to_string()];
    if let Some(rest) = cwd.strip_prefix("/private") {
        cwds.push(rest.to_string());
    } else if ["/tmp", "/var", "/etc"]
        .iter()
        .any(|p| cwd == *p || cwd.starts_with(&format!("{p}/")))
    {
        cwds.push(format!("/private{cwd}"));
    }
    cwds.iter().map(|c| project_folder(c)).collect()
}

pub fn find_transcript(projects_dir: &str, session_id: &str, cwd: &str) -> Option<String> {
    find_transcript_at(projects_dir, session_id, cwd, Instant::now())
}

pub const WALK_MISS_TTL: Duration = Duration::from_secs(10);

pub fn find_transcript_at(
    projects_dir: &str,
    session_id: &str,
    cwd: &str,
    now: Instant,
) -> Option<String> {
    let file = format!("{session_id}.jsonl");
    for folder in project_folders(cwd) {
        let guess = Path::new(projects_dir).join(folder).join(&file);
        if guess.is_file() {
            return Some(guess.to_string_lossy().into_owned());
        }
    }
    let key = format!("{projects_dir}\n{file}");
    let walked = walked_cache();
    let known = walked
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key, now)
        .cloned();
    match known {
        Some(Walked::Found(path)) if Path::new(&path).is_file() => return Some(path),
        Some(Walked::Missed(at)) if now.saturating_duration_since(at) < WALK_MISS_TTL => {
            return None
        }
        _ => {}
    }
    WALKS.with(|w| w.set(w.get() + 1));
    let mut dirs: Vec<_> = std::fs::read_dir(projects_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    let found = dirs
        .into_iter()
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned());
    let mut cache = walked.lock().unwrap_or_else(|e| e.into_inner());
    let entry = found.clone().map_or(Walked::Missed(now), Walked::Found);
    cache.put(key, entry, now);
    found
}

#[derive(Clone)]
enum Walked {
    Found(String),
    Missed(Instant),
}

thread_local! {
    static WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn folder_walks_on_this_thread() -> u64 {
    WALKS.with(std::cell::Cell::get)
}

fn walked_cache() -> &'static Mutex<Asked<Walked>> {
    static CACHE: OnceLock<Mutex<Asked<Walked>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

pub fn find_in_folders(projects_dir: &str, ids: &[String], cwds: &[&str]) -> Option<String> {
    let folders: Vec<String> = cwds
        .iter()
        .filter(|c| !c.is_empty())
        .flat_map(|c| project_folders(c))
        .collect();
    let mut best: Option<(String, Timestamp)> = None;
    for id in ids.iter().filter(|id| !id.is_empty()) {
        for folder in &folders {
            let guess = Path::new(projects_dir)
                .join(folder)
                .join(format!("{id}.jsonl"))
                .to_string_lossy()
                .into_owned();
            let Some(date) = modified_secs(&guess) else {
                continue;
            };
            if best.as_ref().is_none_or(|(_, d)| *d < date) {
                best = Some((guess, date));
            }
        }
    }
    best.map(|(path, _)| path)
}

pub fn job_transcript(
    link_scan_path: Option<&str>,
    session_id: Option<&str>,
    worktree_path: Option<&str>,
    modified: impl Fn(&str) -> Option<Timestamp>,
) -> Option<String> {
    let folders: Vec<&str> = worktree_path
        .filter(|w| !w.is_empty())
        .into_iter()
        .collect();
    newest_of(link_scan_path?, &[session_id], &folders, false, modified)
}

pub struct JobPaths<'a> {
    pub link_scan_path: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub resume_session_id: Option<&'a str>,
    pub worktree_path: Option<&'a str>,
    pub cwd: Option<&'a str>,
}

pub fn job_transcript_live(
    job: &JobPaths,
    modified: impl Fn(&str) -> Option<Timestamp>,
) -> Option<String> {
    let folders: Vec<&str> = [job.worktree_path, job.cwd]
        .into_iter()
        .flatten()
        .filter(|f| !f.is_empty())
        .collect();
    newest_of(
        job.link_scan_path?,
        &[job.resume_session_id, job.session_id],
        &folders,
        true,
        modified,
    )
}

fn newest_of(
    link: &str,
    ids: &[Option<&str>],
    cwds: &[&str],
    live: bool,
    modified: impl Fn(&str) -> Option<Timestamp>,
) -> Option<String> {
    let mut candidates = Vec::new();
    if !live {
        candidates.push(link.to_string());
    }
    if !cwds.is_empty() || live {
        let projects = Path::new(link)
            .parent()
            .and_then(Path::parent)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = Path::new(link)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned());
        let mut named: Vec<String> = Vec::new();
        for id in ids.iter().flatten().map(|id| id.to_string()).chain(stem) {
            if !id.is_empty() && !named.contains(&id) {
                named.push(id);
            }
        }
        let mut folders: Vec<String> = Vec::new();
        if live {
            if let Some(own) = Path::new(link).parent().and_then(Path::file_name) {
                folders.push(own.to_string_lossy().into_owned());
            }
        }
        for folder in cwds.iter().flat_map(|cwd| project_folders(cwd)) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        for id in &named {
            for folder in &folders {
                let guess = format!("{projects}/{folder}/{id}.jsonl");
                if !candidates.contains(&guess) {
                    candidates.push(guess);
                }
            }
        }
    }
    if live && !candidates.iter().any(|c| c == link) {
        candidates.push(link.to_string());
    }
    let mut best: Option<(String, Timestamp)> = None;
    for path in candidates {
        let Some(date) = modified(&path) else {
            continue;
        };
        if best.as_ref().is_none_or(|(_, d)| *d < date) {
            best = Some((path, date));
        }
    }
    Some(best.map_or_else(|| link.to_string(), |b| b.0))
}

pub fn job_transcript_on_disk(
    link_scan_path: Option<&str>,
    session_id: Option<&str>,
    worktree_path: Option<&str>,
) -> Option<String> {
    job_transcript(link_scan_path, session_id, worktree_path, modified_secs)
}

const HEAD_WINDOW: usize = 16_384;

pub fn successor(path: &str, name: &str) -> Option<String> {
    search_at(path, name, Way::After, now_secs).found
}

pub fn successor_pending(path: &str, name: &str) -> bool {
    !search_at(path, name, Way::After, now_secs).settled
}

pub fn predecessor(path: &str, name: &str) -> Option<String> {
    search_at(path, name, Way::Before, now_secs).found
}

fn head_of(path: &Path) -> Option<(String, bool)> {
    let file = File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(HEAD_WINDOW as u64).read_to_end(&mut head).ok()?;
    let full = head.len() >= HEAD_WINDOW;
    Some((String::from_utf8_lossy(&head).into_owned(), full))
}

pub fn begins_with_clear(path: &str) -> bool {
    head_of(Path::new(path)).is_some_and(|(head, _)| {
        head.contains("<command-name>/clear</command-name>")
            || head.contains(r#""commandRun":{"command":"clear""#)
            || head.contains("SessionStart:clear")
    })
}
