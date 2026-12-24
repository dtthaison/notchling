use crate::consent_ops::{ConsentOps, Handler};
use crate::op_group::OpGroup;
use crate::vault_ops::VaultOps;
use notchling_agent::endpoint::Endpoint;
use notchling_agent::endpoints::{
    self, check_name, entry_name, names_a_model, preset, Probe, Registry, Saved, TestReport, FILE,
};
use notchling_agent::provider::openai::OpenAi;
use notchling_agent::secrets::Secret;
use notchling_engine::consent::{Consent, ENDPOINT};
use notchling_engine::providers::http_stream::HttpStream;
use notchling_engine::vault::{Kind, VaultEntry};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

const HIDDEN: &str = "[hidden]";
const MODEL_NAME: &str = "A model's name has no spaces and at most 120 characters.";

pub struct Endpoints {
    pub(crate) me: Weak<Endpoints>,
    pub(crate) consent: Arc<ConsentOps>,
    pub(crate) vault: Arc<VaultOps>,
    pub(crate) file: PathBuf,
    http: Arc<dyn HttpStream>,
    retry: Option<Vec<Duration>>,
    writing: Mutex<()>,
}

pub(crate) fn failed(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Failed, message)
}

pub(crate) fn bad(message: impl Into<String>) -> ApiError {
    ApiError::bad_request(message)
}

pub(crate) fn text(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn named(args: &Value) -> Result<String, ApiError> {
    let name = text(args, "name").ok_or_else(|| bad("name is the endpoint's name"))?;
    check_name(&name).map_err(bad)
}

pub(crate) fn gone(name: &str) -> ApiError {
    bad(format!("There is no endpoint named {name}."))
}

pub(crate) fn project(row: &Saved) -> Value {
    json!({
        "name": row.name,
        "preset": row.preset,
        "url": row.url,
        "host": row.host(),
        "keyless": row.keyless(),
        "entry": row.entry,
        "owned": row.owned,
        "models": row.offered(),
        "probe": row.probe,
        "updated": row.updated,
    })
}

pub(crate) fn base_of(
    args: &Value,
    id: &str,
    before: Option<&Saved>,
) -> Result<(String, String), ApiError> {
    let chosen = match text(args, "preset") {
        Some(p) => preset(&p).map(|p| p.name.to_string()).ok_or_else(|| {
            bad(format!(
                "{p} is not a preset: {}.",
                endpoints::preset_names().join(", ")
            ))
        })?,
        None => before
            .map(|b| b.preset.clone())
            .unwrap_or_else(|| "custom".into()),
    };
    let url = text(args, "url")
        .or_else(|| {
            before
                .filter(|_| args.get("preset").is_none())
                .map(|b| b.url.clone())
        })
        .or_else(|| preset(&chosen).map(|p| p.url.to_string()))
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| {
            bad(format!(
                "Endpoint {id} needs a URL: give one, or a preset that has one."
            ))
        })?;
    Ok((chosen, url))
}

fn scrub(text: &str, secrets: &[String]) -> String {
    secrets
        .iter()
        .filter(|s| !s.is_empty())
        .fold(text.to_string(), |t, s| t.replace(s.as_str(), HIDDEN))
}

fn unreached(why: String) -> TestReport {
    TestReport {
        probe: Probe {
            ok: false,
            reachable: false,
            model: None,
            tools: None,
            context: None,
            error: Some(why),
            at: endpoints::now(),
        },
        models: Vec::new(),
        serves: None,
    }
}

impl Endpoints {
    pub fn new(
        consent: Arc<ConsentOps>,
        vault: Arc<VaultOps>,
        data_dir: PathBuf,
        http: Arc<dyn HttpStream>,
    ) -> Arc<Endpoints> {
        Endpoints::with_retry(consent, vault, data_dir, http, None)
    }

    pub fn with_retry(
        consent: Arc<ConsentOps>,
        vault: Arc<VaultOps>,
        data_dir: PathBuf,
        http: Arc<dyn HttpStream>,
        retry: Option<Vec<Duration>>,
    ) -> Arc<Endpoints> {
        let endpoints = Arc::new_cyclic(|me| Endpoints {
            me: me.clone(),
            consent: consent.clone(),
            vault,
            file: data_dir.join(FILE),
            http,
            retry,
            writing: Mutex::new(()),
        });
        consent.register(ENDPOINT, Arc::new(Apply(endpoints.me.clone())));
        endpoints
    }

    pub(crate) fn load(&self) -> Result<Registry, ApiError> {
        Registry::load(&self.file).map_err(failed)
    }

    pub(crate) fn hold(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writing.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn list(&self) -> Result<Value, ApiError> {
        let registry = self.load()?;
        let rows: Vec<Value> = registry.endpoints.iter().map(project).collect();
        Ok(json!({"endpoints": rows}))
    }

    fn key_of(&self, row: &Saved) -> Result<Option<Secret>, String> {
        let Some(name) = &row.entry else {
            return Ok(None);
        };
        if !self.vault.is_on() {
            return Err("The Secret Vault is off, so the key can't be read.".into());
        }
        let store = self.vault.store();
        let entry = store
            .entry(name)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("The Vault entry {name} is gone."))?;
        if entry.asks() {
            return Err(format!(
                "The Vault entry {name} asks before each use: test the endpoint in Notchling."
            ));
        }
        let value = store
            .value(&entry)
            .map_err(|e| e.to_string())?
            .filter(|v| !v.secret.is_empty())
            .ok_or_else(|| format!("The Vault entry {name} has no key saved."))?;
        Ok(Some(Secret::new(value.secret)))
    }

    fn run_test(&self, row: &Saved, key: Option<Secret>, model: Option<&str>) -> TestReport {
        let key = match key {
            Some(key) => Ok(Some(key)),
            None => self.key_of(row),
        };
        let built = key.and_then(|key| Endpoint::saved(&row.name, &row.url, key));
        match built {
            Ok(endpoint) => {
                let secrets: Vec<String> =
                    endpoint.secrets().iter().map(|s| s.to_string()).collect();
                let mut provider = OpenAi::new(endpoint, self.http.clone());
                if let Some(delays) = &self.retry {
                    provider = provider.with_retry(delays.clone());
                }
                let cancel = Arc::new(AtomicBool::new(false));
                let mut report = endpoints::test(&provider, model, &cancel);
                report.probe.error = report.probe.error.map(|e| scrub(&e, &secrets));
                report
            }
            Err(why) => unreached(why),
        }
    }

    fn record(&self, tested: &Saved, report: &TestReport) -> Result<Saved, ApiError> {
        let _held = self.hold();
        let mut registry = self.load()?;
        let name = &tested.name;
        let mut row = registry.get(name).cloned().ok_or_else(|| gone(name))?;
        if row.url != tested.url {
            return Ok(row);
        }
        row.learn(report);
        row.updated = endpoints::now();
        registry.upsert(row.clone());
        registry.save(&self.file).map_err(failed)?;
        Ok(row)
    }

    fn test(&self, args: &Value) -> Result<Value, ApiError> {
        let id = named(args)?;
        let model = text(args, "model").map(|m| m.trim().to_string());
        if model.as_deref().is_some_and(|m| !names_a_model(m)) {
            return Err(bad(MODEL_NAME));
        }
        let row = self.load()?.get(&id).cloned().ok_or_else(|| gone(&id))?;
        let report = self.run_test(&row, None, model.as_deref());
        let saved = self.record(&row, &report)?;
        Ok(json!({
            "name": id,
            "endpoint": project(&saved),
            "probe": report.probe,
            "models": report.models,
        }))
    }

    fn secret_of(args: &Value) -> Result<Option<String>, ApiError> {
        match args.get("key") {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.is_empty() => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(bad("key must be text")),
        }
    }

    pub(crate) fn vault_entry(&self, name: &str) -> Result<VaultEntry, ApiError> {
        if !self.vault.is_on() {
            return Err(self.vault.off_refusal());
        }
        self.vault
            .store()
            .entry(name)
            .map_err(|e| failed(e.to_string()))?
            .ok_or_else(|| bad(format!("There is no Vault entry named {name}.")))
    }

    fn save(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = named(args)?;
        let key = Self::secret_of(args)?;
        let given = text(args, "vaultEntry");
        if key.is_some() && given.is_some() {
            return Err(bad("Give a key or a Vault entry, not both."));
        }
        let probing = args.get("probe").and_then(Value::as_bool) != Some(false);
        let held = self.hold();
        let mut registry = self.load()?;
        let before = registry.get(&id).cloned();
        let (chosen, url) = base_of(args, &id, before.as_ref())?;
        let name = entry_name(&id);
        let mine = before
            .as_ref()
            .is_some_and(|b| b.owned && b.entry.as_deref() == Some(name.as_str()));
        let (entry, owned, keyed) = match (&key, &given) {
            (Some(_), _) => (Some(name.clone()), true, true),
            (None, Some(g)) => (Some(self.vault_entry(g)?.name), false, true),
            (None, None) => match &before {
                Some(b) => (b.entry.clone(), b.owned, b.entry.is_some()),
                None => (None, false, false),
            },
        };
        let base = Endpoint::normalized(&url, keyed).map_err(bad)?;
        let drops = before.as_ref().is_some_and(|b| b.owned && b.entry != entry);
        if drops && !self.vault.is_on() {
            return Err(self.vault.off_refusal());
        }
        let mut made = false;
        if let Some(secret) = &key {
            if !self.vault.is_on() {
                return Err(self.vault.off_refusal());
            }
            let existing = self
                .vault
                .store()
                .entry(&name)
                .map_err(|e| failed(e.to_string()))?;
            if existing.is_some() && !mine {
                return Err(bad(format!(
                    "The Vault already has an entry named {name}: remove it, or point the endpoint at it with a Vault entry."
                )));
            }
            made = existing.is_none();
            let mut item = existing.unwrap_or_else(|| VaultEntry::new(&name, Kind::Token));
            item.url = Some(base.clone());
            let entry_json = serde_json::to_value(&item).map_err(|e| failed(e.to_string()))?;
            let mut saving = json!({"entry": entry_json, "value": {"secret": secret}});
            if !made {
                saving["replacing"] = json!(name);
            }
            self.vault.call(caller, ops::VAULT_SAVE, &saving)?;
        } else if owned && mine && before.as_ref().is_some_and(|b| b.url != base) {
            if let Ok(Some(mut item)) = self.vault.store().entry(&name) {
                item.url = Some(base.clone());
                if let Ok(entry_json) = serde_json::to_value(&item) {
                    let _ = self.vault.call(
                        caller,
                        ops::VAULT_SAVE,
                        &json!({"entry": entry_json, "replacing": name}),
                    );
                }
            }
        }
        let mut row = Saved::new(&id, &chosen, &base);
        row.entry = entry.clone();
        row.owned = owned;
        if let Some(b) = &before {
            row.models = b.models.clone();
            row.probe = b.probe.clone();
            if b.url == base {
                row.named = b.named.clone();
            }
        }
        registry.upsert(row.clone());
        if let Err(e) = registry.save(&self.file) {
            if made {
                let _ = self
                    .vault
                    .call(caller, ops::VAULT_REMOVE, &json!({"name": name}));
            }
            return Err(failed(e));
        }
        if let Some(old) = before.as_ref().filter(|b| b.owned && b.entry != entry) {
            if let Some(old_entry) = &old.entry {
                let _ = self
                    .vault
                    .call(caller, ops::VAULT_REMOVE, &json!({"name": old_entry}));
            }
        }
        drop(held);
        if probing {
            let report = self.run_test(&row, key.map(Secret::new), None);
            row = self.record(&row, &report)?;
        }
        Ok(json!({
            "saved": true,
            "created": before.is_none(),
            "endpoint": project(&row),
            "probe": row.probe,
            "models": row.offered(),
        }))
    }

    fn remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = named(args)?;
        if !self.vault.is_on() && self.load()?.get(&id).is_some_and(|r| r.owned) {
            return Err(self.vault.off_refusal());
        }
        let row = {
            let _held = self.hold();
            let mut registry = self.load()?;
            let row = registry.remove(&id).ok_or_else(|| gone(&id))?;
            registry.save(&self.file).map_err(failed)?;
            row
        };
        let mut dropped = false;
        if let (true, Some(entry)) = (row.owned, &row.entry) {
            dropped = self
                .vault
                .call(caller, ops::VAULT_REMOVE, &json!({"name": entry}))
                .is_ok();
        }
        Ok(json!({"removed": true, "name": id, "entryRemoved": dropped}))
    }
}

pub(crate) struct Apply(pub(crate) Weak<Endpoints>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match self.0.upgrade() {
            Some(endpoints) => endpoints.still_fits(row),
            None => Err("stopping".to_string()),
        }
    }
}

#[cfg(test)]
#[path = "endpoints_tests.rs"]
mod tests;

impl OpGroup for Endpoints {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::AGENT_ENDPOINTS => Some(OpSpec::AGENT_READ),
            ops::AGENT_ENDPOINT_TEST | ops::AGENT_ENDPOINT_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::AGENT_ENDPOINT_SAVE | ops::AGENT_ENDPOINT_REMOVE => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::AGENT_ENDPOINTS => self.list(),
            ops::AGENT_ENDPOINT_TEST => self.test(args),
            ops::AGENT_ENDPOINT_REQUEST => self.request(caller, args),
            ops::AGENT_ENDPOINT_SAVE => self.save(caller, args),
            ops::AGENT_ENDPOINT_REMOVE => self.remove(caller, args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}
