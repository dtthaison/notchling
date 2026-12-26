use super::{lock, now_ms, signal_group, Done, Entry, ShellJobs, KEEP, KILL, TERM};
use crate::delegate_claude_pids::{RealPids, MAX_SCAN};
use crate::process_facts::{
    booted_ms, group_alive, own_pids, parent, places, since_boot, start_time,
};
use notchling_cluster::JobState;
use notchling_engine::delegate::claude_jobs::{Pids, Proc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const FILE: &str = "shell-jobs.json";
const AGAIN: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(50);

pub type Settled = Arc<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    command: String,
    cwd: String,
    log: PathBuf,
    process: Proc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<i32>,
    started_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<(i64, JobState, Option<String>)>,
}

type Book = BTreeMap<String, Kept>;

fn file_in(data: &Path) -> PathBuf {
    data.join("cluster").join(FILE)
}

fn load(data: &Path) -> Book {
    std::fs::read(file_in(data))
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

fn save(data: &Path, book: &Book) {
    let file = file_in(data);
    if book.is_empty() {
        let _ = std::fs::remove_file(file);
    } else if let Ok(text) = serde_json::to_vec(book) {
        let _ = notchling_platform::files::write_private_no_follow(&file, &text);
    }
}

fn prune(book: &mut Book) {
    while book.len() > KEEP {
        let ended = book
            .iter()
            .filter_map(|(job, kept)| Some((kept.ended.as_ref()?.0, job.clone())));
        match ended.min() {
            Some((_, oldest)) => book.remove(&oldest),
            None => return,
        };
    }
}

fn already(value: bool) -> Done {
    Arc::new((Mutex::new(value), Condvar::new()))
}

fn end_group(leader: u32, grace: Duration) {
    signal_group(leader, TERM);
    let until = Instant::now() + grace;
    while group_alive(leader) {
        if Instant::now() >= until {
            signal_group(leader, KILL);
            return;
        }
        std::thread::sleep(LOOK);
    }
}

pub(super) fn adopts_orphans(pid: u32, name: Option<&str>) -> bool {
    pid == 1 || name.is_some_and(|name| name.trim_end() == "systemd")
}

fn name_of(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()
}

impl Kept {
    fn runs(&self) -> bool {
        self.process.start.is_some() && self.process.alive(&RealPids)
    }

    fn left_children(&self) -> bool {
        let (Some(start), Some(session)) = (self.process.start, self.session) else {
            return false;
        };
        let leader = self.process.pid;
        if RealPids.start_of(leader).is_some() || !group_alive(leader) {
            return false;
        }
        let members: BTreeMap<u32, i32> = own_pids(MAX_SCAN)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|pid| Some((pid, places(pid)?)))
            .filter(|(_, (group, _))| u32::try_from(*group) == Ok(leader))
            .map(|(pid, (_, of))| (pid, of))
            .collect();
        !members.is_empty()
            && members.iter().all(|(pid, of)| {
                *of == session
                    && start_time(*pid).is_some_and(|began| began >= start)
                    && parent(*pid).is_some_and(|up| {
                        members.contains_key(&up) || adopts_orphans(up, name_of(up).as_deref())
                    })
            })
    }

    fn close(&self, grace: Duration) -> &'static str {
        if since_boot(self.started_ms, booted_ms()) && (self.runs() || self.left_children()) {
            end_group(self.process.pid, grace);
            notchling_locale::chat::shell_job_cut_off()
        } else {
            notchling_locale::chat::shell_job_ended_unseen()
        }
    }
}

impl super::Inner {
    fn change(&self, change: impl FnOnce(&mut Book)) {
        let _writing = lock(&self.keeping);
        let mut book = load(&self.data);
        change(&mut book);
        prune(&mut book);
        save(&self.data, &book);
    }

    pub(super) fn keep_started(&self, job: &str, entry: &Entry) {
        let kept = Kept {
            command: entry.command.clone(),
            cwd: entry.cwd.clone(),
            log: entry.log.clone(),
            process: Proc::of(&RealPids, entry.pid),
            session: places(std::process::id()).map(|(_, session)| session),
            started_ms: entry.started_ms,
            ended: None,
        };
        self.change(|book| {
            book.insert(job.to_string(), kept);
        });
    }

    pub(super) fn keep_ended(&self, job: &str, state: JobState, detail: Option<&str>) {
        self.change(|book| {
            if let Some(kept) = book.get_mut(job) {
                kept.ended = Some((now_ms(), state, detail.map(str::to_string)));
            }
        });
    }

    fn take_over(&self, grace: Duration) -> Vec<(String, JobState, Option<String>)> {
        let mut left = Vec::new();
        for (job, kept) in load(&self.data) {
            if lock(&self.jobs).contains_key(&job) {
                continue;
            }
            let ended = kept.ended.clone().unwrap_or_else(|| {
                let why = kept.close(grace).to_string();
                if let Some(grants) = self.grants.get() {
                    (grants.reaped)(&job);
                    (grants.ended)(&job);
                }
                self.keep_ended(&job, JobState::Interrupted, Some(&why));
                (now_ms(), JobState::Interrupted, Some(why))
            });
            if ended.1 == JobState::Interrupted {
                let entry = Entry {
                    command: kept.command,
                    cwd: kept.cwd,
                    log: kept.log,
                    pid: kept.process.pid,
                    started_ms: kept.started_ms,
                    ended: Some(ended.clone()),
                    stopping: false,
                    done: already(true),
                    pumped: already(true),
                };
                lock(&self.jobs).entry(job.clone()).or_insert(entry);
            }
            left.push((job, ended.1, ended.2));
        }
        left
    }
}

impl ShellJobs {
    pub fn recover(&self, settled: Settled) {
        if load(&self.inner.data).is_empty() {
            return;
        }
        let (inner, grace) = (self.inner.clone(), self.grace());
        let spawned = std::thread::Builder::new()
            .name("shell-recover".into())
            .spawn(move || {
                let mut left = inner.take_over(grace);
                while !left.is_empty() && !inner.closing.load(Ordering::SeqCst) {
                    left.retain(|(job, state, detail)| {
                        if settled(job) {
                            inner.change(|book| {
                                book.remove(job);
                            });
                            return false;
                        }
                        inner.reporter.report(job, *state, detail.clone());
                        true
                    });
                    std::thread::sleep(AGAIN);
                }
            });
        if let Ok(handle) = spawned {
            lock(&self.inner.watchers).push(handle);
        }
    }
}
