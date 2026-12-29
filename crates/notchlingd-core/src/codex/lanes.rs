use crate::limits_ops::LimitsOps;
use crate::reads_ops::mask_email;
use notchling_engine::accounts::codex::store::lane::{
    read_record, session_account, AccountIssue, LaneEnded, LaneError, LaneLease, LaneStart,
};
use notchling_engine::accounts::codex::CodexStore;
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::quota::Detected;
use notchling_engine::delegate::quota_switch::Report;
use notchling_engine::organizations::{Kind, Organizations};
use notchling_engine::providers::{AccountProvider, LimitsNote, ProviderId, ProviderState};
use notchling_engine::tools::codex::turn_lane::{LaneIssue, TurnAccount, TurnLanes, TurnLease};
use notchling_engine::transcript::util::now_secs;
use notchling_locale::chat;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
pub type CodexAccountLookup = Arc<dyn Fn(&str) -> Option<(String, String)> + Send + Sync>;
pub type CodexAccountsLookup = Arc<dyn Fn() -> HashMap<String, (String, String)> + Send + Sync>;

pub fn issue_message(issue: LaneIssue) -> String {
    match issue {
        LaneIssue::Busy => chat::codex_account_busy(),
        LaneIssue::StoreBusy => chat::codex_account_unavailable(),
        LaneIssue::OpenElsewhere => chat::codex_open_elsewhere(),
        LaneIssue::SignedOut => chat::codex_account_signed_out(),
        LaneIssue::Removed => chat::codex_account_removed(),
        LaneIssue::Unsupported => chat::codex_account_unsupported(),
        LaneIssue::Unavailable => chat::codex_account_unavailable(),
        LaneIssue::HistoryConflict => chat::codex_history_conflict(),
    }
    .to_string()
}

pub fn masked_label(email: &str, opaque: Option<&str>) -> String {
    let masked = mask_email(email);
    if !masked.is_empty() {
        return masked;
    }
    opaque.unwrap_or("account").to_string()
}

pub struct StoreLanes {
    store: Arc<CodexStore>,
    data_dir: PathBuf,
    ids: AccountIds,
    limits: Weak<LimitsOps>,
    clock: Clock,
    links_supported: bool,
}

impl StoreLanes {
    pub fn new(store: Arc<CodexStore>, data_dir: PathBuf, limits: &Arc<LimitsOps>) -> Self {
        Self::with_clock(store, data_dir, limits, Arc::new(now_secs))
    }

    pub fn with_clock(
        store: Arc<CodexStore>,
        data_dir: PathBuf,
        limits: &Arc<LimitsOps>,
        clock: Clock,
    ) -> Self {
        let ids = AccountIds::in_dir(&data_dir.join("daemon"));
        Self {
            store,
            data_dir,
            ids,
            limits: Arc::downgrade(limits),
            clock,
            links_supported: cfg!(unix),
        }
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn with_links_supported(mut self, supported: bool) -> Self {
        self.links_supported = supported;
        self
    }

    pub fn supported(&self) -> bool {
        self.links_supported && self.store.procs_read_env()
    }

    pub fn store(&self) -> &Arc<CodexStore> {
        &self.store
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn ids(&self) -> &AccountIds {
        &self.ids
    }

    pub fn account_label(&self, raw_id: &str) -> String {
        let opaque = self.ids.id(ProviderId::CODEX, raw_id);
        let state = self.store.state();
        let email = state
            .accounts
            .iter()
            .find(|a| a.id == raw_id)
            .map(|a| a.email.as_str())
            .unwrap_or("");
        masked_label(email, opaque.as_deref())
    }

    pub fn account_org(&self, raw_id: &str, home: &Path) -> Option<String> {
        let orgs = Organizations::new(&self.data_dir).with_home(home);
        let view = orgs.view();
        if view.is_closed() {
            return None;
        }
        let wanted = Kind::Codex.normal(raw_id);
        let field = orgs
            .listing(Kind::Codex)
            .and_then(|list| list.into_iter().find(|(k, _)| *k == wanted).map(|(_, f)| f))
            .or_else(|| self.store.saved_organization(raw_id))?;
        let resolved = view.resolve(Kind::Codex, raw_id, field.as_deref());
        resolved.known.then_some(resolved.id)
    }

    fn account_entry(&self, state: &ProviderState, raw_id: &str) -> Option<(String, String)> {
        let opaque = self.ids.id(ProviderId::CODEX, raw_id)?;
        let email = state
            .accounts
            .iter()
            .find(|a| a.id == raw_id)
            .map(|a| a.email.as_str())
            .unwrap_or("");
        Some((opaque.clone(), masked_label(email, Some(&opaque))))
    }

    fn signed_in_cached(&self, raw_id: &str) -> Option<bool> {
        match self.store.limits_note(raw_id) {
            Some(LimitsNote::SignedOut) => Some(false),
            Some(_) => None,
            None => self.store.usage_report(raw_id).map(|_| true),
        }
    }

    pub fn session_account_entry(&self, row: &str) -> Option<(String, String)> {
        let session = row.strip_prefix("codex:")?;
        let raw_id = session_account(&self.data_dir, session).ok().flatten()?;
        let state = self.store.state();
        self.account_entry(&state, &raw_id)
    }

    pub fn session_account_lookup(self: &Arc<Self>) -> CodexAccountLookup {
        let lanes = self.clone();
        Arc::new(move |session| lanes.session_account_entry(session))
    }

    pub fn session_accounts_map(&self) -> HashMap<String, (String, String)> {
        let entries = read_record(&self.data_dir).sessions;
        if entries.is_empty() {
            return HashMap::new();
        }
        let state = self.store.state();
        entries
            .into_iter()
            .filter_map(|entry| {
                let pair = self.account_entry(&state, &entry.account)?;
                Some((format!("codex:{}", entry.session), pair))
            })
            .collect()
    }

    pub fn session_accounts_lookup(self: &Arc<Self>) -> CodexAccountsLookup {
        let lanes = self.clone();
        Arc::new(move || lanes.session_accounts_map())
    }

    fn session_counts(&self) -> HashMap<String, usize> {
        let mut counts = HashMap::new();
        for entry in read_record(&self.data_dir).sessions {
            *counts.entry(entry.account).or_insert(0) += 1;
        }
        counts
    }

    fn limit_report(
        &self,
        raw_id: &str,
        now: f64,
        hits: &[notchling_engine::limits::delegate_quota::Entry],
    ) -> Option<Value> {
        let mut report = self
            .store
            .usage_report(raw_id)
            .as_ref()
            .map(crate::limits_sources::report_of);
        notchling_engine::limits::delegate_quota::show_hits(
            &mut report,
            hits,
            raw_id,
            Tool::Codex,
            now,
        );
        report.and_then(|r| serde_json::to_value(r).ok())
    }

    fn display_hits(&self) -> (f64, Vec<notchling_engine::limits::delegate_quota::Entry>) {
        self.limits.upgrade().map_or_else(
            || ((self.clock)(), Vec::new()),
            |limits| limits.display_hits(Tool::Codex),
        )
    }

    pub fn accounts_json(&self, home: &Path) -> Vec<Value> {
        let state = self.store.state();
        let counts = self.session_counts();
        let (now, hits) = self.display_hits();
        state
            .accounts
            .iter()
            .map(|account| {
                let opaque = self.ids.id(ProviderId::CODEX, &account.id);
                let label = masked_label(&account.email, opaque.as_deref());
                let organization = self.account_org(&account.id, home);
                let signed_in = self.signed_in_cached(&account.id);
                let limits = self.limit_report(&account.id, now, &hits);
                json!({
                    "id": account.id,
                    "opaqueId": opaque,
                    "label": label,
                    "organization": organization,
                    "active": state.active_id.as_deref() == Some(account.id.as_str()),
                    "signedIn": signed_in,
                    "limits": limits,
                    "sessions": counts.get(&account.id).copied().unwrap_or(0),
                })
            })
            .collect()
    }

    pub fn agent_accounts_json(
        &self,
        org: &str,
        home: &Path,
        ids: &AccountIds,
        state: &ProviderState,
    ) -> Vec<Value> {
        let counts = self.session_counts();
        let (now, hits) = self.display_hits();
        state
            .accounts
            .iter()
            .filter(|account| self.account_org(&account.id, home).as_deref() == Some(org))
            .filter_map(|account| {
                let opaque = ids.id(ProviderId::CODEX, &account.id)?;
                let label = masked_label(&account.email, Some(&opaque));
                let signed_in = self.signed_in_cached(&account.id);
                let limits = self.limit_report(&account.id, now, &hits);
                Some(json!({
                    "id": opaque,
                    "label": label,
                    "organization": org,
                    "active": state.active_id.as_deref() == Some(account.id.as_str()),
                    "signedIn": signed_in,
                    "limits": limits,
                    "sessions": counts.get(&account.id).copied().unwrap_or(0),
                }))
            })
            .collect()
    }
}

struct StoreLease {
    store: Arc<CodexStore>,
    limits: Weak<LimitsOps>,
    clock: Clock,
    account_id: String,
    home: PathBuf,
    shared_sessions: bool,
    lease: Option<LaneLease>,
}

impl Drop for StoreLease {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            let _ = self.store.end_turn(lease);
        }
    }
}

impl TurnLease for StoreLease {
    fn home(&self) -> &Path {
        &self.home
    }

    fn account_id(&self) -> &str {
        &self.account_id
    }

    fn shared_sessions(&self) -> bool {
        self.shared_sessions
    }

    fn note_child(&self, pid: u32) {
        if let Some(lease) = &self.lease {
            let _ = self.store.note_lane_child_auto(lease, pid);
        }
    }

    fn end(mut self: Box<Self>) -> bool {
        let Some(lease) = self.lease.take() else {
            return false;
        };
        matches!(
            self.store.end_turn(lease),
            Ok(LaneEnded::Cleaned { .. } | LaneEnded::StillInUse { .. })
        )
    }

    fn record_limit(&self, model: Option<&str>, hit: Detected) {
        let Some(limits) = self.limits.upgrade() else {
            return;
        };
        limits.record_hit(
            Tool::Codex,
            Report {
                account: self.account_id.clone(),
                model: model.map(String::from),
                hit,
            },
            (self.clock)(),
        );
    }
}

impl TurnLanes for StoreLanes {
    fn acquire(&self, session: &str) -> Result<TurnAccount, LaneIssue> {
        let Some(account_id) =
            session_account(&self.data_dir, session).map_err(|err| match err {
                LaneError::StoreBusy => LaneIssue::StoreBusy,
                _ => LaneIssue::Unavailable,
            })?
        else {
            return Ok(TurnAccount::Default);
        };
        let slug = self
            .ids
            .id(ProviderId::CODEX, &account_id)
            .ok_or(LaneIssue::Unavailable)?;
        match self.store.begin_turn(&account_id, &slug) {
            Ok(LaneStart::Shared { .. }) => Ok(TurnAccount::Active),
            Ok(LaneStart::Fallback { .. }) => Err(LaneIssue::Unsupported),
            Ok(LaneStart::Private(lease)) => {
                let home = lease.home().to_path_buf();
                let shared_sessions = lease.shared_sessions();
                Ok(TurnAccount::Private(Box::new(StoreLease {
                    store: self.store.clone(),
                    limits: self.limits.clone(),
                    clock: self.clock.clone(),
                    account_id,
                    home,
                    shared_sessions,
                    lease: Some(lease),
                })))
            }
            Err(LaneError::Busy) => Err(LaneIssue::Busy),
            Err(LaneError::StoreBusy) => Err(LaneIssue::StoreBusy),
            Err(LaneError::Unsupported) => Err(LaneIssue::Unsupported),
            Err(LaneError::Files) => Err(match self.store.classify_file_error(&account_id) {
                AccountIssue::Removed => LaneIssue::Removed,
                AccountIssue::SignedOut => LaneIssue::SignedOut,
                AccountIssue::Unavailable => LaneIssue::Unavailable,
            }),
            Err(
                LaneError::Lock
                | LaneError::Unsaved
                | LaneError::Full
                | LaneError::Unavailable
                | LaneError::InvalidInput,
            ) => Err(LaneIssue::Unavailable),
        }
    }

    fn extra_homes(&self) -> Vec<PathBuf> {
        self.store.seat_homes()
    }

    fn lane_homes(&self) -> Vec<PathBuf> {
        self.store.lane_homes()
    }

    fn issue_message(&self, issue: LaneIssue) -> String {
        issue_message(issue)
    }

    fn conflict_message(&self) -> String {
        chat::codex_history_conflict().to_string()
    }

    fn pending_message(&self) -> String {
        chat::codex_history_pending().to_string()
    }

    fn unchanged_message(&self) -> String {
        chat::codex_history_unchanged().to_string()
    }
}
