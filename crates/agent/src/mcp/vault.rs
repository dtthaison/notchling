use super::vault_refs::Field;
use notchling_engine::vault::{Kind, VaultEntry};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

pub trait Vault: Send + Sync {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String>;
    fn values(
        &self,
        names: &[String],
        command: &str,
        folder: &Path,
        limit: Duration,
    ) -> Result<BTreeMap<String, String>, String>;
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
    Ok(var)
}
