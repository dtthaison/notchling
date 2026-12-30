use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::writer;
use crate::sessions::own_runs::is_own_run;
use crate::sessions::{Agent, AgentGroup, AgentTarget};
pub use crate::transcript::codex::rollout_session;
use crate::transcript::codex::{self, Lineage};

pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn numbered_dirs(dir: &Path, digits: usize) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if name.len() != digits || !name.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let path = e.path();
            let number: u32 = name.parse().ok()?;
            path.is_dir().then_some((number, path))
        })
        .collect();
    out.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    out
}

pub const MAX_SCANNED: usize = 1_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rollouts {
    pub shown: Vec<PathBuf>,
    pub skipped: Vec<PathBuf>,
}

fn is_skipped(path: &Path, skip: &HashSet<String>) -> bool {
    if skip.is_empty() {
        return false;
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(rollout_session)
        .is_some_and(|id| skip.contains(&format!("codex:{id}")))
}

pub fn rollouts(
    sessions_dir: &Path,
    within_days: Option<i64>,
    now_ms: i64,
    limit: usize,
) -> Vec<PathBuf> {
    rollouts_skipping(sessions_dir, within_days, now_ms, limit, &HashSet::new()).shown
}

pub fn rollouts_skipping(
    sessions_dir: &Path,
    within_days: Option<i64>,
    now_ms: i64,
    limit: usize,
    skip: &HashSet<String>,
) -> Rollouts {
    let today = now_ms.div_euclid(86_400_000);
    let mut out = Rollouts::default();
    let mut scanned = 0;
    'years: for (year, year_dir) in numbered_dirs(sessions_dir, 4) {
        for (month, month_dir) in numbered_dirs(&year_dir, 2) {
            for (day, day_dir) in numbered_dirs(&month_dir, 2) {
                if let Some(days) = within_days {
                    let folder_day = days_from_civil(i64::from(year), month, day);
                    if today - folder_day > days {
                        continue;
                    }
                }
                let Ok(entries) = std::fs::read_dir(&day_dir) else {
                    continue;
                };
                let mut files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        name.starts_with("rollout-") && name.ends_with(".jsonl")
                    })
                    .collect();
                files.sort_by(|a, b| b.cmp(a));
                files.truncate(MAX_SCANNED - scanned);
                scanned += files.len();
                for file in files {
                    if is_skipped(&file, skip) {
                        out.skipped.push(file);
                    } else {
                        out.shown.push(file);
                    }
                }
                if out.shown.len() >= limit || scanned >= MAX_SCANNED {
                    break 'years;
                }
            }
        }
    }
    out.shown.truncate(limit);
    out.skipped.truncate(limit);
    out
}

type Found = HashMap<(PathBuf, String), PathBuf>;

fn found_rollouts() -> &'static Mutex<Found> {
    static FOUND: OnceLock<Mutex<Found>> = OnceLock::new();
    FOUND.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn find_rollout(sessions_dir: &Path, id: &str) -> Option<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let key = (sessions_dir.to_path_buf(), id.to_string());
    let lock = || found_rollouts().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = lock().get(&key).filter(|p| p.is_file()) {
        return Some(hit.clone());
    }
    let found = search_rollout(sessions_dir, id)?;
    let mut known = lock();
    if known.len() >= 5_000 {
        known.clear();
    }
    known.insert(key, found.clone());
    Some(found)
}

fn search_rollout(sessions_dir: &Path, id: &str) -> Option<PathBuf> {
    let wanted = format!("{id}.jsonl");
    for (_, year) in numbered_dirs(sessions_dir, 4) {
        for (_, month) in numbered_dirs(&year, 2) {
            for (_, day) in numbered_dirs(&month, 2) {
                let Ok(entries) = std::fs::read_dir(&day) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let rest = name
                        .to_string_lossy()
                        .strip_prefix("rollout-")
                        .map(String::from);
                    let named = rest.as_deref().is_some_and(|r| {
                        r.as_bytes().get(19) == Some(&b'-') && r.get(20..) == Some(wanted.as_str())
                    });
                    if named {
                        return Some(entry.path());
                    }
                }
            }
        }
    }
    None
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

fn row(path: &Path, meta: codex::Meta) -> Agent {
    let text = path.to_string_lossy();
    let working = codex::turn_open(&text) && !writer::left_behind(path, &meta.id);
    let since_ms = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let name = meta.title.clone().unwrap_or_else(|| unnamed(&meta.id));
    built(meta, name, text.into_owned().into(), since_ms, working)
}

pub fn finished(
    id: &str,
    name: &str,
    cwd: &str,
    transcript: Option<String>,
    since_ms: i64,
) -> Agent {
    let meta = codex::Meta {
        id: id.to_owned(),
        cwd: cwd.to_owned(),
        title: None,
    };
    built(meta, name.to_owned(), transcript, since_ms, false)
}

pub fn starting(id: &str, cwd: &str, since_ms: i64) -> Agent {
    let meta = codex::Meta {
        id: id.to_owned(),
        cwd: cwd.to_owned(),
        title: None,
    };
    let name = unnamed(id);
    built(meta, name, None, since_ms, true)
}

fn unnamed(id: &str) -> String {
    format!("Codex {}", short_id(id))
}

fn built(
    meta: codex::Meta,
    name: String,
    transcript: Option<String>,
    since_ms: i64,
    working: bool,
) -> Agent {
    let cwd = meta.cwd;
    Agent {
        id: format!("codex:{}", meta.id),
        name,
        project: cwd.rsplit('/').next().unwrap_or("").to_owned(),
        group: if working {
            AgentGroup::Working
        } else {
            AgentGroup::Completed
        },
        label: if working { "Working" } else { "Idle" }.to_owned(),
        detail: None,
        since_ms,
        target: AgentTarget::Resume {
            session_id: meta.id,
            cwd: cwd.clone(),
        },
        cwd,
        suggested_reply: None,
        transcript_path: transcript,
        host: "Codex".to_owned(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

pub fn session(path: &Path) -> Option<Agent> {
    let text = path.to_string_lossy();
    if codex::lineage(&text).is_some() {
        return None;
    }
    let meta = codex::meta(&text).filter(|meta| !is_own_run(&meta.cwd))?;
    Some(row(path, meta))
}

pub fn child(path: &Path) -> Option<(Agent, Lineage)> {
    let text = path.to_string_lossy();
    let lineage = codex::lineage(&text)?;
    Some((row(path, codex::meta(&text)?), lineage))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);

    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    impl Tmp {
        fn new() -> Tmp {
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("nl-codex-list-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }

        fn file(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "{}\n").unwrap();
            path
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn civil_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(2026, 11, 8), 20_765);
    }

    #[test]
    fn newest_first_within_days_and_limit() {
        let tmp = Tmp::new();
        let old = tmp.file("2026/10/01/rollout-2026-10-01T08-00-00-old.jsonl");
        let a = tmp.file("2026/11/07/rollout-2026-11-07T08-00-00-a.jsonl");
        let b = tmp.file("2026/11/08/rollout-2026-11-08T09-00-00-b.jsonl");
        let c = tmp.file("2026/11/08/rollout-2026-11-08T08-00-00-c.jsonl");
        tmp.file("2026/11/08/rollout-2026-11-08T07-00-00-z.jsonl.zst");
        tmp.file("2026/11/08/notes.txt");
        tmp.file("junk/2026/11/08/rollout-x.jsonl");
        let now_ms = days_from_civil(2026, 11, 8) * 86_400_000 + 3_600_000;
        assert_eq!(
            rollouts(&tmp.0, Some(14), now_ms, 30),
            [b.clone(), c.clone(), a.clone()]
        );
        assert_eq!(
            rollouts(&tmp.0, None, now_ms, 30),
            [b.clone(), c.clone(), a, old]
        );
        assert_eq!(rollouts(&tmp.0, None, now_ms, 1), [b]);
        assert!(rollouts(&tmp.0.join("missing"), None, now_ms, 30).is_empty());
    }

    #[test]
    fn a_rollout_is_found_by_its_session_id() {
        let tmp = Tmp::new();
        let a = tmp.file("2026/11/07/rollout-2026-11-07T08-00-00-aaa-111.jsonl");
        let b = tmp.file("2026/11/08/rollout-2026-11-08T09-00-00-bbb-222.jsonl");
        assert_eq!(find_rollout(&tmp.0, "aaa-111"), Some(a));
        assert_eq!(find_rollout(&tmp.0, "bbb-222"), Some(b));
        assert_eq!(find_rollout(&tmp.0, "111"), None);
        assert_eq!(find_rollout(&tmp.0, "nope"), None);
        for bad in ["", "../x", "a/b", "*", "aaa-111.jsonl"] {
            assert_eq!(find_rollout(&tmp.0, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn an_untitled_rollout_with_a_multibyte_id_is_named_without_panicking() {
        let id = "abcdefgéèà-tail";
        assert!(!id.is_char_boundary(8));
        let tmp = Tmp::new();
        let path = tmp.0.join("2026/11/08/rollout-2026-11-08T08-00-00-x.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            format!(
                "{{\"timestamp\":\"2026-11-08T08:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/work/app\"}}}}\n"
            ),
        )
        .unwrap();
        let row = session(&path).expect("a row");
        assert_eq!(row.id, format!("codex:{id}"));
        assert_eq!(row.name, "Codex abcdefgé");
    }

    #[test]
    fn the_short_id_is_eight_characters_whatever_their_width() {
        assert_eq!(short_id("01a1ae55-0254"), "01a1ae55");
        assert_eq!(short_id("abc"), "abc");
        assert_eq!(short_id(""), "");
        assert_eq!(short_id("ééééééééé"), "éééééééé");
        assert_eq!(short_id("日本語日本語日本語"), "日本語日本語日本");
    }

    #[test]
    fn a_bots_own_run_is_no_row() {
        let tmp = Tmp::new();
        let path = tmp.file("2026/11/08/rollout-2026-11-08T08-00-00-x.jsonl");
        let own = "/w/notchling-bots-verify/0123456789abcdef0123456789abcdef/empty";
        let write = |cwd: &str| {
            std::fs::write(
                &path,
                format!(
                    "{{\"timestamp\":\"2026-11-08T08:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"x\",\"cwd\":\"{cwd}\"}}}}\n"
                ),
            )
            .unwrap();
        };
        write("/work/app");
        assert!(session(&path).is_some());
        write(own);
        assert_eq!(session(&path), None);
    }

    #[test]
    fn a_file_without_a_session_line_is_no_row() {
        let tmp = Tmp::new();
        let path = tmp.file("2026/11/08/rollout-2026-11-08T08-00-00-x.jsonl");
        assert_eq!(session(&path), None);
    }
}
