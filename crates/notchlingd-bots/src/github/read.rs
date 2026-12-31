use crate::bots_publish::{AppIds, Keys};
use crate::github_app_wiring::AppRef;
use notchling_work::bots::publish::Failure;
use notchling_work::bots::store::BotStore;
use notchling_work::github::write::{AppClient, WriteTransport};
use notchling_work::github::{Error, ReadTokens, Repo};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const KEEP_FOR: Duration = Duration::from_secs(5 * 60);
const MISSING_FOR: Duration = Duration::from_secs(5 * 60);
const NOT_GRANTED: u16 = 422;

type ClientKey = (String, String, String, String, Vec<&'static str>);

type Missing = (Vec<&'static str>, Instant, u32);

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
    missing: Mutex<HashMap<ClientKey, Missing>>,
}

pub fn read_permissions(granted: &[&str]) -> serde_json::Value {
    let mut asked =
        json!({"contents": "read", "issues": "read", "pull_requests": "read", "metadata": "read"});
    for name in READS_OF_CI.iter().filter(|name| granted.contains(name)) {
        asked[*name] = json!("read");
    }
    asked
}

fn client_key(repo: &Repo, org: &str, app: &AppRef, granted: &[&'static str]) -> ClientKey {
    (
        org.to_string(),
        repo.full().to_lowercase(),
        app.id.clone(),
        app.key.clone(),
        granted.to_vec(),
    )
}

fn refused_names(granted: &[&'static str], installed: &serde_json::Value) -> Vec<&'static str> {
    let mut names = granted.to_vec();
    names.retain(|name| installed.get(name).is_none());
    if names.is_empty() {
        return granted.to_vec();
    }
    names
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
            missing: Mutex::default(),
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
        app: &AppRef,
        granted: &[&'static str],
    ) -> Arc<AppClient> {
        self.clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(client_key(repo, org, app, granted))
            .or_insert_with(|| {
                Arc::new(
                    AppClient::new(self.transport.clone())
                        .with_permissions(read_permissions(granted)),
                )
            })
            .clone()
    }

    fn queued_again(&self, project: &str) -> u32 {
        self.store.queued_again_in(project).unwrap_or(0)
    }

    fn known_missing(&self, place: &ClientKey, project: &str) -> Vec<&'static str> {
        let missing = self.missing.lock().unwrap_or_else(|e| e.into_inner());
        let known = missing.get(place);
        let known = known.filter(|(_, until, _)| Instant::now() < *until);
        let Some((names, _, queued)) = known.cloned() else {
            return Vec::new();
        };
        drop(missing);
        if queued != self.queued_again(project) {
            return Vec::new();
        }
        names
    }

    fn note_missing(&self, place: ClientKey, project: &str, mut names: Vec<&'static str>) {
        names.extend(self.known_missing(&place, project));
        let noted = (
            names,
            Instant::now() + MISSING_FOR,
            self.queued_again(project),
        );
        self.missing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(place, noted);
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
        let mut granted = self
            .grants
            .as_ref()
            .map(|grants| grants(&project))
            .unwrap_or_default();
        let jwt = || {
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
        };
        let gate = || {
            if self.store.repo_owner(&full).ok().flatten().as_ref()
                != Some(&(project.clone(), org.clone()))
                || (self.app_ids)(&project).as_ref() != Some(&app)
            {
                return Err(Error::Unavailable("repository ownership"));
            }
            Ok(())
        };
        let place = client_key(repo, &org, &app, &[]);
        let missing = self.known_missing(&place, &project);
        granted.retain(|name| !missing.contains(name));
        let client = self.client(repo, &org, &app, &granted);
        let mut token = client.token(repo, KEEP_FOR, jwt, gate);
        if !granted.is_empty() && matches!(token, Err(Error::Status(NOT_GRANTED))) {
            token = self
                .client(repo, &org, &app, &[])
                .token(repo, KEEP_FOR, jwt, gate);
            if token.is_ok() {
                let names = refused_names(&granted, &client.installed());
                self.note_missing(place, &project, names);
            }
        }
        Some(token.map(|t| t.reveal()))
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
