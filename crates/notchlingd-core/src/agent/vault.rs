use crate::contract::{self, Failure};
use ask_card::DaemonCards;
use notchling_agent::ask_card::Cards;
use notchling_agent::auto_review::{review_args, Decided, ReviewLog};
use notchling_agent::mcp::vault::{RelayAsk, Used, Vault};
use notchling_agent::relay::client::RelayStream;
use notchling_engine::providers::http_stream::HttpStream;
use notchling_engine::vault::{Kind, VaultEntry};
use notchling_local_api::ops;
use serde_json::{json, Value};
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

    fn relay(&self, ask: &RelayAsk) -> Option<Arc<dyn HttpStream>> {
        let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("notchling"));
        Some(RelayStream::shared(program, ask, contract::exit_of_reason))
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

pub struct HeldKeys {
    entry: String,
    value: Zeroizing<String>,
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
        let (value, entry) = value.zip(entry)?;
        Some(HeldKeys {
            entry,
            value: Zeroizing::new(value),
            inner: DaemonVault { socket },
        })
    }

    fn holds(&self, names: &[String]) -> bool {
        let mine = self.entry.to_lowercase();
        !names.is_empty() && names.iter().all(|name| name.to_lowercase() == mine)
    }
}

impl Vault for HeldKeys {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
        if !self.holds(names) {
            return self.inner.entries(names);
        }
        Ok(vec![VaultEntry {
            ask: None,
            allow_rev: None,
            allow_until: None,
            live_rev: None,
            live_until: None,
            expires: None,
            how_to: None,
            kind: Kind::Token,
            name: self.entry.clone(),
            note: String::new(),
            organization: None,
            rev: 0,
            secret_var: crate::agent_runner::KEY_VAR.to_string(),
            updated: String::new(),
            url: None,
            user_var: String::new(),
        }])
    }

    fn values(
        &self,
        names: &[String],
        command: &str,
        folder: &Path,
        limit: Duration,
        cancel: &AtomicBool,
    ) -> Result<Used, String> {
        if !self.holds(names) {
            return self.inner.values(names, command, folder, limit, cancel);
        }
        let var = crate::agent_runner::KEY_VAR.to_string();
        Ok(Used {
            env: [(var, self.value.to_string())].into(),
        })
    }

    fn relay(&self, ask: &RelayAsk) -> Option<Arc<dyn HttpStream>> {
        match self.holds(&ask.entries) {
            true => None,
            false => self.inner.relay(ask),
        }
    }

    fn held(&self) -> Vec<String> {
        vec![self.value.to_string()]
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

#[cfg(test)]
#[path = "vault_tests.rs"]
mod tests;

#[path = "ask_card.rs"]
pub(crate) mod ask_card;
