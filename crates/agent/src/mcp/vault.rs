use super::vault_refs::Field;
use notchling_engine::providers::http_stream::HttpStream;
use notchling_engine::vault::{valid_var, Kind, VaultEntry};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Used {
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayAsk {
    pub entries: Vec<String>,
    pub vars: Vec<String>,
    pub origin: String,
    pub folder: PathBuf,
    pub allow_plain: bool,
}

pub const NOT_GIVEN: &str = "A Vault value is never given to this process.";

pub trait Vault: Send + Sync {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String>;

    fn values(
        &self,
        _names: &[String],
        _command: &str,
        _folder: &Path,
        _limit: Duration,
        _cancel: &AtomicBool,
    ) -> Result<Used, String> {
        Err(NOT_GIVEN.into())
    }

    fn relay(&self, _ask: &RelayAsk) -> Option<Arc<dyn HttpStream>> {
        None
    }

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
