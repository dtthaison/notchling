use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::pids::Pids;

pub const MAX_TRACKED: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ident {
    pub start: (u64, u64),
    pub uid: u32,
}

pub fn now() -> (u64, u64) {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (since.as_secs(), u64::from(since.subsec_micros()))
}

pub fn ours(ident: Ident) -> bool {
    ident.uid == mine()
}

fn mine() -> u32 {
    unsafe { libc::geteuid() }
}

#[cfg(target_os = "macos")]
pub fn all_pids() -> Vec<u32> {
    let wanted = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if wanted <= 0 {
        return Vec::new();
    }
    let mut pids = vec![0 as libc::c_int; wanted as usize * 2 + 16];
    let bytes = (pids.len() * std::mem::size_of::<libc::c_int>()) as libc::c_int;
    let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if got <= 0 {
        return Vec::new();
    }
    pids.truncate(got as usize);
    pids.into_iter()
        .filter(|pid| *pid > 0)
        .map(|pid| pid as u32)
        .collect()
}

#[cfg(target_os = "macos")]
pub fn ident_of(pid: u32) -> Option<(Ident, u32)> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (got == size).then_some((
        Ident {
            start: (info.pbi_start_tvsec, info.pbi_start_tvusec),
            uid: info.pbi_uid,
        },
        info.pbi_ppid,
    ))
}

#[cfg(target_os = "macos")]
pub fn places_of(pid: u32) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut places = Vec::new();
    let mut paths: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut paths as *mut libc::proc_vnodepathinfo).cast(),
            size,
        )
    };
    if got == size {
        let raw: &[u8] = unsafe {
            std::slice::from_raw_parts(
                paths.pvi_cdir.vip_path.as_ptr().cast::<u8>(),
                std::mem::size_of_val(&paths.pvi_cdir.vip_path),
            )
        };
        let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        if end > 0 {
            places.push(PathBuf::from(std::ffi::OsStr::from_bytes(&raw[..end])));
        }
    }
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
        )
    };
    if len > 0 {
        places.push(PathBuf::from(std::ffi::OsStr::from_bytes(
            &buffer[..len as usize],
        )));
    }
    places
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn all_pids() -> Vec<u32> {
    std::fs::read_dir("/proc")
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn boot_seconds() -> u64 {
    static BOOT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BOOT.get_or_init(|| {
        std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("btime ")?.trim().parse().ok())
            })
            .unwrap_or(0)
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn ident_of(pid: u32) -> Option<(Ident, u32)> {
    use std::os::unix::fs::MetadataExt;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    let ppid: u32 = rest.get(1)?.parse().ok()?;
    let ticks: u64 = rest.get(19)?.parse().ok()?;
    let rate = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .ok()
        .filter(|rate| *rate > 0)?;
    let uid = std::fs::metadata(format!("/proc/{pid}")).ok()?.uid();
    let start = (
        boot_seconds() + ticks / rate,
        (ticks % rate) * 1_000_000 / rate,
    );
    Some((Ident { start, uid }, ppid))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn places_of(pid: u32) -> Vec<PathBuf> {
    ["cwd", "exe"]
        .iter()
        .filter_map(|name| std::fs::read_link(format!("/proc/{pid}/{name}")).ok())
        .collect()
}

fn under_root(root: u32, listed: Vec<u32>) -> Vec<(u32, Ident)> {
    let mut parents: BTreeMap<u32, Vec<(u32, Ident)>> = BTreeMap::new();
    for pid in listed {
        if let Some((ident, parent)) = ident_of(pid) {
            parents.entry(parent).or_default().push((pid, ident));
        }
    }
    let mut queue = vec![root];
    let mut visited = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(parent) = queue.pop() {
        for (pid, ident) in parents.get(&parent).into_iter().flatten() {
            if visited.insert(*pid) {
                found.push((*pid, *ident));
                queue.push(*pid);
            }
        }
    }
    found
}

pub fn below(root: u32) -> Vec<u32> {
    let found = under_root(root, all_pids());
    found.into_iter().map(|(pid, _)| pid).collect()
}

#[derive(Default)]
pub struct Tracker {
    seen: BTreeMap<u32, Ident>,
}

impl Tracker {
    pub fn scan(&mut self, root: u32, pids: &Pids) {
        for (pid, ident) in under_root(root, pids.list()) {
            if self.seen.len() < MAX_TRACKED || self.seen.contains_key(&pid) {
                self.seen.insert(pid, ident);
            }
        }
    }

    #[cfg(test)]
    pub fn record(&mut self, pid: u32, ident: Ident) {
        self.seen.insert(pid, ident);
    }

    pub fn kill(&self) {
        for (pid, ident) in &self.seen {
            kill_if_same(*pid, *ident);
        }
    }
}

pub fn kill_if_same(pid: u32, ident: Ident) -> bool {
    if ident.uid != mine() {
        return false;
    }
    match ident_of(pid) {
        Some((now, _)) if now == ident => {
            unsafe {
                libc::kill(pid as libc::c_int, libc::SIGKILL);
            }
            true
        }
        _ => false,
    }
}

fn under(places: &[PathBuf], roots: &[PathBuf]) -> bool {
    places
        .iter()
        .any(|place| roots.iter().any(|root| place.starts_with(root)))
}

pub const SWEEP_PASSES: usize = 10;

#[cfg(target_os = "macos")]
const CLOCK_MARGIN: u64 = 0;
#[cfg(not(target_os = "macos"))]
const CLOCK_MARGIN: u64 = 1;

pub fn started_since(start: (u64, u64), since: (u64, u64)) -> bool {
    (start.0 + CLOCK_MARGIN, start.1) >= since
}

pub fn is_orphan(ident: Ident, parent: u32, since: (u64, u64), owner: u32) -> bool {
    parent == 1 && ident.uid == owner && started_since(ident.start, since)
}

pub fn marks_ours(in_step_folders: bool, ours_by_sandbox: bool) -> bool {
    in_step_folders || ours_by_sandbox
}

#[cfg(target_os = "macos")]
const FILTER_PATH: libc::c_int = 1;

#[cfg(target_os = "macos")]
extern "C" {
    fn sandbox_check(
        pid: libc::pid_t,
        operation: *const libc::c_char,
        filter: libc::c_int,
        ...
    ) -> libc::c_int;
}

#[cfg(target_os = "macos")]
pub fn sandbox_denies_network(pid: u32) -> bool {
    unsafe { sandbox_check(pid as libc::pid_t, c"network-outbound".as_ptr(), 0) == 1 }
}

#[cfg(target_os = "macos")]
fn may_read(pid: u32, folder: &Path) -> Option<bool> {
    let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).ok()?;
    let answer = unsafe {
        sandbox_check(
            pid as libc::pid_t,
            c"file-read-data".as_ptr(),
            FILTER_PATH,
            path.as_ptr(),
        )
    };
    match answer {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
pub fn sandbox_denies_network(_pid: u32) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn may_read(_pid: u32, _folder: &Path) -> Option<bool> {
    None
}

pub fn marked(pid: u32, mark: &Path, unmarked: &Path) -> bool {
    let real = |folder: &Path| {
        std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir())
            && may_read(std::process::id(), folder) == Some(true)
    };
    let can_tell = || real(mark) && real(unmarked);
    sandbox_denies_network(pid)
        && can_tell()
        && may_read(pid, mark) == Some(true)
        && may_read(pid, unmarked) == Some(false)
        && can_tell()
}

pub fn our_sandbox(pid: u32, temp: &Path) -> bool {
    let names = super::bot_box::mark_names();
    marked(pid, &temp.join(&names.read), &temp.join(&names.refused))
}

pub fn sweep_orphans(since: (u64, u64), roots: &[&Path], temp: &Path, pids: &Pids) -> usize {
    let temp = temp.canonicalize().unwrap_or_else(|_| temp.to_path_buf());
    sweep_with(since, roots, &|pid| our_sandbox(pid, &temp), pids)
}

pub fn sweep_with(
    since: (u64, u64),
    roots: &[&Path],
    denied: &dyn Fn(u32) -> bool,
    pids: &Pids,
) -> usize {
    let roots: Vec<PathBuf> = roots
        .iter()
        .map(|root| root.canonicalize().unwrap_or_else(|_| root.to_path_buf()))
        .collect();
    let owner = mine();
    let mut total = 0;
    for pass in 0..SWEEP_PASSES {
        if pass > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let snapshot: BTreeMap<u32, (Ident, u32)> = pids
            .list()
            .into_iter()
            .filter_map(|pid| ident_of(pid).map(|found| (pid, found)))
            .collect();
        let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (pid, (_, parent)) in &snapshot {
            children.entry(*parent).or_default().push(*pid);
        }
        let mut done = BTreeSet::new();
        let mut killed = 0;
        for (pid, (ident, parent)) in &snapshot {
            if !is_orphan(*ident, *parent, since, owner) {
                continue;
            }
            if !marks_ours(under(&places_of(*pid), &roots), denied(*pid)) {
                continue;
            }
            let mut queue = vec![*pid];
            while let Some(next) = queue.pop() {
                if !done.insert(next) {
                    continue;
                }
                if let Some((found, _)) = snapshot.get(&next) {
                    if kill_if_same(next, *found) {
                        killed += 1;
                    }
                }
                queue.extend(children.get(&next).into_iter().flatten().copied());
            }
        }
        total += killed;
        if killed == 0 {
            break;
        }
    }
    total
}
