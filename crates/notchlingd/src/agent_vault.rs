use crate::contract::{self, Failure};
use notchling_agent::mcp::vault::{wait_cancellable, Used, Vault};
use notchling_engine::vault::VaultEntry;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub struct DaemonVault {
    pub socket: Option<PathBuf>,
}

fn said(failure: Failure) -> String {
    failure.message
}

impl DaemonVault {
    fn call(&self, op: &str, args: Value, timeout: Duration) -> Result<Value, String> {
        let mut client = contract::connect(self.socket.as_deref()).map_err(said)?;
        client.set_timeout(timeout);
        contract::call(&mut client, op, args).map_err(said)
    }
}

impl Vault for DaemonVault {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
        let mut out = Vec::new();
        for name in names {
            let reply = self.call(
                ops::VAULT_FIND,
                json!({"query": name}),
                notchling_local_api::CALL_TIMEOUT,
            )?;
            out.extend(named(&reply, name));
        }
        Ok(out)
    }

    fn values(
        &self,
        names: &[String],
        command: &str,
        folder: &Path,
        limit: Duration,
        cancel: &AtomicBool,
    ) -> Result<Used, String> {
        let args =
            json!({"names": names, "command": command, "folder": folder.display().to_string()});
        let socket = self.socket.clone();
        let reply = wait_cancellable(cancel, limit, move || {
            DaemonVault { socket }.call(ops::VAULT_USE, args, limit)
        })??;
        Ok(used_of(&reply))
    }
}

pub fn named(reply: &Value, name: &str) -> Option<VaultEntry> {
    let id = name.to_lowercase();
    reply
        .get("entries")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|v| serde_json::from_value::<VaultEntry>(v.clone()).ok())
        .find(|e| e.id() == id)
}

pub fn used_of(reply: &Value) -> Used {
    let env = reply
        .get("env")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect::<BTreeMap<String, String>>()
        })
        .unwrap_or_default();
    let hide = reply
        .get("hide")
        .and_then(Value::as_object)
        .map(|map| {
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            keys
        })
        .unwrap_or_default();
    Used { env, hide }
}

#[cfg(test)]
#[path = "agent_vault_tests.rs"]
mod tests;
