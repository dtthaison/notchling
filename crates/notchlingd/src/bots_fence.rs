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

    fn under_homes(&self, dir: &Path) -> bool {
        let plain = |p: &Path| standardize(&p.to_string_lossy());
        let homes = [plain(&self.homes), self.processes.resolve(&self.homes)];
        let dirs = [plain(dir), self.processes.resolve(dir)];
        homes
            .iter()
            .flatten()
            .any(|h| dirs.iter().flatten().any(|d| d.starts_with(h)))
    }

    pub fn in_bot_run(&self, pid: u32) -> bool {
        let mut seen = HashSet::new();
        let mut next = Some(pid);
        while let Some(p) = next.filter(|p| *p > 1 && seen.insert(*p)) {
            if seen.len() > FENCE_DEPTH {
                break;
            }
            if self
                .processes
                .cwd(p)
                .is_some_and(|cwd| self.under_homes(&cwd))
            {
                return true;
            }
            next = self.processes.parent(p);
        }
        false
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

static FENCE: std::sync::OnceLock<BotRunFence> = std::sync::OnceLock::new();

pub fn install(fence: BotRunFence) {
    let _ = FENCE.set(fence);
}

pub fn check(caller: &Caller, op: &str) -> Result<(), ApiError> {
    match FENCE.get() {
        Some(fence) => fence.check(caller, op),
        None => Ok(()),
    }
}
