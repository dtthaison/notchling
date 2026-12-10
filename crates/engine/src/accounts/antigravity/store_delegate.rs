use super::refresh::{same_login, AgyJob, Trace, VERSION_LIMIT};
use super::*;
use crate::accounts::antigravity::cli_usage;
use crate::accounts::antigravity::isolation;
use crate::accounts::antigravity::scoped_home::{self, ScopedHome, DELEGATE_FOLDER};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub struct Claim {
    root: PathBuf,
    saved: String,
    live_before: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Staged {
    pub id: String,
    pub email: String,
    pub root: PathBuf,
    pub home: PathBuf,
}

impl AntigravityStore {
    pub fn delegate_claim(&self, id: &str) -> Result<Staged, RefreshError> {
        let _gate = self.gate.try_lock().map_err(|_| RefreshError::Busy)?;
        let _op = self.op.try_lock().map_err(|_| RefreshError::Busy)?;
        let now = (self.deps.clock)();
        self.refusal_with(id, now, false)?;
        let program = self
            .deps
            .procs
            .find_binary("agy")
            .ok_or(RefreshError::NoAgy)?;
        let saved = match self.saved_copy(id) {
            Ok(Some(saved)) => saved,
            Ok(None) => return Err(RefreshError::SignIn),
            Err(_) => return Err(RefreshError::Failed),
        };
        let Some(account) = login::account_in(&saved).filter(|a| a.id == id) else {
            return Err(RefreshError::WrongAccount);
        };
        let home = ScopedHome::create_in(&self.paths.data_dir, DELEGATE_FOLDER)
            .map_err(|_| RefreshError::Failed)?;
        self.isolated(&program, &home)?;
        home.stage(&saved).map_err(|_| RefreshError::Failed)?;
        let live_before = self.read_login();
        let staged = Staged {
            id: id.to_string(),
            email: account.email,
            root: home.root().to_path_buf(),
            home: home.home(),
        };
        let root = home.keep();
        lock(&self.inner).delegated.insert(
            id.to_string(),
            Claim {
                root,
                saved,
                live_before,
            },
        );
        Ok(staged)
    }

    fn isolated(&self, program: &Path, home: &ScopedHome) -> Result<(), RefreshError> {
        let job = AgyJob {
            program: program.to_path_buf(),
            args: vec!["--version".to_string()],
            env: home.env(self.refresh.env.as_ref()),
            cwd: home.work(),
            limit: VERSION_LIMIT,
        };
        let out = self.refresh.runner.run(&job, &AtomicBool::new(false));
        if out.timed_out || out.not_started || out.cancelled || out.over_cap {
            return Err(RefreshError::Failed);
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        let version = cli_usage::parse_version(&text).ok_or(RefreshError::BadOutput)?;
        let key = isolation::key(
            program,
            &format!("{}.{}.{}", version.0, version.1, version.2),
        );
        if isolation::is_verified(&self.paths.data_dir, &key) {
            Ok(())
        } else {
            Err(RefreshError::NotIsolated)
        }
    }

    pub fn delegated(&self) -> Vec<String> {
        let mut ids: Vec<String> = lock(&self.inner).delegated.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn delegate_release(&self, id: &str) -> Result<Value, RefreshError> {
        let _op = lock(&self.op);
        let claim = lock(&self.inner)
            .delegated
            .remove(id)
            .ok_or(RefreshError::NoAccount)?;
        let tokens = ScopedHome::at(claim.root.clone()).tokens();
        let cleanup = scoped_home::clear(&claim.root);
        let mut trace = Trace::default();
        let live_unchanged = same_login(&self.read_login(), &claim.live_before);
        let settled = self.settle_staged(id, &claim.saved, &tokens.texts, &mut trace);
        let mut report = trace.to_json();
        report["live_unchanged"] = Value::Bool(live_unchanged);
        report["token_files"] = serde_json::json!(tokens.names);
        report["left_behind"] = Value::Bool(cleanup.left_behind);
        if !live_unchanged {
            lock(&self.inner).refresh_off = Some(RefreshError::LiveChanged);
            return Err(RefreshError::LiveChanged);
        }
        settled.map(|()| report)
    }
}

#[cfg(all(test, unix))]
#[path = "store_delegate_tests.rs"]
mod tests;
