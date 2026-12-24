use crate::contract::{self, Failure};
use ask_card::DaemonCards;
use notchling_agent::ask_card::Cards;
use notchling_agent::auto_review::{review_args, Decided, ReviewLog};
use notchling_agent::endpoint_keys::{same, KeyAt};
use notchling_agent::mcp::vault::{wait_cancellable, Used, Vault};
use notchling_engine::vault::{Kind, VaultEntry};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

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

    fn cards(&self) -> Option<Arc<dyn Cards>> {
        Some(Arc::new(DaemonCards::over_socket(self.socket.clone())))
    }

    fn review_log(&self, session: &str) -> Option<Arc<dyn ReviewLog>> {
        Some(Arc::new(SocketReviewLog {
            socket: self.socket.clone(),
            session: session.to_string(),
        }))
    }
}

pub struct SocketReviewLog {
    pub socket: Option<PathBuf>,
    pub session: String,
}

impl ReviewLog for SocketReviewLog {
    fn decided(&self, decided: &Decided) {
        let args = review_args(&self.session, decided);
        let socket = self.socket.clone();
        let _ = std::thread::Builder::new()
            .name("review-log".into())
            .spawn(move || {
                let _ =
                    DaemonVault { socket }.call(ops::AGENT_REVIEWED, args, Duration::from_secs(2));
            });
    }
}

pub const KEYS_VAR: &str = "NOTCHLING_AGENT_KEYS";

struct Held {
    entry: String,
    value: Zeroizing<String>,
    url: Option<String>,
}

pub struct HeldKeys {
    keys: Vec<Held>,
    inner: DaemonVault,
}

fn taken(name: &str) -> Option<String> {
    let value = std::env::var(name).ok();
    std::env::remove_var(name);
    value.filter(|v| !v.is_empty())
}

impl HeldKeys {
    pub fn take(socket: Option<PathBuf>) -> Option<HeldKeys> {
        let value = taken(crate::agent_runner::KEY_VAR);
        let entry = taken(crate::agent_runner::KEY_ENTRY_VAR);
        let listed = taken(KEYS_VAR);
        let host = value.zip(entry).map(|(value, entry)| Held {
            entry,
            value: Zeroizing::new(value),
            url: None,
        });
        if host.is_none() && listed.is_none() {
            return None;
        }
        let listed: Vec<KeyAt> = listed
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let listed = listed.into_iter().filter_map(|key| {
            Some(Held {
                value: Zeroizing::new(taken(&key.var)?),
                entry: key.entry,
                url: key.url,
            })
        });
        Some(HeldKeys {
            keys: host.into_iter().chain(listed).collect(),
            inner: DaemonVault { socket },
        })
    }

    fn named(&self, names: &[String]) -> Option<Vec<(String, &Held)>> {
        let one = |name: &String| {
            let at = self.keys.iter().position(|k| same(&k.entry, name))?;
            let var = match at {
                0 => crate::agent_runner::KEY_VAR.to_string(),
                n => format!("{}_{n}", crate::agent_runner::KEY_VAR),
            };
            Some((var, &self.keys[at]))
        };
        let held: Option<Vec<_>> = names.iter().map(one).collect();
        held.filter(|found| !found.is_empty())
    }
}

impl Vault for HeldKeys {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
        let Some(held) = self.named(names) else {
            return self.inner.entries(names);
        };
        let entry = |(var, key): (String, &Held)| VaultEntry {
            ask: None,
            allow_rev: None,
            allow_until: None,
            live_rev: None,
            live_until: None,
            expires: None,
            how_to: None,
            kind: Kind::Token,
            name: key.entry.clone(),
            note: String::new(),
            organization: None,
            rev: 0,
            secret_var: var,
            updated: String::new(),
            url: key.url.clone(),
            user_var: String::new(),
        };
        Ok(held.into_iter().map(entry).collect())
    }

    fn values(
        &self,
        names: &[String],
        command: &str,
        folder: &Path,
        limit: Duration,
        cancel: &AtomicBool,
    ) -> Result<Used, String> {
        let Some(held) = self.named(names) else {
            return self.inner.values(names, command, folder, limit, cancel);
        };
        let env = held
            .into_iter()
            .map(|(var, key)| (var, key.value.to_string()))
            .collect();
        Ok(Used {
            env,
            hide: Vec::new(),
        })
    }

    fn held(&self) -> Vec<String> {
        self.keys.iter().map(|key| key.value.to_string()).collect()
    }

    fn for_mcp(&self) -> Option<Arc<dyn Vault>> {
        Some(Arc::new(DaemonVault {
            socket: self.inner.socket.clone(),
        }))
    }

    fn cards(&self) -> Option<Arc<dyn Cards>> {
        self.inner.cards()
    }

    fn review_log(&self, session: &str) -> Option<Arc<dyn ReviewLog>> {
        self.inner.review_log(session)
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
#[path = "vault_tests.rs"]
mod tests;

#[path = "ask_card.rs"]
pub(crate) mod ask_card;
