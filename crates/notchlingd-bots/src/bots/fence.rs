use crate::bots_reach::member_homes;
use crate::vault_caller::{standardize, Processes};
use notchling_engine::sessions::own_runs::member_root;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, Tier};
use notchling_locale as t;
use notchling_work::bots::personal::home::homes_root;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FENCE_DEPTH: usize = 16;
pub const BOT_RUN_NO_SECRETS: &str = "bot_run_no_secrets";
pub const BOT_RUN_NOT_LISTED: &str = "bot_run_not_listed";

pub const EVERY_RUN_OPS: &[&str] = &[
    ops::HELLO,
    ops::DAEMON_STATUS,
    ops::HOOK_REQUEST,
    ops::CHECKS_GATE_REQUEST,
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

pub struct BotRunFence {
    homes: PathBuf,
    member_homes: Option<PathBuf>,
    processes: Arc<dyn Processes>,
}

impl BotRunFence {
    pub fn new(homes: PathBuf, processes: Arc<dyn Processes>) -> BotRunFence {
        BotRunFence {
            homes,
            member_homes: None,
            processes,
        }
    }

    pub fn of(data: &Path, processes: Arc<dyn Processes>) -> BotRunFence {
        BotRunFence {
            member_homes: Some(member_homes(&member_root(data))),
            ..BotRunFence::new(homes_root(data), processes)
        }
    }

    fn below(&self, homes: &Path, dir: &Path) -> Option<PathBuf> {
        let plain = |p: &Path| standardize(&p.to_string_lossy());
        let homes = [plain(homes), self.processes.resolve(homes)];
        let dirs = [plain(dir), self.processes.resolve(dir)];
        homes.iter().flatten().find_map(|h| {
            dirs.iter()
                .flatten()
                .find_map(|d| d.strip_prefix(h).ok().map(Path::to_path_buf))
        })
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

    fn outermost_below(&self, pid: u32) -> Option<PathBuf> {
        self.chain(pid)
            .into_iter()
            .filter_map(|p| self.processes.cwd(p))
            .filter_map(|cwd| self.below(&self.homes, &cwd))
            .next_back()
    }

    pub fn descends_from(&self, pid: u32, ancestor: u32) -> bool {
        self.chain(pid).contains(&ancestor)
    }

    pub fn in_bot_run(&self, pid: u32) -> bool {
        let homes = [Some(&self.homes), self.member_homes.as_ref()];
        self.chain(pid)
            .into_iter()
            .filter_map(|p| self.processes.cwd(p))
            .any(|cwd| {
                let mut homes = homes.iter().flatten();
                homes.any(|homes| self.below(homes, &cwd).is_some())
            })
    }

    pub fn bot_of(&self, pid: u32) -> Option<(String, String)> {
        let rel = self.outermost_below(pid)?;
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

static FENCE: std::sync::Mutex<Option<Arc<BotRunFence>>> = std::sync::Mutex::new(None);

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
    installed().map(|fence| fence.homes.clone())
}

#[cfg(test)]
#[path = "fence_tests.rs"]
mod tests;
