use crate::bots_publish::KEY_NAME;
use crate::daemon_wiring::Wired;
use crate::github_app_ops::{Cards, KeyVault};
use crate::github_app_wiring;
use crate::inbox_ops::InboxOps;
use crate::layout::Layout;
use crate::vault_ops::{ReleaseFor, VaultOps};
use notchling_engine::bots::publish_text::word;
use notchling_engine::bots::BotStore;
use notchling_engine::github::write::{AppClient, Https};
use notchling_engine::inbox::Item;
use notchling_engine::organizations::{Organizations, PERSONAL_ID};
use notchling_engine::vault::{now_iso, Kind, VaultEntry, VaultValue};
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

impl KeyVault for RealKeyVault {
    fn has(&self, _org: &str, entry: &str) -> bool {
        self.vault.is_on() && matches!(self.vault.store().entry(entry), Ok(Some(_)))
    }

    fn save(&self, org: &str, entry: &str, pem: &Zeroizing<String>) -> Result<(), String> {
        if !self.vault.is_on() {
            return Err("vault_off".into());
        }
        let mut item = VaultEntry::new(entry, Kind::Token);
        item.url = Some(SITE.into());
        item.organization = (org != PERSONAL_ID).then(|| org.to_string());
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

    fn read(&self, _org: &str, entry: &str) -> Result<Zeroizing<String>, String> {
        let who = ReleaseFor {
            node_name: word("bots-publish-identity").to_string(),
            job: "github-app-check".into(),
            command: "github app check".into(),
            folder: String::new(),
        };
        self.vault
            .release_key(&who, entry, &|| Ok(()))
            .map_err(|_| "key_not_released".to_string())
    }

    fn remove(&self, _org: &str, entry: &str) -> Result<(), String> {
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
    wired: &Wired,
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
    let index = wired.vault.clone();
    let has_key = move |_org: &str| matches!(index.store().entry(KEY_NAME), Ok(Some(_)));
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
        Arc::new(RealKeyVault::new(wired.vault.clone())),
        Arc::new(Https),
        Arc::new(InboxCards(wired.inbox.clone())),
        Arc::new(|app: &str, key: &str| AppClient::jwt(app, key)),
        Arc::new(crate::acting_ops::now_ms),
    )
}
