use super::lanes::{rollout_of, StoreLanes};
use super::row_accounts::unavailable_account;
use super::{row_id, CodexOps};
use notchling_engine::accounts::codex::store::lane::{
    read_record, session_record, LaneRecord, Recorded, SessionLane,
};
use notchling_engine::organizations::{Organizations, View};
use notchling_engine::providers::{AccountProvider, ProviderState};
use notchling_engine::transcript::codex::meta;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const MISSING_KEPT_SECS: f64 = 600.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerRefusal {
    Unknown,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Owners<'a> {
    pub session: Option<&'a str>,
    pub target: Option<&'a str>,
    pub following_active: bool,
    pub account_gone: bool,
}

impl Owners<'_> {
    pub fn check(&self) -> Result<(), OwnerRefusal> {
        if self.following_active && self.account_gone && self.session.is_none() {
            return Ok(());
        }
        match self.session.zip(self.target) {
            None => Err(OwnerRefusal::Unknown),
            Some((session, target)) if session != target => Err(OwnerRefusal::Other),
            Some(_) => Ok(()),
        }
    }
}

struct FolderOwner {
    organization: String,
    assigned: bool,
}

fn folder_owner(
    view: &View,
    home: &Path,
    folder: impl FnOnce() -> Option<String>,
) -> Option<FolderOwner> {
    if view.is_closed() {
        return None;
    }
    let found = view.folder_here(Path::new(&folder()?), home);
    Some(FolderOwner {
        assigned: found.folder.is_some(),
        organization: found.organization,
    })
}

fn session_organization(
    view: &View,
    home: &Path,
    present: Option<String>,
    recorded: Option<&str>,
    folder: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let there = |organization: &&str| view.is_closed() || view.knows(organization);
    present
        .or_else(|| recorded.filter(there).map(str::to_owned))
        .or_else(|| {
            folder_owner(view, home, folder)
                .filter(|owner| owner.assigned)
                .map(|owner| owner.organization)
        })
}

fn folder_in(rollout: &Path) -> Option<String> {
    meta(&rollout.to_string_lossy()).map(|told| told.cwd)
}

struct KeptFolder {
    folder: Option<String>,
    looked: f64,
}

#[derive(Default)]
pub(super) struct KeptFolders {
    folders: Mutex<HashMap<String, KeptFolder>>,
    #[cfg(test)]
    looks: std::sync::atomic::AtomicUsize,
}

impl KeptFolders {
    fn folders(&self) -> MutexGuard<'_, HashMap<String, KeptFolder>> {
        self.folders.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn only(&self, record: &LaneRecord) {
        let lanes = record.sessions.iter();
        let recorded: HashSet<&str> = lanes
            .chain(record.broken.iter().map(|broken| &broken.readable))
            .map(|entry| entry.session.as_str())
            .collect();
        self.folders()
            .retain(|session, _| recorded.contains(session.as_str()));
    }

    fn of(
        &self,
        session: &str,
        now: f64,
        look: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<String> {
        if let Some(kept) = self.folders().get(session) {
            if kept.folder.is_some() || (now - kept.looked).abs() < MISSING_KEPT_SECS {
                return kept.folder.clone();
            }
        }
        #[cfg(test)]
        self.looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let folder = look().and_then(|rollout| folder_in(&rollout));
        let kept = KeptFolder {
            folder: folder.clone(),
            looked: now,
        };
        self.folders().insert(session.to_owned(), kept);
        folder
    }
}

impl StoreLanes {
    #[cfg(test)]
    pub(super) fn folder_looks(&self) -> usize {
        self.folders.looks.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn view(&self, home: &Path) -> View {
        Organizations::new(self.data_dir()).with_home(home).view()
    }

    pub(super) fn owner_of_session(
        &self,
        home: &Path,
        state: &ProviderState,
        recorded: Option<&SessionLane>,
        rollout: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<String> {
        let folder = || folder_in(&rollout()?);
        let view = self.view(home);
        if let Some(entry) = recorded {
            let present = self.account_org(&entry.account, home);
            let kept = entry.organization.as_deref();
            return session_organization(&view, home, present, kept, folder);
        }
        let is_saved = |raw: &&str| state.accounts.iter().any(|a| a.id == *raw);
        match state.active_id.as_deref().filter(is_saved) {
            Some(raw) => self.account_org(raw, home),
            None => folder_owner(&view, home, folder).map(|owner| owner.organization),
        }
    }

    pub fn sessions_json(&self, home: &Path) -> Value {
        let record = read_record(self.data_dir());
        let mut sessions = Map::new();
        self.folders.only(&record);
        if record.sessions.is_empty() && record.broken.is_empty() {
            return Value::Object(sessions);
        }
        let state = self.store().state();
        let view = self.view(home);
        let mut present: HashMap<&str, Option<String>> = HashMap::new();
        let read = record.sessions.iter().map(|entry| {
            let account = self.account_entry(&state, &entry.account);
            (entry, account)
        });
        let broken = record.broken.iter().map(|broken| &broken.readable);
        let broken = broken
            .filter(|entry| !entry.session.is_empty())
            .map(|entry| (entry, Some(unavailable_account())));
        for (entry, account) in read.chain(broken) {
            let Some((id, label)) = account else {
                continue;
            };
            let own = present
                .entry(entry.account.as_str())
                .or_insert_with(|| self.account_org(&entry.account, home))
                .clone();
            let organization =
                session_organization(&view, home, own, entry.organization.as_deref(), || {
                    self.folders.of(&entry.session, self.now(), || {
                        rollout_of(
                            &self.store().shared_sessions_dir(),
                            &self.store().lane_homes(),
                            &entry.session,
                        )
                    })
                });
            let mut told = json!({"account": {"id": id, "label": label}});
            if let Some(organization) = organization {
                told["organization"] = json!(organization);
            }
            sessions.insert(row_id(&entry.session), told);
        }
        Value::Object(sessions)
    }

    pub(super) fn check_folder_account(
        &self,
        home: &Path,
        folder: &str,
        target_org: Option<&str>,
        following_active: bool,
    ) -> Result<(), OwnerRefusal> {
        let view = self.view(home);
        if view.is_closed() {
            return Err(OwnerRefusal::Unknown);
        }
        let Some(target) = target_org else {
            return Err(OwnerRefusal::Unknown);
        };
        let assigned = folder_owner(&view, home, || Some(folder.to_string()))
            .filter(|owner| owner.assigned)
            .map(|owner| owner.organization);
        match assigned.as_deref() {
            Some(folder_org) => Owners {
                session: Some(folder_org),
                target: Some(target),
                following_active,
                account_gone: false,
            }
            .check(),
            None => Ok(()),
        }
    }

    pub(super) fn accounts_in(&self, organization: &str, home: &Path) -> HashSet<String> {
        let state = self.store().state();
        state
            .accounts
            .iter()
            .filter(|account| self.account_org(&account.id, home).as_deref() == Some(organization))
            .filter_map(|account| self.account_entry(&state, &account.id))
            .map(|(id, _)| id)
            .collect()
    }
}

impl CodexOps {
    pub fn accounts_in(&self, organization: &str) -> HashSet<String> {
        self.store_lanes
            .get()
            .map(|lanes| lanes.accounts_in(organization, &self.setup.home))
            .unwrap_or_default()
    }

    pub fn session_owner(&self, session: &str) -> Option<String> {
        let lanes = self.store_lanes.get()?;
        let recorded = match session_record(lanes.data_dir(), session).ok()? {
            Recorded::Lane(entry) | Recorded::Broken(entry) => Some(entry),
            Recorded::Nothing | Recorded::Damaged => None,
        };
        let state = lanes.store().state();
        lanes.owner_of_session(&self.setup.home, &state, recorded.as_ref(), || {
            rollout_of(&self.sessions_dir(), &lanes.store().lane_homes(), session)
        })
    }
}
