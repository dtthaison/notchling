mod config;
mod events;
mod lanes_side;
pub mod profile;
mod proof;
pub mod signin;
mod signin_again;
mod swap;
mod tokens;

pub use crate::providers::SwitchWhy;
pub use lanes_side::MoveAllAccounts;
pub use signin_again::{LoginSeat, SeatLogin, SeatState, SignInError};
pub use swap::{lane_heir, LaneMove, LaneSwap, Switched};
pub use tokens::{Renewal, UsageToken};

use crate::accounts::http::{HttpClient, HttpRequest, PROFILE_URL};
use crate::accounts::json_splice::set_top_level;
use crate::accounts::keychain::Keys;
use crate::accounts::{Login, Secret};
use crate::cost::account_log::AccountSwitches;
use crate::docfile::DocFile;
use crate::lanes::LaneStore;
use crate::sessions::fresh::ProcessOf;
use notchling_events::kinds::accounts::{AccountCause, LoginAction};
use notchling_events::kinds::choices::DoneOrFailed;
use notchling_events::Emit;
use profile::{
    access_token, account_id_from_config, account_id_from_profile, oauth_account_from_profile,
    plan_name, valid_id,
};
use proof::{holds_token, Owner, Whose};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use serde_json::json;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub const LIVE_SERVICE: &str = "Claude Code-credentials";
pub const SAVED_SERVICE: &str = "Notchling Accounts";
pub const LIST_DOC: &str = "daemon/accounts";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeAccount {
    pub id: String,
    pub email: String,
    pub plan: String,
    #[serde(rename = "needsLogin", default)]
    pub needs_login: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub accounts: Vec<ClaudeAccount>,
    pub active: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountError(pub String);

impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) fn err(message: impl Into<String>) -> AccountError {
    AccountError(message.into())
}

impl From<crate::accounts::keychain::KeychainError> for AccountError {
    fn from(e: crate::accounts::keychain::KeychainError) -> Self {
        AccountError(e.to_string())
    }
}

impl From<crate::lanes::LaneError> for AccountError {
    fn from(e: crate::lanes::LaneError) -> Self {
        AccountError(e.to_string())
    }
}

pub struct ClaudeEnv {
    pub keys: Keys,
    pub undo_keys: Keys,
    pub http: Arc<dyn HttpClient>,
    pub now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub list_file: PathBuf,
    pub lanes: LaneStore,
    pub events: Arc<dyn Emit>,
    pub history: Arc<dyn AccountSwitches>,
}

type TokenKey = [u8; 32];

fn token_key(token: &Secret) -> TokenKey {
    Sha256::digest(token.expose().as_bytes()).into()
}

#[derive(Default)]
struct State {
    active: Option<String>,
    logged: Option<String>,
    known: HashMap<TokenKey, String>,
    proven: HashMap<TokenKey, Owner>,
    refused: HashSet<TokenKey>,
}

pub struct ClaudeAccounts {
    env: ClaudeEnv,
    state: Mutex<State>,
    seen: Mutex<Option<String>>,
    process: OnceLock<ProcessOf>,
}

struct Op<'a> {
    state: MutexGuard<'a, State>,
    seen: &'a Mutex<Option<String>>,
}

impl std::ops::Deref for Op<'_> {
    type Target = State;
    fn deref(&self) -> &State {
        &self.state
    }
}

impl std::ops::DerefMut for Op<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

impl Drop for Op<'_> {
    fn drop(&mut self) {
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = self.state.active.clone();
    }
}

impl ClaudeAccounts {
    pub fn new(env: ClaudeEnv) -> ClaudeAccounts {
        ClaudeAccounts {
            env,
            state: Mutex::new(State::default()),
            seen: Mutex::new(None),
            process: OnceLock::new(),
        }
    }

    pub fn env(&self) -> &ClaudeEnv {
        &self.env
    }

    fn lock(&self) -> Op<'_> {
        Op {
            state: self.state.lock().unwrap_or_else(|e| e.into_inner()),
            seen: &self.seen,
        }
    }

    fn now(&self) -> i64 {
        (self.env.now_ms)()
    }

    fn note_active(&self, state: &mut State, why: &SwitchWhy) {
        let Some(active) = state.active.clone() else {
            return;
        };
        if state.logged.is_none() {
            match self.env.history.recorded() {
                Some(mut entries) => state.logged = entries.pop().map(|entry| entry.id),
                None if why.cause == AccountCause::Other => return,
                None => {}
            }
        }
        if state.logged.as_deref() == Some(active.as_str()) {
            return;
        }
        self.push_switch(state.logged.as_deref(), &active, why);
        state.logged = Some(active);
    }

    fn list_doc(&self) -> DocFile {
        DocFile::new(&self.env.data_dir, LIST_DOC, self.env.list_file.clone())
    }

    pub fn saved_list(&self) -> Vec<ClaudeAccount> {
        self.list_doc()
            .read()
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save_list(&self, list: &[ClaudeAccount]) -> Result<(), AccountError> {
        self.list_doc()
            .update(
                |old| serde_json::from_str::<Vec<ClaudeAccount>>(old).is_ok(),
                |stored| {
                    let current: Vec<ClaudeAccount> = stored
                        .as_deref()
                        .and_then(|text| serde_json::from_str(text).ok())
                        .unwrap_or_default();
                    let mut next = list.to_vec();
                    for account in &mut next {
                        if let Some(old) = current.iter().find(|a| a.id == account.id) {
                            account.organization = old.organization.clone();
                        }
                    }
                    serde_json::to_string(&next)
                        .map(Some)
                        .map_err(|e| e.to_string())
                },
            )
            .map(|_| ())
            .map_err(|e| err(format!("Couldn't save the accounts list: {e}")))
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            accounts: self.saved_list(),
            active: self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        }
    }

    pub fn sync(&self) -> Result<Snapshot, AccountError> {
        let mut state = self.lock();
        let mut list = self.saved_list();
        self.capture(&mut state, &mut list)?;
        self.save_list(&list)?;
        Ok(Snapshot {
            accounts: list,
            active: state.active.clone(),
        })
    }

    pub fn switch_to(&self, id: &str) -> Result<Snapshot, AccountError> {
        self.switch_for(id, &SwitchWhy::USER)
    }

    pub fn switch_for(&self, id: &str, why: &SwitchWhy) -> Result<Snapshot, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let mut state = self.lock();
        let mut list = self.saved_list();
        self.capture(&mut state, &mut list)?;
        self.switch_captured(&mut state, list, id, why)
    }

    pub fn add(&self, oauth: &Login) -> Result<ClaudeAccount, AccountError> {
        let fresh = self.signed_in_as(oauth)?;
        let mut state = self.lock();
        let mut list = self.saved_list();
        let account = self.keep_signed_in(&mut state, &fresh)?;
        upsert(&mut list, account.clone());
        self.save_list(&list)?;
        Ok(account)
    }

    pub fn remove(&self, id: &str) -> Result<Snapshot, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let state = self.lock();
        if let Some(lane) = self.env.lanes.lane_for_account(id) {
            return Err(err(format!(
                "{} is in use in the {} lane. Close that lane first.",
                lane.email, lane.name
            )));
        }
        let gone = self.drop_aside(id);
        if let Err(e) = gone.and_then(|()| self.env.keys.delete(SAVED_SERVICE, id)) {
            self.push_login(id, LoginAction::Removed, DoneOrFailed::Failed);
            return Err(e.into());
        }
        self.push_login(id, LoginAction::Removed, DoneOrFailed::Done);
        let mut list = self.saved_list();
        list.retain(|a| a.id != id);
        self.save_list(&list)?;
        let _ = crate::organizations::Organizations::new(&self.env.data_dir)
            .forget(crate::organizations::Kind::Claude, id);
        Ok(Snapshot {
            accounts: list,
            active: state.active.clone(),
        })
    }

    fn capture(
        &self,
        state: &mut State,
        list: &mut Vec<ClaudeAccount>,
    ) -> Result<(), AccountError> {
        let Some((oauth, access)) = self
            .live_login()?
            .and_then(|oauth| access_token(&oauth).map(|access| (oauth, access)))
        else {
            state.active = None;
            return Ok(());
        };
        let config = config::oauth_account(&self.env.config_file);
        let key = token_key(&access);
        let (whose, profile) = self.whose_login(state, &oauth);
        let id = match &whose {
            Whose::Proven(owner) => Some(owner.id.clone()),
            _ => config
                .as_ref()
                .and_then(account_id_from_config)
                .or_else(|| state.known.get(&key).cloned()),
        };
        let Some(id) = id.filter(|id| valid_id(id)) else {
            return Ok(());
        };
        state.known.insert(key, id.clone());
        state.active = Some(id.clone());
        self.note_active(state, &SwitchWhy::OTHER);
        let info = match profile {
            Some(profile) => Some(oauth_account_from_profile(&profile)),
            None => config
                .filter(|c| account_id_from_config(c).as_deref() == Some(id.as_str()))
                .map(Login::into_value),
        };
        let info = match self.saved_slot(&id)? {
            Some(slot) => info.or_else(|| slot.get("oauthAccount").cloned()),
            None => info.or_else(|| self.info_of(state, &id, &oauth, &access)),
        };
        self.keep(state, &id, &oauth, &whose, info.clone())?;
        let Some(Value::Object(info)) = info else {
            return Ok(());
        };
        let info = Login(info);
        let works = whose.is(&id) && !self.is_dead(state, &oauth);
        let marked = list.iter().any(|a| a.id == id && a.needs_login);
        upsert(
            list,
            ClaudeAccount {
                id,
                email: info.str("emailAddress").unwrap_or("Unknown").to_string(),
                plan: plan_name(&info, &oauth),
                needs_login: marked && !works,
                organization: None,
            },
        );
        Ok(())
    }

    fn info_of(&self, state: &State, id: &str, oauth: &Login, access: &Secret) -> Option<Value> {
        if self.is_dead(state, oauth) {
            return None;
        }
        let profile = self.profile(access)?;
        let own = account_id_from_profile(&profile).as_deref() == Some(id);
        own.then(|| oauth_account_from_profile(&profile))
    }

    fn live_is_saved(&self, state: &mut State) -> Result<(), AccountError> {
        let Some(oauth) = self.live_login()?.filter(holds_token) else {
            return Ok(());
        };
        if let Some(active) = state.active.clone() {
            let whose = self.whose_login(state, &oauth).0;
            if self.keep(state, &active, &oauth, &whose, None)?.is_safe() {
                return Ok(());
            }
        }
        Err(err(
            "Claude Code's current login couldn't be saved (Notchling can't tell which account it is), so the account wasn't changed. Run claude once so it names the account, then try again.",
        ))
    }

    fn activate(&self, id: &str) -> Result<(), AccountError> {
        let saved = self.saved_login(id)?;
        self.activate_login(id, saved.and_then(|s| s.object("claudeAiOauth")))
    }

    fn activate_login(&self, id: &str, oauth: Option<Login>) -> Result<(), AccountError> {
        let saved = self.saved_login(id)?;
        let (Some(oauth), Some(account)) = (
            oauth,
            saved.as_ref().and_then(|s| s.get("oauthAccount").cloned()),
        ) else {
            return Err(err(
                "No saved login for this account. Sign in to it once with claude auth login.",
            ));
        };
        config::spliced(&self.env.config_file, &account).map_err(err)?;
        let user = self.env.keys.user.clone();
        let old = self.env.keys.read_text(LIVE_SERVICE, &user)?;
        let value = oauth.into_value();
        let new = old
            .as_ref()
            .and_then(|t| set_top_level(t.expose(), "claudeAiOauth", &value).ok())
            .or_else(|| set_top_level("{}", "claudeAiOauth", &value).ok())
            .ok_or_else(|| err("Couldn't update Claude Code's login."))?;
        if let Err(e) = self.env.keys.write(LIVE_SERVICE, &user, &new) {
            self.undo_live(&user, old.as_ref());
            return Err(err(format!(
                "Couldn't update Claude Code's login in the Keychain: {e}"
            )));
        }
        if let Err(why) = config::set_account(&self.env.config_file, &account) {
            self.undo_live(&user, old.as_ref());
            return Err(err(why));
        }
        Ok(())
    }

    fn undo_live(&self, user: &str, old: Option<&Secret>) {
        let _ = match old {
            Some(old) => self.env.undo_keys.write(LIVE_SERVICE, user, old.expose()),
            None => self.env.undo_keys.delete(LIVE_SERVICE, user).map(|_| ()),
        };
    }

    fn saved_login(&self, id: &str) -> Result<Option<Login>, AccountError> {
        Ok(self.env.keys.read_json(SAVED_SERVICE, id)?)
    }

    fn write_saved(&self, id: &str, value: &Login) -> Result<(), AccountError> {
        let text = serde_json::to_string(&value.0).map_err(|e| err(e.to_string()))?;
        self.env
            .keys
            .write(SAVED_SERVICE, id, &text)
            .map_err(|e| err(format!("Couldn't save the login in the Keychain: {e}")))
    }

    fn profile(&self, token: &Secret) -> Option<Login> {
        self.env
            .http
            .send(&HttpRequest::get(PROFILE_URL, token))
            .json_ok()
            .map(Login)
    }

    fn live_login(&self) -> Result<Option<Login>, AccountError> {
        let live = self.env.keys.read_json(LIVE_SERVICE, &self.env.keys.user)?;
        Ok(live.and_then(|l| l.object("claudeAiOauth")))
    }

    fn config_account(&self) -> Option<String> {
        config::oauth_account(&self.env.config_file)
            .as_ref()
            .and_then(account_id_from_config)
    }
}

pub fn account_value(account: &ClaudeAccount) -> serde_json::Value {
    serde_json::to_value(account).unwrap_or_default()
}

fn upsert(list: &mut Vec<ClaudeAccount>, account: ClaudeAccount) {
    match list.iter_mut().find(|a| a.id == account.id) {
        Some(slot) => {
            let organization = slot.organization.take();
            *slot = account;
            if slot.organization.is_none() {
                slot.organization = organization;
            }
        }
        None => list.push(account),
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_lanes;
#[cfg(test)]
mod tests_log;
#[cfg(test)]
mod tests_owner;
#[cfg(test)]
mod tests_preserve;
#[cfg(test)]
mod tests_safe;
#[cfg(test)]
mod tests_signin_again;
#[cfg(test)]
mod tests_support;
#[cfg(test)]
mod tests_swap;
