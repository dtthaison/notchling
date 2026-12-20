use crate::disk::folders::{self as folders, SystemProcs};
use crate::disk::{Space, Thresholds};
use notchling_platform::files;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(crate) const FILE: &str = "disk-paused.json";
const MAX_SCAN: usize = 16384;

pub(crate) trait Jobs: Send + Sync {
    fn running(&self) -> Vec<u32>;
    fn stop(&self, pid: u32);
    fn resume(&self, pid: u32);
}

pub(crate) struct SystemJobs {
    data_dir: PathBuf,
}

impl SystemJobs {
    pub(crate) fn new(data_dir: PathBuf) -> SystemJobs {
        SystemJobs { data_dir }
    }
}

impl Jobs for SystemJobs {
    fn running(&self) -> Vec<u32> {
        folders::running_jobs(&self.data_dir, &SystemProcs)
    }

    fn stop(&self, pid: u32) {
        signal(pid, true);
    }

    fn resume(&self, pid: u32) {
        signal(pid, false);
    }
}

#[cfg(unix)]
fn group_of(pid: u32) -> Option<libc::pid_t> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    // SAFETY: getpgid only reads the group of a process id.
    let group = unsafe { libc::getpgid(pid) };
    (group > 1).then_some(group)
}

#[cfg(unix)]
fn family_of(root: u32) -> Vec<u32> {
    let Some(all) = crate::process_facts::own_pids(MAX_SCAN) else {
        return Vec::new();
    };
    let parents: Vec<(u32, u32)> = all
        .into_iter()
        .filter_map(|pid| crate::process_facts::parent(pid).map(|parent| (pid, parent)))
        .collect();
    let mut found = vec![root];
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        for (child, of) in &parents {
            if *of == parent && !found.contains(child) {
                found.push(*child);
            }
        }
        at += 1;
    }
    found.remove(0);
    found
}

#[cfg(unix)]
fn signal(pid: u32, stop: bool) {
    let sig = if stop { libc::SIGSTOP } else { libc::SIGCONT };
    let Ok(leader) = libc::pid_t::try_from(pid) else {
        return;
    };
    let kept = [group_of(pid), group_of(std::process::id())];
    let mut groups: Vec<libc::pid_t> = Vec::new();
    let mut singles: Vec<libc::pid_t> = vec![leader];
    for child in family_of(pid) {
        let Ok(child_pid) = libc::pid_t::try_from(child) else {
            continue;
        };
        match group_of(child) {
            Some(group) if !kept.contains(&Some(group)) => {
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
            _ => singles.push(child_pid),
        }
    }
    for group in groups {
        // SAFETY: killpg only sends a signal; a group that is gone answers ESRCH.
        unsafe { libc::killpg(group, sig) };
    }
    for single in singles {
        // SAFETY: kill only sends a signal; a process that is gone answers ESRCH.
        unsafe { libc::kill(single, sig) };
    }
}

#[cfg(not(unix))]
fn signal(_pid: u32, _stop: bool) {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Paused {
    pub id: String,
    pub pids: Vec<u32>,
}

#[derive(Default)]
struct Held {
    adopted: bool,
    paused: Option<Paused>,
    user_resumed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Quiet,
    Paused(Paused),
    Resumed(Paused),
    Adopted(Paused),
}

pub(crate) struct Pause {
    data_dir: PathBuf,
    jobs: Arc<dyn Jobs>,
    held: Mutex<Held>,
}

fn file_of(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

impl Pause {
    pub(crate) fn new(data_dir: PathBuf, jobs: Arc<dyn Jobs>) -> Arc<Pause> {
        Arc::new(Pause {
            data_dir,
            jobs,
            held: Mutex::new(Held::default()),
        })
    }

    fn save(&self, paused: Option<&Paused>) {
        let path = file_of(&self.data_dir);
        match paused.and_then(|p| serde_json::to_vec(p).ok()) {
            Some(bytes) => {
                let _ = files::write_private(&path, &bytes);
            }
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    fn load(&self) -> Option<Paused> {
        let bytes = std::fs::read(file_of(&self.data_dir)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    #[cfg(test)]
    pub(crate) fn paused(&self) -> Option<Paused> {
        self.held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .paused
            .clone()
    }

    pub(crate) fn step(&self, space: Space, thresholds: Thresholds, now_ms: i64) -> Step {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if !held.adopted {
            held.adopted = true;
            held.paused = self.load();
            if let Some(found) = held.paused.clone() {
                return Step::Adopted(found);
            }
        }
        if !thresholds.pauses(space) {
            held.user_resumed = false;
        }
        if let Some(paused) = held.paused.clone() {
            if thresholds.blocks_write(space) {
                return Step::Quiet;
            }
            held.paused = None;
            self.release(&paused);
            return Step::Resumed(paused);
        }
        if !thresholds.pauses(space) || held.user_resumed {
            return Step::Quiet;
        }
        let pids = self.jobs.running();
        if pids.is_empty() {
            return Step::Quiet;
        }
        for pid in &pids {
            self.jobs.stop(*pid);
        }
        let paused = Paused {
            id: format!("{}{now_ms}", crate::disk::watch::PAUSED_PREFIX),
            pids,
        };
        self.save(Some(&paused));
        held.paused = Some(paused.clone());
        Step::Paused(paused)
    }

    fn release(&self, paused: &Paused) {
        for pid in &paused.pids {
            self.jobs.resume(*pid);
        }
        self.save(None);
    }

    pub(crate) fn resume_by_user(&self) -> Option<Paused> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let paused = held.paused.take()?;
        held.user_resumed = true;
        self.release(&paused);
        Some(paused)
    }
}

#[cfg(test)]
#[path = "disk_pause_tests.rs"]
pub(crate) mod tests;
