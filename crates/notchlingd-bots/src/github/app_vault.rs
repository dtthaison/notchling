use crate::bots_publish::KEY_NAME;
use crate::github_app_ops::{Cards, KeyVault};
use crate::github_app_wiring;
use crate::inbox_ops::InboxOps;
use crate::layout::Layout;
use crate::vault_ops::{ReleaseFor, VaultOps};
use notchling_engine::inbox::Item;
use notchling_engine::organizations::{Organizations, PERSONAL_ID};
use notchling_engine::vault::{now_iso, Kind, VaultEntry, VaultValue};
use notchling_work::bots::BotStore;
use notchling_work::github::write::{AppClient, Https};
use std::sync::Arc;
use zeroize::Zeroizing;

const SITE: &str = "https://github.com";

pub struct RealKeyVault {
    vault: Arc<VaultOps>,
}

impl RealKeyVault {
    pub fn new(vault: Arc<VaultOps>) -> RealKeyVault {
        RealKeyVault { vault }
    }
}

fn scope_of(org: &str) -> Option<String> {
    (org != PERSONAL_ID).then(|| org.to_string())
}

pub fn same_org(found: Option<&str>, org: &str) -> bool {
    found.filter(|o| *o != PERSONAL_ID).map(str::to_string) == scope_of(org)
}

impl RealKeyVault {
    fn in_org(&self, org: &str, entry: &str) -> bool {
        self.vault.is_on() && key_in_org(&self.vault, org, entry)
    }
}

pub fn key_in_org(vault: &VaultOps, org: &str, entry: &str) -> bool {
    matches!(
        vault.store().entry(entry),
        Ok(Some(found)) if same_org(found.organization.as_deref(), org)
    )
}

pub fn release_for(org: &str) -> ReleaseFor {
    ReleaseFor {
        node_name: format!("github-app-{org}"),
        job: "github-app".into(),
        command: format!("github app installations --org {org}"),
        folder: String::new(),
        live: false,
        quiet: false,
    }
}

impl KeyVault for RealKeyVault {
    fn ready(&self) -> bool {
        self.vault.is_on()
    }

    fn has(&self, org: &str, entry: &str) -> bool {
        self.in_org(org, entry)
    }

    fn save(&self, org: &str, entry: &str, pem: &Zeroizing<String>) -> Result<(), String> {
        if !self.vault.is_on() {
            return Err("vault_off".into());
        }
        if !matches!(self.vault.store().entry(entry), Ok(None)) {
            return Err("exists".into());
        }
        let mut item = VaultEntry::new(entry, Kind::Token);
        item.url = Some(SITE.into());
        item.organization = scope_of(org);
        let now = now_iso();
        item.updated = now.clone();
        let value = VaultValue {
            username: String::new(),
            secret: pem.to_string(),
        };
        self.vault
            .store()
            .save(&item, Some(value), None, &now)
            .map(|_| ())
            .map_err(|_| "vault_save".to_string())
    }

    fn read(&self, org: &str, entry: &str) -> Result<Zeroizing<String>, String> {
        if !self.in_org(org, entry) {
            return Err("key_not_released".into());
        }
        self.vault
            .release_key(&release_for(org), entry, &|| Ok(()))
            .map_err(|_| "key_not_released".to_string())
    }

    fn remove(&self, org: &str, entry: &str) -> Result<(), String> {
        if !self.in_org(org, entry) {
            return Err("missing".into());
        }
        match self.vault.store().remove(entry) {
            Ok(true) => Ok(()),
            Ok(false) => Err("missing".into()),
            Err(_) => Err("vault_remove".into()),
        }
    }
}

pub struct InboxCards(pub Arc<InboxOps>);

impl Cards for InboxCards {
    fn raise(&self, item: Item) {
        self.0.raise(item, None);
    }
}

pub fn wire(
    store: &Arc<BotStore>,
    (vault, inbox): (Arc<VaultOps>, Arc<InboxOps>),
    layout: &Layout,
) -> Arc<crate::github_app_ops::GithubAppOps> {
    let orgs = Organizations::new(&layout.data_dir).with_home(&layout.home());
    let projects: Vec<(String, String)> = store
        .list_instances(None, None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| store.project_repo(&row.project).ok().flatten())
        .map(|row| (row.root, row.repo))
        .collect();
    let index = vault.clone();
    let has_key = move |org: &str| key_in_org(&index, org, KEY_NAME);
    github_app_wiring::migrate(
        &orgs,
        &layout.home(),
        &projects,
        &has_key,
        crate::acting_ops::now_ms(),
    );
    crate::github_app_ops::GithubAppOps::new(
        orgs,
        layout.data_dir.clone(),
        Arc::new(RealKeyVault::new(vault)),
        Arc::new(Https),
        Arc::new(InboxCards(inbox)),
        Arc::new(|app: &str, key: &str| AppClient::jwt(app, key)),
        Arc::new(crate::acting_ops::now_ms),
    )
}

#[cfg(test)]
#[path = "app_vault_tests.rs"]
mod tests;
