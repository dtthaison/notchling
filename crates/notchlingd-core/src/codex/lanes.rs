use super::away::Away;
use super::owner::KeptFolders;
use super::row_accounts::{unavailable_account, PinnedRows};
use super::{row_id, ID_PREFIX};
use crate::limits_ops::LimitsOps;
use crate::reads_ops::mask_email;
use notchling_engine::accounts::codex::store::lane::{
    complete_pending_start, mark_pending_start_failed, now_stamp, pending_blocks_session,
    read_record, real_sessions, record_pending_start, session_account, AccountIssue, LaneEnded,
    LaneError, LaneLease, LaneRecord, LaneStart, PendingStart, StartBlock,
};
use notchling_engine::accounts::codex::CodexStore;
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::quota::Detected;
use notchling_engine::delegate::quota_switch::Report;
use notchling_engine::organizations::{Kind, Organizations};
use notchling_engine::providers::{AccountProvider, LimitsNote, ProviderId, ProviderState};
use notchling_engine::tools::codex::list::find_rollout;
use notchling_engine::tools::codex::turn_lane::{
    LaneIssue, StartAccount, TurnAccount, TurnLanes, TurnLease,
};
use notchling_engine::transcript::util::now_secs;
use notchling_locale::chat;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
pub type CodexAccountLookup = Arc<dyn Fn(&str) -> PinnedRows + Send + Sync>;
pub type CodexAccountsLookup = Arc<dyn Fn() -> PinnedRows + Send + Sync>;

pub(super) fn rollout_of(
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
    session: &str,
) -> Option<PathBuf> {
    find_rollout(shared_sessions, session)
        .or_else(|| rollout_in(shared_sessions, lane_homes, session))
}

pub(super) fn rollout_in(
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
    session: &str,
) -> Option<PathBuf> {
    if lane_homes.is_empty() {
        return None;
    }
    let mut lanes = lane_homes.iter().filter_map(|home| real_sessions(home));
    lanes
        .find_map(|sessions| find_rollout(&sessions, session))
        .or_else(|| find_rollout(shared_sessions, session))
}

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
        LaneIssue::RecordFull => chat::codex_move_record_full(),
        LaneIssue::RecordFailed => chat::codex_start_record_failed(),
        LaneIssue::Unrecorded => chat::codex_start_unrecorded(),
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
    accounts_changed: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    pub(super) folders: KeptFolders,
    pub(super) away: Arc<Away>,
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
            accounts_changed: OnceLock::new(),
            folders: KeptFolders::default(),
            away: Arc::default(),
        }
    }

    pub fn set_accounts_changed(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.accounts_changed.set(changed);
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

    pub(super) fn now(&self) -> f64 {
        (self.clock)()
    }

    pub(super) fn account_entry(
        &self,
        state: &ProviderState,
        raw_id: &str,
    ) -> Option<(String, String)> {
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

    fn pinned_rows(&self, record: &LaneRecord) -> PinnedRows {
        let mut rows = PinnedRows {
            revision: record.revision,
            accounts: HashMap::new(),
        };
        if !record.sessions.is_empty() {
            let state = self.store.state();
            rows.accounts = record
                .sessions
                .iter()
                .filter_map(|entry| {
                    let pair = self.account_entry(&state, &entry.account)?;
                    Some((row_id(&entry.session), pair))
                })
                .collect();
        }
        for broken in &record.broken {
            let row = row_id(&broken.readable.session);
            rows.accounts.insert(row, unavailable_account());
        }
        rows
    }

    pub fn session_pinned(&self, row: &str) -> PinnedRows {
        let Some(session) = row.strip_prefix(ID_PREFIX) else {
            return PinnedRows::default();
        };
        let mut record = read_record(&self.data_dir);
        record.sessions.retain(|entry| entry.session == session);
        record
            .broken
            .retain(|broken| broken.readable.session == session);
        self.pinned_rows(&record)
    }

    pub fn session_account_entry(&self, row: &str) -> Option<(String, String)> {
        self.session_pinned(row).accounts.remove(row)
    }

    pub fn session_account_lookup(self: &Arc<Self>) -> CodexAccountLookup {
        let lanes = self.clone();
        Arc::new(move |row| lanes.session_pinned(row))
    }

    pub fn session_accounts_map(&self) -> PinnedRows {
        self.pinned_rows(&read_record(&self.data_dir))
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
    away: Arc<Away>,
}

impl StoreLease {
    fn leave(&self) {
        if !self.shared_sessions {
            self.away.turn_ended(&self.home);
        }
    }
}

impl Drop for StoreLease {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            let _ = self.store.end_turn(lease);
            self.leave();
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
        let ended = self.store.end_turn(lease);
        self.leave();
        matches!(
            ended,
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

impl StoreLanes {
    fn begin_account_turn(&self, account_id: &str, slug: &str) -> Result<TurnAccount, LaneIssue> {
        match self.store.begin_turn(account_id, slug) {
            Ok(LaneStart::Shared { .. }) => Ok(TurnAccount::Active),
            Ok(LaneStart::Fallback { .. }) => Err(LaneIssue::Unsupported),
            Ok(LaneStart::Private(lease)) => {
                let home = lease.home().to_path_buf();
                let shared_sessions = lease.shared_sessions();
                if !shared_sessions {
                    self.away.turn_began(&home);
                }
                Ok(TurnAccount::Private(Box::new(StoreLease {
                    store: self.store.clone(),
                    limits: self.limits.clone(),
                    clock: self.clock.clone(),
                    account_id: account_id.to_owned(),
                    home,
                    shared_sessions,
                    lease: Some(lease),
                    away: self.away.clone(),
                })))
            }
            Err(LaneError::Busy) => Err(LaneIssue::Busy),
            Err(LaneError::StoreBusy) => Err(LaneIssue::StoreBusy),
            Err(LaneError::Unsupported) => Err(LaneIssue::Unsupported),
            Err(LaneError::Files) => Err(match self.store.classify_file_error(account_id) {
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
}

impl TurnLanes for StoreLanes {
    fn acquire(&self, session: &str) -> Result<TurnAccount, LaneIssue> {
        let Some(account_id) =
            session_account(&self.data_dir, session).map_err(|err| match err {
                LaneError::StoreBusy => LaneIssue::StoreBusy,
                _ => LaneIssue::Unavailable,
            })?
        else {
            let block = self.with_places(|places| pending_blocks_session(places, session));
            return match block {
                Ok(StartBlock::Free) => Ok(TurnAccount::Default),
                Ok(StartBlock::Starting) | Err(LaneError::StoreBusy) => Err(LaneIssue::StoreBusy),
                Ok(StartBlock::Unrecorded) | Err(_) => Err(LaneIssue::Unrecorded),
            };
        };
        let slug = self
            .ids
            .id(ProviderId::CODEX, &account_id)
            .ok_or(LaneIssue::Unavailable)?;
        self.begin_account_turn(&account_id, &slug)
    }

    fn acquire_start(&self, account: &StartAccount) -> Result<TurnAccount, LaneIssue> {
        if !self.supported() {
            return Err(LaneIssue::Unsupported);
        }
        self.begin_account_turn(&account.account_id, &account.slug)
    }

    fn begin_pending_start(
        &self,
        account: &StartAccount,
        lane_home: Option<&Path>,
        shared_sessions: bool,
    ) -> Result<(), LaneIssue> {
        let (started_secs, started_nanos) = now_stamp();
        let entry = PendingStart {
            id: account.pending_id.clone(),
            account: account.account_id.clone(),
            organization: account.organization.clone(),
            folder: account.folder.clone(),
            lane_home: lane_home
                .filter(|_| !shared_sessions)
                .map(|path| path.to_string_lossy().into_owned()),
            started_secs,
            started_nanos,
            session: None,
        };
        self.away.starting(&account.pending_id);
        record_pending_start(&self.data_dir, entry).map_err(|err| {
            self.away.settled(&account.pending_id);
            match err {
                LaneError::StoreBusy => LaneIssue::StoreBusy,
                _ => LaneIssue::RecordFailed,
            }
        })
    }

    fn record_start(&self, session: &str, account: &StartAccount) -> Result<(), LaneIssue> {
        complete_pending_start(
            &self.data_dir,
            &self.store.shared_sessions_dir(),
            &self.store.lane_homes(),
            &account.pending_id,
            session,
            &account.account_id,
            account.organization.as_deref(),
        )
        .map(|_| {
            self.away.settled(&account.pending_id);
            self.away_changed();
        })
        .map_err(|err| match err {
            LaneError::Full => LaneIssue::RecordFull,
            LaneError::StoreBusy => LaneIssue::StoreBusy,
            _ => LaneIssue::RecordFailed,
        })
    }

    fn mark_pending_failed(&self, account: &StartAccount, session: Option<&str>) {
        let _ = mark_pending_start_failed(&self.data_dir, &account.pending_id, session);
        self.away.settled(&account.pending_id);
    }

    fn clear_pending_start(&self, pending_id: &str) {
        self.settle_starts(Some(pending_id));
        self.away.settled(pending_id);
    }

    fn note_unpinned(&self, session: &str) {
        self.away.unpinned(session);
    }

    fn history_put_off(&self, _session: &str) {
        self.put_off();
    }

    fn notify_started(&self) {
        if let Some(changed) = self.accounts_changed.get() {
            changed();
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
