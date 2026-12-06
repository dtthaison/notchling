use crate::endpoint::Endpoint;
use crate::endpoints::{entry_var, Registry, FILE};
use crate::mcp::vault::Vault;
use crate::secrets::Secret;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const VAULT_WAIT: Duration = Duration::from_secs(120);

pub fn saved(
    name: &str,
    data: Option<&Path>,
    vault: Option<&dyn Vault>,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<Option<Endpoint>, String> {
    let Some(data) = data else {
        return Ok(None);
    };
    let registry = Registry::load(&data.join(FILE))?;
    let Some(row) = registry.get(name) else {
        return Ok(None);
    };
    match &row.entry {
        None => Endpoint::saved(&row.name, &row.url, None).map(Some),
        Some(entry) => {
            let token = key_of(&row.name, entry, vault, folder, cancel)?;
            Endpoint::saved(&row.name, &row.url, Some(Secret::new(token))).map(Some)
        }
    }
}

fn key_of(
    name: &str,
    entry: &str,
    vault: Option<&dyn Vault>,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let Some(vault) = vault else {
        return Err(format!(
            "The key for endpoint {name} is in the Vault entry {entry}, and Notchling isn't running to give it out."
        ));
    };
    let names = [entry.to_string()];
    let found = vault.entries(&names).map_err(|e| {
        format!(
            "The key for endpoint {name} is in the Vault entry {entry}, which can't be read: {e}"
        )
    })?;
    let Some(item) = found.into_iter().find(|e| e.id() == entry.to_lowercase()) else {
        return Err(format!(
            "The Vault entry {entry} for endpoint {name} is gone: add the key again in Accounts."
        ));
    };
    let var = if item.secret_var.is_empty() {
        entry_var(&item.name)
    } else {
        item.secret_var.clone()
    };
    let command = format!("notchling agent --endpoint {name}");
    let used = vault
        .values(&names, &command, folder, VAULT_WAIT, cancel)
        .map_err(|e| {
            format!("The key for endpoint {name} (Vault entry {entry}) wasn't given out: {e}")
        })?;
    used.env
        .get(&var)
        .filter(|v| !v.is_empty())
        .cloned()
        .ok_or_else(|| {
            format!("The key for endpoint {name} wasn't given out (Vault entry {entry}).")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endpoints::{entry_name, Saved};
    use crate::mcp::vault::Used;
    use notchling_engine::vault::{Kind, VaultEntry};
    use std::collections::BTreeMap;

    struct FakeVault {
        entries: Vec<VaultEntry>,
        env: BTreeMap<String, String>,
        refuse: bool,
    }

    impl Vault for FakeVault {
        fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
            Ok(self
                .entries
                .iter()
                .filter(|e| names.iter().any(|n| n.to_lowercase() == e.id()))
                .cloned()
                .collect())
        }

        fn values(
            &self,
            _names: &[String],
            _command: &str,
            _folder: &Path,
            _limit: Duration,
            _cancel: &AtomicBool,
        ) -> Result<Used, String> {
            if self.refuse {
                return Err("The request was refused.".into());
            }
            Ok(Used {
                env: self.env.clone(),
                hide: Vec::new(),
            })
        }
    }

    fn fixture(keyed: bool) -> (tempfile::TempDir, FakeVault) {
        let dir = tempfile::tempdir().unwrap();
        let mut registry = Registry::default();
        let mut gpu = Saved::new("gpu", "custom", "https://gpu.example/v1");
        if keyed {
            gpu.entry = Some(entry_name("gpu"));
        }
        registry.upsert(gpu);
        registry.save(&dir.path().join(FILE)).unwrap();
        let entry = VaultEntry::new(&entry_name("gpu"), Kind::Token);
        let mut env = BTreeMap::new();
        env.insert(entry.secret_var.clone(), "sk-secret-value".to_string());
        (
            dir,
            FakeVault {
                entries: vec![entry],
                env,
                refuse: false,
            },
        )
    }

    fn open(dir: &Path, name: &str, vault: Option<&FakeVault>) -> Result<Option<Endpoint>, String> {
        let cancel = AtomicBool::new(false);
        saved(
            name,
            Some(dir),
            vault.map(|v| v as &dyn Vault),
            Path::new("/tmp"),
            &cancel,
        )
    }

    #[test]
    fn a_keyed_endpoint_takes_its_key_from_the_vault() {
        let (dir, vault) = fixture(true);
        let ep = open(dir.path(), "GPU", Some(&vault)).unwrap().unwrap();
        assert_eq!(ep.name, "gpu");
        assert_eq!(ep.base, "https://gpu.example/v1");
        assert_eq!(ep.secrets(), vec!["sk-secret-value"]);
        assert_eq!(
            ep.auth_for("https://gpu.example/v1/models").unwrap()[0].1,
            "Bearer sk-secret-value"
        );
    }

    #[test]
    fn a_keyless_endpoint_needs_no_vault() {
        let (dir, _) = fixture(false);
        let ep = open(dir.path(), "gpu", None).unwrap().unwrap();
        assert!(ep.key.is_none());
        assert!(ep
            .auth_for("https://gpu.example/v1/models")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_refused_or_missing_vault_names_the_endpoint_and_never_the_key() {
        let (dir, mut vault) = fixture(true);
        vault.refuse = true;
        let err = open(dir.path(), "gpu", Some(&vault)).unwrap_err();
        assert!(err.contains("gpu") && err.contains("agent-gpu"), "{err}");
        assert!(!err.contains("sk-secret-value"));
        let err = open(dir.path(), "gpu", None).unwrap_err();
        assert!(err.contains("isn't running"), "{err}");
        vault.refuse = false;
        vault.env.clear();
        let err = open(dir.path(), "gpu", Some(&vault)).unwrap_err();
        assert!(err.contains("wasn't given out"), "{err}");
        vault.entries.clear();
        let err = open(dir.path(), "gpu", Some(&vault)).unwrap_err();
        assert!(err.contains("is gone"), "{err}");
    }

    #[test]
    fn an_unknown_name_falls_through_to_the_environment_path() {
        let (dir, vault) = fixture(true);
        assert!(open(dir.path(), "openrouter", Some(&vault))
            .unwrap()
            .is_none());
        let cancel = AtomicBool::new(false);
        assert!(saved("gpu", None, None, Path::new("/tmp"), &cancel)
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_damaged_list_is_an_error_not_a_fall_through() {
        let (dir, vault) = fixture(true);
        std::fs::write(dir.path().join(FILE), "{oops").unwrap();
        let err = open(dir.path(), "gpu", Some(&vault)).unwrap_err();
        assert!(err.contains("damaged"), "{err}");
    }
}
