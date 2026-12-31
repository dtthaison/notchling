use super::profile::{
    access_token, account_id_from_profile, is_expired, oauth_account_from_profile, plan_name,
    valid_id,
};
use super::proof::{refresh_token, sharing, Owner, Whose};
use super::{
    err, token_key, upsert, AccountError, ClaudeAccount, ClaudeAccounts, State, SwitchWhy,
    UsageToken,
};
use crate::accounts::{Login, Secret};
use crate::lanes::Lane;
use notchling_events::kinds::accounts::LoginAction;
use notchling_events::kinds::choices::DoneOrFailed;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginSeat {
    Main,
    Lane(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeatLogin {
    Own,
    SignedOut,
    Other { got: String, wanted: String },
    Unknown,
    Moved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatState {
    Works,
    Expired,
    Refused,
    Others,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInError {
    OtherAccount { got: String, wanted: String },
    Failed(String),
}

impl From<AccountError> for SignInError {
    fn from(e: AccountError) -> SignInError {
        SignInError::Failed(e.0)
    }
}

pub(super) struct SignedInAs {
    id: String,
    login: Login,
    info: Value,
}

impl SignedInAs {
    fn account(&self) -> ClaudeAccount {
        let info = Login(self.info.as_object().cloned().unwrap_or_default());
        ClaudeAccount {
            id: self.id.clone(),
            email: info.str("emailAddress").unwrap_or("Unknown").to_string(),
            plan: plan_name(&info, &self.login),
            needs_login: false,
            organization: None,
        }
    }
}

impl ClaudeAccounts {
    fn email_of(&self, id: &str) -> String {
        self.saved_list()
            .into_iter()
            .find(|a| a.id == id)
            .map_or_else(|| id.to_string(), |a| a.email)
    }

    pub(super) fn signed_in_as(&self, oauth: &Login) -> Result<SignedInAs, AccountError> {
        let unreadable = || err("Signed in, but couldn't read the account's profile. Try again.");
        let access = access_token(oauth).ok_or_else(unreadable)?;
        let profile = self.profile(&access).ok_or_else(unreadable)?;
        let id = account_id_from_profile(&profile)
            .filter(|id| valid_id(id))
            .ok_or_else(unreadable)?;
        let mut login = oauth.clone();
        let org = profile.object("organization").unwrap_or_default();
        if let Some(kind) = org.str("organization_type") {
            login.0.insert(
                "subscriptionType".into(),
                json!(kind.replace("claude_", "")),
            );
        }
        if let Some(tier) = org.str("rate_limit_tier") {
            login.0.insert("rateLimitTier".into(), json!(tier));
        }
        let info = oauth_account_from_profile(&profile);
        Ok(SignedInAs { id, login, info })
    }

    pub(super) fn keep_signed_in(
        &self,
        state: &mut State,
        fresh: &SignedInAs,
    ) -> Result<ClaudeAccount, AccountError> {
        let mut slot = Login::default();
        slot.0
            .insert("claudeAiOauth".into(), fresh.login.clone().into_value());
        slot.0.insert("oauthAccount".into(), fresh.info.clone());
        if let Err(e) = self.write_saved(&fresh.id, &slot) {
            self.push_login(&fresh.id, LoginAction::Added, DoneOrFailed::Failed);
            return Err(e);
        }
        self.push_login(&fresh.id, LoginAction::Added, DoneOrFailed::Done);
        self.tidy_aside(&fresh.id, &fresh.login);
        let account = fresh.account();
        if let Some(token) = access_token(&fresh.login) {
            let owner = Owner {
                id: account.id.clone(),
                email: account.email.clone(),
            };
            state.proven.insert(token_key(&token), owner);
        }
        Ok(account)
    }

    pub fn sign_in_again(
        &self,
        id: &str,
        seat: &LoginSeat,
        oauth: &Login,
    ) -> Result<ClaudeAccount, SignInError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id.").into());
        }
        let fresh = self.signed_in_as(oauth)?;
        if fresh.id != id {
            return Err(SignInError::OtherAccount {
                got: fresh.account().email,
                wanted: self.email_of(id),
            });
        }
        let mut state = self.lock();
        let mut list = self.saved_list();
        let captured = self.capture(&mut state, &mut list);
        if *seat == LoginSeat::Main {
            captured?;
        }
        let lane = match seat {
            LoginSeat::Lane(name) => self.lane_named(id, name),
            LoginSeat::Main => None,
        };
        let main = *seat == LoginSeat::Main && state.active.as_deref().is_none_or(|a| a == id);
        if let Some(lane) = &lane {
            self.return_login_verified(&mut state, lane)?;
        }
        if main {
            self.live_is_saved(&mut state)?;
        }
        let account = self.keep_signed_in(&mut state, &fresh)?;
        if let Some(lane) = &lane {
            self.env
                .lanes
                .set_login(&self.env.keys, lane, &fresh.login)
                .map_err(|e| {
                    err(format!(
                        "Couldn't write the lane's login to the Keychain: {e}"
                    ))
                })?;
            let _ = self.env.lanes.set_profile(lane, &fresh.info);
        }
        if main {
            self.activate(id)?;
            state.active = Some(id.to_string());
            self.note_active(&mut state, &SwitchWhy::OTHER);
        }
        upsert(&mut list, account.clone());
        self.save_list(&list)?;
        Ok(account)
    }

    pub fn seat_login(&self, id: &str, seat: &LoginSeat) -> Result<SeatLogin, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let mut state = self.lock();
        let Some(login) = self.login_in(id, seat)? else {
            return Ok(SeatLogin::Moved);
        };
        let Some(oauth) = login.filter(|oauth| !is_expired(oauth, self.now())) else {
            return Ok(SeatLogin::SignedOut);
        };
        let Some(access) = access_token(&oauth) else {
            return Ok(SeatLogin::SignedOut);
        };
        let whose = self.whose_locked(&mut state, id, &access);
        if whose == SeatLogin::Own {
            let _ = self.keep_proven(&mut state, id, &oauth);
        }
        Ok(whose)
    }

    fn login_in(&self, id: &str, seat: &LoginSeat) -> Result<Option<Option<Login>>, AccountError> {
        let name = match seat {
            LoginSeat::Main => return Ok(Some(self.live_login()?)),
            LoginSeat::Lane(name) => name,
        };
        match self.lane_named(id, name) {
            Some(lane) => Ok(Some(self.env.lanes.login(&self.env.keys, &lane)?)),
            None => Ok(None),
        }
    }

    fn lane_named(&self, id: &str, name: &str) -> Option<Lane> {
        let lane = self.env.lanes.lane_for_account(id)?;
        (lane.name == name).then_some(lane)
    }

    pub fn seat_token(
        &self,
        id: &str,
        seat: &LoginSeat,
    ) -> Result<Option<UsageToken>, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let _state = self.lock();
        let login = self.login_in(id, seat)?.flatten();
        let secret = login
            .filter(|oauth| !is_expired(oauth, self.now()))
            .as_ref()
            .and_then(access_token);
        Ok(secret.map(UsageToken::in_seat))
    }

    pub fn whose(&self, id: &str, token: &Secret) -> SeatLogin {
        let mut state = self.lock();
        self.whose_locked(&mut state, id, token)
    }

    pub fn whose_saved(&self, id: &str, token: &Secret) -> SeatLogin {
        let mut state = self.lock();
        let whose = self.whose_locked(&mut state, id, token);
        if matches!(whose, SeatLogin::Other { .. }) {
            let mut list = self.saved_list();
            let entry = list.iter_mut().find(|a| a.id == id && !a.needs_login);
            if let Some(entry) = entry {
                entry.needs_login = true;
                let _ = self.save_list(&list);
            }
        }
        whose
    }

    fn whose_locked(&self, state: &mut State, id: &str, token: &Secret) -> SeatLogin {
        match self.whose_token(state, token).0 {
            Whose::Proven(owner) if owner.id == id => SeatLogin::Own,
            Whose::Proven(owner) => SeatLogin::Other {
                got: owner.email,
                wanted: self.email_of(id),
            },
            Whose::Dead | Whose::NotKnown => SeatLogin::Unknown,
        }
    }

    pub fn token_answered(&self, token: &Secret, taken: bool) {
        let mut state = self.lock();
        let key = token_key(token);
        if taken {
            state.refused.remove(&key);
        } else {
            state.refused.insert(key);
        }
    }

    pub fn seat_state(
        &self,
        id: &str,
        seat: &LoginSeat,
    ) -> Result<Option<SeatState>, AccountError> {
        let state = self.lock();
        let Some(login) = self.login_in(id, seat)? else {
            return Ok(None);
        };
        let Some(oauth) = login.filter(|oauth| !is_expired(oauth, self.now())) else {
            return Ok(Some(SeatState::Expired));
        };
        let Some(access) = access_token(&oauth) else {
            return Ok(Some(SeatState::Expired));
        };
        Ok(Some(if state.refused.contains(&token_key(&access)) {
            SeatState::Refused
        } else if self.is_others(&state, id, &oauth) {
            SeatState::Others
        } else {
            SeatState::Works
        }))
    }

    pub fn refuse_seat(&self, id: &str, seat: &LoginSeat) -> Result<(), AccountError> {
        let mut state = self.lock();
        let login = self.login_in(id, seat)?.flatten();
        if let Some(access) = login.as_ref().and_then(access_token) {
            state.refused.insert(token_key(&access));
        }
        Ok(())
    }

    pub fn refused_somewhere(&self, id: &str) -> Result<bool, AccountError> {
        let state = self.lock();
        if state.refused.is_empty() {
            return Ok(false);
        }
        let refused = |login: &Login| {
            access_token(login).is_some_and(|token| state.refused.contains(&token_key(&token)))
        };
        let places = self.places(&state, Some(id))?;
        Ok(places.iter().any(|(_, login)| refused(login)))
    }

    pub fn login_shared(&self, config_dir: Option<&str>) -> Result<bool, AccountError> {
        let state = self.lock();
        let login = match config_dir {
            None => self.live_login()?,
            Some(path) => match self.env.lanes.all().iter().find(|l| l.path == path) {
                Some(lane) => self.env.lanes.login(&self.env.keys, lane)?,
                None => None,
            },
        };
        let Some(login) = login.filter(|login| refresh_token(login).is_some()) else {
            return Ok(false);
        };
        Ok(sharing(&self.places(&state, None)?, &login) > 1)
    }

    fn keep_proven(&self, state: &mut State, id: &str, oauth: &Login) -> Result<(), AccountError> {
        if self.saved_login(id)?.is_none() {
            return Ok(());
        }
        let whose = self.whose_login(state, oauth).0;
        self.keep(state, id, oauth, &whose, None)?;
        let mut list = self.saved_list();
        let mut marked = false;
        for account in list.iter_mut().filter(|a| a.id == id && a.needs_login) {
            account.needs_login = false;
            marked = true;
        }
        if marked {
            self.save_list(&list)?;
        }
        Ok(())
    }
}
