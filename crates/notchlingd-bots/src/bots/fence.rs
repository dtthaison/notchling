use crate::bots_reach::member_homes;
use crate::vault_caller::{standardize, Processes};
use notchling_engine::sessions::own_runs::member_root;
use notchling_local_api::{keep, kept, ops, ApiError, Caller, ErrorCode, Tier};
use notchling_locale as t;
use notchling_work::bots::personal::home::homes_root;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

pub const FENCE_DEPTH: usize = 16;
pub const BOT_RUN_NO_SECRETS: &str = "bot_run_no_secrets";
pub const BOT_RUN_NOT_LISTED: &str = "bot_run_not_listed";

pub const EVERY_RUN_OPS: &[&str] = &[
    ops::HELLO,
    ops::DAEMON_STATUS,
    ops::HOOK_REQUEST,
    ops::CHECKS_GATE_REQUEST,
    ops::ASK_OPEN,
    ops::ASK_WAIT,
];

pub const PLAIN_OPS: &[&str] = &[
    ops::BOTS_ACTION_PROPOSE,
    ops::BOTS_CONNECTOR_CALL,
    ops::BOTS_CONNECTOR_TOOLS,
    ops::BOTS_GENERATORS,
    ops::BOTS_MEMORY_NOTES_SET,
    ops::BOTS_MEMORY_PROPOSE,
    ops::BOTS_PAGE_MAKE,
    ops::BOTS_PERSONAL_LIST,
    ops::BOTS_REMINDER_ADD,
    ops::BOTS_ROUTINES,
    ops::BOTS_WHERE,
];

pub const MARKED_OPS: &[&str] = &[
    ops::BOTS_ACTIONS,
    ops::BOTS_MEDIA_GET,
    ops::BOTS_MEDIA_LIST,
    ops::BOTS_MEDIA_READ,
    ops::BOTS_MEMORY_EPISODE_GET,
    ops::BOTS_MEMORY_EPISODES,
    ops::BOTS_MEMORY_GET,
    ops::BOTS_MEMORY_NOTES,
    ops::BOTS_MEMORY_SEARCH,
    ops::BOTS_PAGES,
    ops::BOTS_REMINDER_CANCEL,
    ops::BOTS_REMINDERS,
    ops::BOTS_TURNS,
];

fn listed(op: &str, bot_known: bool) -> bool {
    let bots = [PLAIN_OPS, MARKED_OPS];
    EVERY_RUN_OPS.contains(&op) || (bot_known && bots.iter().any(|list| list.contains(&op)))
}

fn refused(op: &str) -> ApiError {
    let secret = op.starts_with("vault.") || op.starts_with("bots.secret.");
    let (text, reason) = match secret {
        true => ("a bot run cannot use the Vault", BOT_RUN_NO_SECRETS),
        false => (t::bots::assistant_run_op_refused(), BOT_RUN_NOT_LISTED),
    };
    ApiError::new(ErrorCode::Forbidden, text).with_reason(reason)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    changed: SystemTime,
    folder: (u64, u64),
}

#[cfg(unix)]
fn folder_of(found: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (found.dev(), found.ino())
}

#[cfg(not(unix))]
fn folder_of(_: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
}

impl Stamp {
    fn of(dir: &Path) -> Option<Stamp> {
        let found = std::fs::metadata(dir).ok()?;
        Some(Stamp {
            changed: found.modified().ok()?,
            folder: folder_of(&found),
        })
    }
}

fn plain(path: &Path) -> Option<PathBuf> {
    standardize(&path.to_string_lossy())
}

fn holds_nothing(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut inside) => inside.next().is_none(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

struct Homes {
    dir: PathBuf,
    resolved: Mutex<Option<(Stamp, PathBuf)>>,
}

impl Homes {
    fn new(dir: PathBuf) -> Homes {
        Homes {
            dir,
            resolved: Mutex::new(None),
        }
    }

    fn known(&self) -> MutexGuard<'_, Option<(Stamp, PathBuf)>> {
        self.resolved.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn paths(&self, processes: &dyn Processes) -> Vec<PathBuf> {
        let stamp = Stamp::of(&self.dir);
        let known = self.known().clone();
        let known = known.filter(|(at, _)| Some(*at) == stamp);
        let real = match known {
            Some((_, real)) => Some(real),
            None if holds_nothing(&self.dir) => return Vec::new(),
            None => {
                let real = processes.resolve(&self.dir);
                *self.known() = stamp.zip(real.clone());
                real
            }
        };
        plain(&self.dir).into_iter().chain(real).collect()
    }
}

type Steps = Arc<Vec<(u32, Option<PathBuf>)>>;

#[derive(Clone)]
struct Walk {
    pid: u32,
    steps: Steps,
}

fn below(homes: &[PathBuf], dir: &Path) -> Option<PathBuf> {
    let inside = |home: &PathBuf| dir.strip_prefix(home).ok().map(Path::to_path_buf);
    homes.iter().find_map(inside)
}

pub struct BotRunFence {
    homes: Homes,
    member_homes: Option<Homes>,
    processes: Arc<dyn Processes>,
}

impl BotRunFence {
    pub fn new(homes: PathBuf, processes: Arc<dyn Processes>) -> BotRunFence {
        BotRunFence {
            homes: Homes::new(homes),
            member_homes: None,
            processes,
        }
    }

    pub fn of(data: &Path, processes: Arc<dyn Processes>) -> BotRunFence {
        BotRunFence {
            member_homes: Some(Homes::new(member_homes(&member_root(data)))),
            ..BotRunFence::new(homes_root(data), processes)
        }
    }

    fn chain(&self, pid: u32) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut next = Some(pid);
        while let Some(p) = next.filter(|p| *p > 1 && seen.insert(*p)) {
            if out.len() >= FENCE_DEPTH {
                break;
            }
            out.push(p);
            next = self.processes.parent(p);
        }
        out
    }

    fn walk(&self, pid: u32) -> Steps {
        if let Some(known) = kept::<Walk>().filter(|walk| walk.pid == pid) {
            return known.steps;
        }
        let cwd = |p: u32| self.processes.cwd(p).and_then(|dir| plain(&dir));
        let chain = self.chain(pid).into_iter();
        let steps: Steps = Arc::new(chain.map(|p| (p, cwd(p))).collect());
        if steps.first().is_some_and(|(_, dir)| dir.is_some()) {
            let steps = steps.clone();
            keep(Walk { pid, steps });
        }
        steps
    }

    pub fn descends_from(&self, pid: u32, ancestor: u32) -> bool {
        self.chain(pid).contains(&ancestor)
    }

    pub fn in_bot_run(&self, pid: u32) -> bool {
        let mut homes = self.homes.paths(self.processes.as_ref());
        if let Some(far) = &self.member_homes {
            homes.extend(far.paths(self.processes.as_ref()));
        }
        if homes.is_empty() {
            return false;
        }
        let walk = self.walk(pid);
        let mut dirs = walk.iter().filter_map(|(_, dir)| dir.as_deref());
        dirs.any(|dir| below(&homes, dir).is_some())
    }

    pub fn bot_of(&self, pid: u32) -> Option<(String, String)> {
        let homes = self.homes.paths(self.processes.as_ref());
        if homes.is_empty() {
            return None;
        }
        let walk = self.walk(pid);
        let dirs = walk.iter().filter_map(|(_, dir)| dir.as_deref());
        let rel = dirs.filter_map(|dir| below(&homes, dir)).next_back()?;
        let mut parts = rel.components().filter_map(|c| match c {
            std::path::Component::Normal(n) => n.to_str().map(str::to_string),
            _ => None,
        });
        Some((parts.next()?, parts.next()?))
    }

    pub fn check(&self, caller: &Caller, op: &str) -> Result<(), ApiError> {
        if caller.tier == Tier::App || listed(op, false) {
            return Ok(());
        }
        let Some(pid) = caller.pid.filter(|pid| self.in_bot_run(*pid)) else {
            return Ok(());
        };
        match listed(op, self.bot_of(pid).is_some()) {
            true => Ok(()),
            false => Err(refused(op)),
        }
    }
}

static FENCE: Mutex<Option<Arc<BotRunFence>>> = Mutex::new(None);

fn installed() -> Option<Arc<BotRunFence>> {
    FENCE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn install(fence: BotRunFence) {
    *FENCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(fence));
}

pub fn check(caller: &Caller, op: &str) -> Result<(), ApiError> {
    match installed() {
        Some(fence) => fence.check(caller, op),
        None => Ok(()),
    }
}

pub fn bot_of(caller: &Caller) -> Option<(String, String)> {
    installed()?.bot_of(caller.pid?)
}

pub fn descends_from(pid: u32, ancestor: u32) -> bool {
    installed().is_some_and(|fence| fence.descends_from(pid, ancestor))
}

#[cfg(any(test, feature = "testkit"))]
pub fn installed_homes() -> Option<PathBuf> {
    installed().map(|fence| fence.homes.dir.clone())
}

#[cfg(test)]
#[path = "fence_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "fence_walk_tests.rs"]
mod walk_tests;
