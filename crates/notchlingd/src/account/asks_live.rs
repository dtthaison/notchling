use crate::account_asks::Book;
use crate::account_ids::AccountIds;
use crate::accounts_ops::AccountsOps;
use crate::accounts_signin::SignIns;
use crate::acting_ops::ActingOps;
use crate::codex_ops::CodexOps;
use crate::every_session::EverySession;
use crate::providers_ops::ProvidersOps;
use crate::switches::SwitchFlag;
use notchling_engine::accounts::claude::{ClaudeAccounts, Snapshot};
use notchling_engine::accounts::codex::store::lane::{session_account, AccountIssue};
use notchling_engine::organizations::{Kind, Organizations, Resolved};
use notchling_engine::providers::{ProviderId, ProviderState};
use notchling_engine::sessions::{Agent, Lane};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct LiveBook {
    pub claude: Arc<ClaudeAccounts>,
    pub signins: Arc<SignIns>,
    pub providers: Arc<ProvidersOps>,
    pub acting: Arc<ActingOps>,
    pub orgs: Organizations,
    pub ids: AccountIds,
    pub accounts: Arc<SwitchFlag>,
    pub home: PathBuf,
    pub codex: Option<(Arc<CodexOps>, Arc<EverySession>)>,
}

impl LiveBook {
    pub fn new(
        accounts_ops: &AccountsOps,
        providers: Arc<ProvidersOps>,
        acting: Arc<ActingOps>,
        orgs: Organizations,
        daemon_dir: &Path,
        accounts: Arc<SwitchFlag>,
        home: &Path,
    ) -> LiveBook {
        LiveBook {
            claude: accounts_ops.store(),
            signins: accounts_ops.signins(),
            providers,
            acting,
            orgs,
            ids: AccountIds::in_dir(daemon_dir),
            accounts,
            home: home.to_path_buf(),
            codex: None,
        }
    }

    pub fn with_codex(mut self, codex: Arc<CodexOps>, every: Arc<EverySession>) -> LiveBook {
        self.codex = Some((codex, every));
        self
    }
}

impl Book for LiveBook {
    fn claude(&self) -> Snapshot {
        self.claude.snapshot()
    }

    fn main_holds(&self, raw: &str) -> bool {
        self.claude.main_holds(raw)
    }

    fn signing_in(&self) -> bool {
        self.signins.running()
    }

    fn lanes(&self) -> Vec<Lane> {
        self.claude.env().lanes.all()
    }

    fn providers(&self) -> Vec<(String, ProviderState)> {
        self.providers.states()
    }

    fn agents(&self) -> Vec<Agent> {
        self.acting.agents_fresh()
    }

    fn closed(&self) -> bool {
        self.orgs.view().is_closed()
    }

    fn listing(&self, kind: Kind) -> Option<Vec<(String, Option<String>)>> {
        self.orgs.listing(kind)
    }

    fn resolve(&self, kind: Kind, key: &str, field: Option<&str>) -> Resolved {
        self.orgs.view().resolve(kind, key, field)
    }

    fn folder_org(&self, folder: &str) -> String {
        self.orgs
            .view()
            .folder_here(Path::new(folder), &self.home)
            .organization
    }

    fn main_dir(&self) -> String {
        self.acting.roots.main_dir.to_string_lossy().into_owned()
    }

    fn home(&self) -> String {
        self.home.to_string_lossy().into_owned()
    }

    fn accounts_on(&self) -> bool {
        self.accounts.is_on()
    }

    fn acting_on(&self) -> bool {
        self.acting.is_on()
    }

    fn can_add(&self, provider: &str) -> bool {
        provider != ProviderId::CLAUDE_CODE && self.providers.can_add(provider)
    }

    fn add_limit_ms(&self) -> i64 {
        i64::try_from(self.providers.add_limit().as_millis()).unwrap_or(i64::MAX)
    }

    fn added(&self, attempt: u64) -> Option<Vec<String>> {
        self.providers.added(attempt)
    }

    fn id(&self, provider: &str, raw: &str) -> Option<String> {
        self.ids.id(provider, raw)
    }

    fn lane_id(&self, name: &str) -> Option<String> {
        self.ids.lane(name)
    }

    fn place(&self, kind: Kind, raw: &str, organization: &str) -> bool {
        self.orgs.set_organization(kind, raw, organization).is_ok()
    }

    fn refresh_check(&self, provider: &str, id: &str) -> Result<(), String> {
        self.providers
            .refresh_check(provider, id)
            .map_err(str::to_string)
    }

    fn codex_sessions(&self) -> Vec<Agent> {
        let Some((_, every)) = &self.codex else {
            return Vec::new();
        };
        every.agents_now("codex", crate::acting_ops::now_ms())
    }

    fn codex_session_account(&self, session: &str) -> Result<Option<String>, String> {
        let Some((codex, _)) = &self.codex else {
            return Ok(None);
        };
        let Some(lanes) = codex.store_lanes() else {
            return Ok(None);
        };
        session_account(lanes.data_dir(), session).map_err(|err| err.to_string())
    }

    fn codex_session_org(&self, session: &str) -> Option<String> {
        let (codex, _) = self.codex.as_ref()?;
        codex.session_owner(session)
    }

    fn codex_account_issue(&self, raw: &str) -> Option<String> {
        let (codex, _) = self.codex.as_ref()?;
        let lanes = codex.store_lanes()?;
        lanes.store().account_issue(raw).map(|issue| match issue {
            AccountIssue::Removed => "removed".to_string(),
            AccountIssue::SignedOut => "signed_out".to_string(),
            AccountIssue::Unavailable => "unavailable".to_string(),
        })
    }

    fn codex_move_supported(&self) -> bool {
        self.codex
            .as_ref()
            .and_then(|(codex, _)| codex.store_lanes())
            .is_some_and(|lanes| lanes.supported())
    }

    fn codex_session_busy(&self, session: &str) -> Option<String> {
        self.codex
            .as_ref()
            .and_then(|(codex, _)| codex.move_busy(session))
            .map(str::to_string)
    }

    fn codex_accounts_summary(&self, org: &str, state: &ProviderState) -> Option<Vec<Value>> {
        let (codex, _) = self.codex.as_ref()?;
        let lanes = codex.store_lanes()?;
        Some(lanes.agent_accounts_json(org, &self.home, &self.ids, state))
    }
}

#[cfg(test)]
#[path = "asks_live_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "asks_live_codex_tests.rs"]
mod codex_tests;
