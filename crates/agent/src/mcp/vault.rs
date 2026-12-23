use super::vault_refs::Field;
use notchling_engine::vault::{valid_var, Kind, VaultEntry};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Used {
    pub env: BTreeMap<String, String>,
    pub hide: Vec<String>,
}

pub trait Vault: Send + Sync {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String>;
    fn values(
        &self,
        names: &[String],
        command: &str,
        folder: &Path,
        limit: Duration,
        cancel: &AtomicBool,
    ) -> Result<Used, String>;

    fn for_mcp(&self) -> Option<Arc<dyn Vault>> {
        None
    }

    fn held(&self) -> Vec<String> {
        Vec::new()
    }

    fn cards(&self) -> Option<Arc<dyn crate::ask_card::Cards>> {
        None
    }

    fn review_log(&self, _session: &str) -> Option<Arc<dyn crate::auto_review::ReviewLog>> {
        None
    }
}

pub fn for_mcp(vault: &Option<Arc<dyn Vault>>) -> Option<Arc<dyn Vault>> {
    let vault = vault.as_ref()?;
    Some(vault.for_mcp().unwrap_or_else(|| vault.clone()))
}

pub fn wait_cancellable<T: Send + 'static>(
    cancel: &AtomicBool,
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(work());
    });
    let end = Instant::now() + limit;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("The Vault request was cancelled.".into());
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("The Vault request ran out of time.".into());
        }
        match receive.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(done) => return Ok(done),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("The Vault request stopped without an answer.".into())
            }
        }
    }
}

pub const UNREACHABLE: &str = "Notchling isn't running, so the Vault can't be read.";

pub fn lookup(
    vault: Option<&dyn Vault>,
    names: &[String],
) -> Result<BTreeMap<String, VaultEntry>, String> {
    let vault = vault.ok_or(UNREACHABLE)?;
    let found = vault.entries(names)?;
    let mut out = BTreeMap::new();
    for name in names {
        let entry = found
            .iter()
            .find(|e| e.id() == name.to_lowercase())
            .ok_or_else(|| format!("{name} isn't in the Vault."))?;
        out.insert(name.clone(), entry.clone());
    }
    Ok(out)
}

pub fn variable(
    entries: &BTreeMap<String, VaultEntry>,
    name: &str,
    field: Field,
) -> Result<String, String> {
    let entry = entries
        .get(name)
        .ok_or_else(|| format!("{name} isn't in the Vault."))?;
    let var = match field {
        Field::Token | Field::Password => entry.secret_var.clone(),
        Field::Username if entry.kind == Kind::Login => entry.user_var.clone(),
        Field::Username => {
            return Err(format!(
                "{name} is a token in the Vault and has no username."
            ))
        }
    };
    if var.is_empty() {
        return Err(format!("{name} has no variable name in the Vault."));
    }
    if !valid_var(&var) {
        return Err(format!(
            "{name} has a variable name in the Vault that a shell can't use."
        ));
    }
    Ok(var)
}
