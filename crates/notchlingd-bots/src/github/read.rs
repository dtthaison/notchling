use crate::bots_publish::{AppIds, Keys};
use notchling_work::bots::publish::Failure;
use notchling_work::bots::store::BotStore;
use notchling_work::github::write::{AppClient, WriteTransport};
use notchling_work::github::{Error, ReadTokens, Repo};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

const KEEP_FOR: Duration = Duration::from_secs(5 * 60);

type ClientKey = (String, String, String, String, Vec<&'static str>);

pub type Grants = Arc<dyn Fn(&str) -> Vec<&'static str> + Send + Sync>;

pub const READS_OF_CI: [&str; 3] = ["checks", "statuses", "actions"];

pub const VAULT_OFF: &str = "the vault is off";
pub const KEY_HELD: &str = "app key not released";
pub const KEY_DENIED: &str = "app key denied";
pub const KEY_INVALID: &str = "app key not valid";
pub const NO_APP: &str = "no app id";

pub struct AppReadTokens {
    store: Arc<BotStore>,
    app_ids: AppIds,
    keys: Arc<dyn Keys>,
    transport: Arc<dyn WriteTransport>,
    grants: Option<Grants>,
    clients: Mutex<HashMap<ClientKey, Arc<AppClient>>>,
}

pub fn read_permissions(granted: &[&str]) -> serde_json::Value {
    let mut asked =
        json!({"contents": "read", "issues": "read", "pull_requests": "read", "metadata": "read"});
    for name in READS_OF_CI.iter().filter(|name| granted.contains(name)) {
        asked[*name] = json!("read");
    }
    asked
}

impl AppReadTokens {
    pub fn new(
        store: Arc<BotStore>,
        app_ids: AppIds,
        keys: Arc<dyn Keys>,
        transport: Arc<dyn WriteTransport>,
    ) -> AppReadTokens {
        AppReadTokens {
            store,
            app_ids,
            keys,
            transport,
            grants: None,
            clients: Mutex::default(),
        }
    }

    pub fn with_grants(mut self, grants: Grants) -> AppReadTokens {
        self.grants = Some(grants);
        self
    }

    fn client(
        &self,
        repo: &Repo,
        org: &str,
        app: &crate::github_app_wiring::AppRef,
        granted: &[&'static str],
    ) -> Arc<AppClient> {
        self.clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((
                org.to_string(),
                repo.full().to_lowercase(),
                app.id.clone(),
                app.key.clone(),
                granted.to_vec(),
            ))
            .or_insert_with(|| {
                Arc::new(
                    AppClient::new(self.transport.clone())
                        .with_permissions(read_permissions(granted)),
                )
            })
            .clone()
    }
}

impl ReadTokens for AppReadTokens {
    fn token(&self, repo: &Repo) -> Option<Result<Zeroizing<String>, Error>> {
        let full = repo.full();
        let (project, org) = match self.store.repo_owner(&full) {
            Ok(mapping) => mapping?,
            Err(_) => return Some(Err(Error::Unavailable("repository ownership"))),
        };
        let app = (self.app_ids)(&project)?;
        let granted = self
            .grants
            .as_ref()
            .map(|grants| grants(&project))
            .unwrap_or_default();
        let token = self.client(repo, &org, &app, &granted).token(
            repo,
            KEEP_FOR,
            || {
                self.keys
                    .jwt(&project, "github-read", &full, "read")
                    .map_err(|failure| {
                        Error::Unavailable(match failure {
                            Failure::Refused("vault_off") => VAULT_OFF,
                            Failure::Refused("key_denied") => KEY_DENIED,
                            Failure::Refused("key_invalid") => KEY_INVALID,
                            Failure::Refused("no_app_id") => NO_APP,
                            _ => KEY_HELD,
                        })
                    })
            },
            || {
                if self.store.repo_owner(&full).ok().flatten().as_ref()
                    != Some(&(project.clone(), org.clone()))
                    || (self.app_ids)(&project).as_ref() != Some(&app)
                {
                    return Err(Error::Unavailable("repository ownership"));
                }
                Ok(())
            },
        );
        Some(token.map(|t| t.reveal()))
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
