use super::refresh::{refresh_token_of, same_login, AgyJob, Trace, VERSION_LIMIT};
use super::*;
use crate::accounts::antigravity::cli_usage;
use crate::accounts::antigravity::isolation;
use crate::accounts::antigravity::scoped_home::{self, Proc, ScopedHome, DELEGATE_FOLDER};

pub type Alive<'a> = &'a dyn Fn(&Proc) -> bool;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub struct Claim {
    root: PathBuf,
    saved: String,
    live_before: Option<String>,
    token: String,
    holder: Holder,
    first_failed: Option<f64>,
}

pub const SETTLE_GIVE_UP_SECS: f64 = 1800.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Holder {
    pub pid: Option<u32>,
    pub start: Option<u64>,
    pub until: Option<f64>,
}

impl Holder {
    pub fn gone(&self, alive: Alive<'_>, now: f64) -> bool {
        match self.pid {
            Some(pid) => !alive(&Proc {
                pid,
                start: self.start,
                group: false,
            }),
            None => self.until.is_some_and(|until| now > until),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Staged {
    pub program: PathBuf,
    pub id: String,
    pub email: String,
    pub root: PathBuf,
    pub home: PathBuf,
    pub claim: String,
}

pub(super) fn claim_token(fill: impl FnOnce(&mut [u8]) -> bool) -> Result<String, RefreshError> {
    let mut bytes = [0u8; 16];
    if !fill(&mut bytes) {
        return Err(RefreshError::Failed);
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn unsaved(trace: &Trace) -> Result<(), RefreshError> {
    if trace.rotation_lost() {
        Err(RefreshError::Failed)
    } else {
        Ok(())
    }
}

fn holds_rotation(id: &str, saved: &str, texts: &[String]) -> bool {
    let before = refresh_token_of(saved);
    texts.iter().any(|text| {
        login::account_in(text).is_some_and(|a| a.id == id)
            && refresh_token_of(text).is_some_and(|after| before.as_deref() != Some(after.as_str()))
    })
}

fn names(login: &Option<String>, id: &str) -> bool {
    login
        .as_deref()
        .and_then(login::account_in)
        .is_some_and(|a| a.id == id)
}

impl AntigravityStore {
    pub fn delegate_claim(&self, id: &str) -> Result<Staged, RefreshError> {
        self.delegate_claim_held(id, Holder::default())
    }

    pub fn delegate_claim_held(&self, id: &str, holder: Holder) -> Result<Staged, RefreshError> {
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
        let live_before = self
            .read_login_checked()
            .map_err(|_| RefreshError::Failed)?;
        let token = claim_token(|bytes| SystemRandom::new().fill(bytes).is_ok())?;
        let staged = Staged {
            program,
            id: id.to_string(),
            email: account.email,
            root: home.root().to_path_buf(),
            home: home.home(),
            claim: token.clone(),
        };
        let root = home.keep();
        lock(&self.inner).delegated.insert(
            id.to_string(),
            Claim {
                root,
                saved,
                live_before,
                token,
                holder,
                first_failed: None,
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

    pub fn delegate_reading(&self, id: &str, token: &str, alive: Alive<'_>) -> bool {
        let (root, email) = {
            let inner = lock(&self.inner);
            let Some(claim) = inner.delegated.get(id).filter(|c| c.token == token) else {
                return false;
            };
            let Some(account) = login::account_in(&claim.saved) else {
                return false;
            };
            (claim.root.clone(), account.email)
        };
        let Some(child) = scoped_home::children(&root)
            .into_iter()
            .rev()
            .find(|child| {
                alive(&Proc {
                    group: false,
                    ..*child
                })
            })
        else {
            return false;
        };
        let Some(usage) = quota::delegate_usage(
            self.deps.procs.as_ref(),
            self.deps.http.as_ref(),
            child.pid,
            &email,
            (self.deps.clock)(),
        ) else {
            return false;
        };
        let mut inner = lock(&self.inner);
        if !inner.delegated.get(id).is_some_and(|c| c.token == token) {
            return false;
        }
        inner.usage.insert(id.into(), usage);
        self.keep_usage(&inner.usage);
        true
    }

    pub fn delegate_release(&self, id: &str, claim: &str) -> Result<Value, RefreshError> {
        self.delegate_release_with(id, claim, &|_: &Proc| false)
    }

    pub fn delegate_release_with(
        &self,
        id: &str,
        claim: &str,
        alive: Alive<'_>,
    ) -> Result<Value, RefreshError> {
        let _op = lock(&self.op);
        let claim = {
            let mut inner = lock(&self.inner);
            match inner.delegated.get(id) {
                None => return Err(RefreshError::NoAccount),
                Some(held) if held.token != claim => return Err(RefreshError::InUse),
                Some(_) => inner.delegated.remove(id).ok_or(RefreshError::NoAccount)?,
            }
        };
        self.settle_claim(id, claim, alive, false)
    }

    pub fn delegate_sweep(&self, alive: Alive<'_>, now: f64) -> Vec<String> {
        let _op = lock(&self.op);
        let gone: Vec<(String, Claim)> = {
            let mut inner = lock(&self.inner);
            let ids: Vec<String> = inner
                .delegated
                .iter()
                .filter(|(_, claim)| claim.holder.gone(alive, now))
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.delegated.remove(&id).map(|claim| (id, claim)))
                .collect()
        };
        let mut freed: Vec<String> = Vec::new();
        for (id, claim) in gone {
            let _ = self.settle_claim(&id, claim, alive, true);
            if !lock(&self.inner).delegated.contains_key(&id) {
                freed.push(id);
            }
        }
        freed.sort();
        freed
    }

    fn keep(&self, id: &str, claim: Claim) {
        lock(&self.inner).delegated.insert(id.to_string(), claim);
    }

    fn failed(
        &self,
        id: &str,
        mut claim: Claim,
        error: RefreshError,
        sweeping: bool,
        rotated: bool,
    ) -> Result<Value, RefreshError> {
        let now = (self.deps.clock)();
        let since = *claim.first_failed.get_or_insert(now);
        let stale = matches!(self.saved_copy(id), Ok(saved) if saved.as_deref() != Some(claim.saved.as_str()));
        let expired = !rotated && now - since >= SETTLE_GIVE_UP_SECS;
        if sweeping && (stale || expired) {
            scoped_home::clear(&claim.root);
            return Err(error);
        }
        self.keep(id, claim);
        Err(error)
    }

    fn settle_claim(
        &self,
        id: &str,
        claim: Claim,
        alive: Alive<'_>,
        sweeping: bool,
    ) -> Result<Value, RefreshError> {
        if scoped_home::children(&claim.root).iter().any(alive) {
            self.keep(id, claim);
            return Err(RefreshError::Busy);
        }
        let scoped = ScopedHome::at(claim.root.clone());
        let tokens = scoped.tokens();
        scoped.keep();
        let rotated = holds_rotation(id, &claim.saved, &tokens.texts);
        let Ok(live_after) = self.read_login_checked() else {
            return self.failed(id, claim, RefreshError::Failed, sweeping, rotated);
        };
        let leaked = names(&live_after, id) && !same_login(&live_after, &claim.live_before);
        let mut trace = Trace::default();
        if leaked {
            lock(&self.inner).refresh_off = Some(RefreshError::LiveChanged);
            let settled = self
                .settle(id, &claim.saved, &tokens.texts, &mut trace, false)
                .and_then(|()| unsaved(&trace));
            if let Err(error) = settled {
                return self.failed(id, claim, error, sweeping, rotated);
            }
            scoped_home::clear(&claim.root);
            return Err(RefreshError::LiveChanged);
        }
        let settled = self
            .settle_staged(id, &claim.saved, &tokens.texts, &mut trace)
            .and_then(|()| unsaved(&trace));
        if let Err(error) = settled {
            return self.failed(id, claim, error, sweeping, rotated);
        }
        let cleanup = scoped_home::clear(&claim.root);
        let mut report = trace.to_json();
        report["live_unchanged"] = Value::Bool(same_login(&live_after, &claim.live_before));
        report["token_files"] = serde_json::json!(tokens.names);
        report["left_behind"] = Value::Bool(cleanup.left_behind);
        Ok(report)
    }
}

#[cfg(all(test, unix))]
#[path = "store_delegate_tests.rs"]
mod tests;
