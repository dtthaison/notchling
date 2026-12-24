use crate::endpoint::{Endpoint, Via};
use crate::endpoints::{entry_var, Registry, FILE};
use crate::mcp::vault::{RelayAsk, Vault};
use crate::provider::openai::OpenAi;
use crate::relay;
use crate::secrets::{Masker, Secret};
use notchling_engine::vault::VaultEntry;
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
            Endpoint::check_url(&row.name, &row.url, true)?;
            let (token, via) = key_of((&row.name, entry), &row.url, vault, folder, cancel)?;
            let mut endpoint = Endpoint::saved(&row.name, &row.url, Some(Secret::new(token)))?;
            endpoint.via = via;
            Ok(Some(endpoint))
        }
    }
}

pub fn from_entry(
    name: &str,
    vault: Option<&dyn Vault>,
    folder: &Path,
    cancel: &AtomicBool,
    allow_http: bool,
) -> Result<Option<Endpoint>, String> {
    let Some(vault) = vault else {
        return Ok(None);
    };
    let names = [name.to_string()];
    let Ok(found) = vault.entries(&names) else {
        return Ok(None);
    };
    let Some(item) = found.into_iter().find(|e| e.id() == name.to_lowercase()) else {
        return Ok(None);
    };
    let Some(url) = item.url.clone().filter(|u| !u.trim().is_empty()) else {
        return Err(format!(
            "The Vault entry {name} has no URL: save the endpoint's base address (https://host/v1) in it"
        ));
    };
    Endpoint::check_url(name, &url, allow_http)?;
    let (token, via) = key_of((name, &item.name), &url, Some(vault), folder, cancel)?;
    let mut endpoint = Endpoint::from_entry(name, &url, Secret::new(token), allow_http)?;
    endpoint.via = via;
    Ok(Some(endpoint))
}

pub(crate) fn asks_each_time(
    name: &str,
    own: Option<&str>,
    data: Option<&Path>,
    vault: Option<&dyn Vault>,
) -> bool {
    let Some(vault) = vault else {
        return false;
    };
    let registry = data.and_then(|data| Registry::load(&data.join(FILE)).ok());
    let entry_of = |name: &str| match registry.as_ref().and_then(|r| r.get(name)) {
        Some(row) => row.entry.clone(),
        None => Some(name.to_string()),
    };
    let Some(entry) = entry_of(name) else {
        return false;
    };
    let id = entry.to_lowercase();
    if own
        .and_then(entry_of)
        .is_some_and(|o| o.to_lowercase() == id)
    {
        return false;
    }
    let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let now = i64::try_from(since.as_secs()).unwrap_or(i64::MAX);
    let found = vault.entries(&[entry]).unwrap_or_default();
    found
        .iter()
        .any(|e| e.id() == id && e.asks_for_run(true, now))
}

pub(crate) fn masker(provider: &OpenAi, vault: Option<&dyn Vault>) -> Masker {
    let held = vault.map(Vault::held).unwrap_or_default();
    let mut secrets = provider.endpoint().secrets();
    secrets.extend(held.iter().map(String::as_str));
    Masker::of(&secrets)
}

pub(crate) fn variable(item: &VaultEntry) -> String {
    if item.secret_var.is_empty() {
        return entry_var(&item.name);
    }
    item.secret_var.clone()
}

type Key = (String, Option<Via>);

fn key_of(
    (name, entry): (&str, &str),
    url: &str,
    vault: Option<&dyn Vault>,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<Key, String> {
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
    let var = variable(&item);
    let ask = RelayAsk {
        entries: vec![item.name.clone()],
        vars: vec![var.clone()],
        origin: relay::origin(url)?,
        folder: folder.to_path_buf(),
        allow_plain: !url.trim().starts_with("https://"),
    };
    if let Some(relayed) = vault.relay(&ask) {
        return Ok((relay::placeholder(&var), Some(Via(relayed))));
    }
    let command = format!("notchling agent --endpoint {name}");
    let used = vault
        .values(&names, &command, folder, VAULT_WAIT, cancel)
        .map_err(|e| {
            format!("The key for endpoint {name} (Vault entry {entry}) wasn't given out: {e}")
        })?;
    used.env
        .get(&var)
        .filter(|v| !v.is_empty())
        .map(|value| (value.clone(), None))
        .ok_or_else(|| {
            format!("The key for endpoint {name} wasn't given out (Vault entry {entry}).")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::endpoints::{entry_name, Saved};
    use crate::mcp::vault::Used;
    use notchling_engine::vault::Kind;
    use std::collections::BTreeMap;

    struct FakeVault {
        entries: Vec<VaultEntry>,
        env: BTreeMap<String, String>,
        refuse: bool,
        reads: std::sync::atomic::AtomicUsize,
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
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.refuse {
                return Err("The request was refused.".into());
            }
            Ok(Used {
                env: self.env.clone(),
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
                reads: Default::default(),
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

    struct Relaying(Vec<VaultEntry>);

    impl Vault for Relaying {
        fn entries(&self, _: &[String]) -> Result<Vec<VaultEntry>, String> {
            Ok(self.0.clone())
        }

        fn relay(
            &self,
            _: &RelayAsk,
        ) -> Option<std::sync::Arc<dyn notchling_engine::providers::http_stream::HttpStream>>
        {
            Some(std::sync::Arc::new(
                notchling_engine::providers::http_stream::ScriptedStream::new(),
            ))
        }
    }

    #[test]
    fn a_relayed_endpoint_holds_a_placeholder_and_no_value() {
        let (dir, fake) = fixture(true);
        let vault = Relaying(fake.entries.clone());
        let cancel = AtomicBool::new(false);
        let ep = saved("gpu", Some(dir.path()), Some(&vault), dir.path(), &cancel)
            .unwrap()
            .unwrap();
        let var = fake.entries[0].secret_var.clone();
        assert!(ep.via.is_some());
        assert_eq!(ep.secrets(), vec![relay::placeholder(&var)]);
    }

    #[test]
    fn an_entry_that_asks_each_time_is_known_before_its_card() {
        let (dir, fake) = fixture(true);
        let mut entry = fake.entries[0].clone();
        entry.ask = Some(true);
        let vault = Relaying(vec![entry.clone()]);
        let data = Some(dir.path());
        assert!(asks_each_time("gpu", None, data, Some(&vault)));
        assert!(!asks_each_time("gpu", Some("GPU"), data, Some(&vault)));
        entry.ask = Some(false);
        let vault = Relaying(vec![entry]);
        assert!(!asks_each_time("gpu", None, data, Some(&vault)));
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

    fn entry_fixture(url: Option<&str>) -> FakeVault {
        let mut entry = VaultEntry::new("workflow-gpu-qwen", Kind::Token);
        entry.url = url.map(str::to_string);
        let mut env = BTreeMap::new();
        env.insert(entry.secret_var.clone(), "sk-secret-value".to_string());
        FakeVault {
            entries: vec![entry],
            env,
            refuse: false,
            reads: Default::default(),
        }
    }

    fn from_entry_of(
        name: &str,
        vault: Option<&FakeVault>,
        allow_http: bool,
    ) -> Result<Option<Endpoint>, String> {
        let cancel = AtomicBool::new(false);
        from_entry(
            name,
            vault.map(|v| v as &dyn Vault),
            Path::new("/tmp"),
            &cancel,
            allow_http,
        )
    }

    #[test]
    fn a_vault_entry_with_a_url_becomes_an_endpoint_without_the_wrapper() {
        let vault = entry_fixture(Some("https://gpu.example/v1/"));
        let ep = from_entry_of("Workflow-GPU-Qwen", Some(&vault), false)
            .unwrap()
            .unwrap();
        assert_eq!(ep.base, "https://gpu.example/v1");
        assert_eq!(ep.secrets(), vec!["sk-secret-value"]);
    }

    #[test]
    fn a_vault_entry_over_plain_http_needs_the_flag() {
        let vault = entry_fixture(Some("http://100.64.0.9:8000/v1"));
        let err = from_entry_of("workflow-gpu-qwen", Some(&vault), false).unwrap_err();
        assert!(err.contains("--allow-http"), "{err}");
        assert!(from_entry_of("workflow-gpu-qwen", Some(&vault), true)
            .unwrap()
            .is_some());
    }

    #[test]
    fn a_refused_url_never_asks_the_vault_for_the_key() {
        for (url, allow_http) in [
            ("http://100.64.0.9:8000/v1", false),
            ("http://example.com/v1", true),
            ("not a url", false),
        ] {
            let vault = entry_fixture(Some(url));
            assert!(from_entry_of("workflow-gpu-qwen", Some(&vault), allow_http).is_err());
            assert_eq!(
                vault.reads.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "{url}"
            );
        }
        let fine = entry_fixture(Some("https://gpu.example/v1"));
        assert!(from_entry_of("workflow-gpu-qwen", Some(&fine), false).is_ok());
        assert_eq!(fine.reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn a_vault_entry_without_a_url_or_a_missing_one_is_told_apart() {
        let vault = entry_fixture(None);
        let err = from_entry_of("workflow-gpu-qwen", Some(&vault), false).unwrap_err();
        assert!(err.contains("has no URL"), "{err}");
        assert!(from_entry_of("other", Some(&vault), false)
            .unwrap()
            .is_none());
        assert!(from_entry_of("workflow-gpu-qwen", None, false)
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_refused_vault_entry_never_shows_the_key() {
        let mut vault = entry_fixture(Some("https://gpu.example/v1"));
        vault.refuse = true;
        let err = from_entry_of("workflow-gpu-qwen", Some(&vault), false).unwrap_err();
        assert!(err.contains("workflow-gpu-qwen") && !err.contains("sk-secret-value"));
    }

    #[test]
    fn a_damaged_list_is_an_error_not_a_fall_through() {
        let (dir, vault) = fixture(true);
        std::fs::write(dir.path().join(FILE), "{oops").unwrap();
        let err = open(dir.path(), "gpu", Some(&vault)).unwrap_err();
        assert!(err.contains("damaged"), "{err}");
    }
}
