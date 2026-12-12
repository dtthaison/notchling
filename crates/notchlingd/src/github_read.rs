use crate::bots_publish::{AppIds, Keys};
use notchling_engine::bots::store::BotStore;
use notchling_engine::github::write::{AppClient, WriteTransport};
use notchling_engine::github::{Error, ReadTokens, Repo};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

const KEEP_FOR: Duration = Duration::from_secs(5 * 60);

pub struct AppReadTokens {
    store: Arc<BotStore>,
    app_ids: AppIds,
    keys: Arc<dyn Keys>,
    transport: Arc<dyn WriteTransport>,
    clients: Mutex<HashMap<String, Arc<AppClient>>>,
}

pub fn read_permissions() -> serde_json::Value {
    json!({"contents": "read", "issues": "read", "pull_requests": "read", "metadata": "read"})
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
            clients: Mutex::default(),
        }
    }

    fn client(&self, repo: &Repo) -> Arc<AppClient> {
        self.clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(repo.full().to_lowercase())
            .or_insert_with(|| {
                Arc::new(
                    AppClient::new(self.transport.clone()).with_permissions(read_permissions()),
                )
            })
            .clone()
    }
}

impl ReadTokens for AppReadTokens {
    fn token(&self, repo: &Repo) -> Option<Result<Zeroizing<String>, Error>> {
        let row = self.store.project_for_repo(&repo.full()).ok().flatten()?;
        (self.app_ids)(&row.project)?;
        let full = repo.full();
        let token = self.client(repo).token(
            repo,
            KEEP_FOR,
            || {
                self.keys
                    .jwt(&row.project, "github-read", &full, "read")
                    .map_err(|_| Error::Unavailable("app key not released"))
            },
            || Ok::<(), Error>(()),
        );
        Some(token.map(|t| t.reveal()))
    }
}

#[cfg(test)]
#[path = "github_read_tests.rs"]
mod tests;
