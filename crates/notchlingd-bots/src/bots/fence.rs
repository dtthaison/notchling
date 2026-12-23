use crate::vault_caller::{standardize, Processes};
use notchling_local_api::{ApiError, Caller, ErrorCode, Tier};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FENCE_DEPTH: usize = 16;
pub const BOT_RUN_NO_SECRETS: &str = "bot_run_no_secrets";

pub fn fenced(op: &str) -> bool {
    op.starts_with("vault.") || op.starts_with("bots.secret.")
}

pub struct BotRunFence {
    homes: PathBuf,
    processes: Arc<dyn Processes>,
}

impl BotRunFence {
    pub fn new(homes: PathBuf, processes: Arc<dyn Processes>) -> BotRunFence {
        BotRunFence { homes, processes }
    }

    fn below_homes(&self, dir: &Path) -> Option<PathBuf> {
        let plain = |p: &Path| standardize(&p.to_string_lossy());
        let homes = [plain(&self.homes), self.processes.resolve(&self.homes)];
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

    fn first_below(&self, pid: u32) -> Option<PathBuf> {
        self.chain(pid)
            .into_iter()
            .find_map(|p| self.processes.cwd(p).and_then(|cwd| self.below_homes(&cwd)))
    }

    fn outermost_below(&self, pid: u32) -> Option<PathBuf> {
        self.chain(pid)
            .into_iter()
            .filter_map(|p| self.processes.cwd(p).and_then(|cwd| self.below_homes(&cwd)))
            .next_back()
    }

    pub fn descends_from(&self, pid: u32, ancestor: u32) -> bool {
        self.chain(pid).contains(&ancestor)
    }

    pub fn in_bot_run(&self, pid: u32) -> bool {
        self.first_below(pid).is_some()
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
        if !fenced(op) || caller.tier == Tier::App {
            return Ok(());
        }
        match caller.pid {
            Some(pid) if self.in_bot_run(pid) => Err(ApiError::new(
                ErrorCode::Forbidden,
                "a bot run cannot use the Vault",
            )
            .with_reason(BOT_RUN_NO_SECRETS)),
            _ => Ok(()),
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
