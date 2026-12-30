use super::profile::{
    access_token, account_id_from_profile, is_expired, oauth_account_from_profile, plan_name,
    valid_id,
};
use super::{err, upsert, AccountError, ClaudeAccount, ClaudeAccounts, SwitchWhy, LIVE_SERVICE};
use crate::accounts::Login;
use notchling_events::kinds::accounts::LoginAction;
use notchling_events::kinds::choices::DoneOrFailed;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginSeat {
    Main,
    Lane,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeatLogin {
    Own,
    SignedOut,
    Other { got: String, wanted: String },
    Unknown,
    Moved,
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

fn holds_token(oauth: &Login) -> bool {
    let has = |key: &str| oauth.str(key).is_some_and(|token| !token.is_empty());
    has("accessToken") || has("refreshToken")
}

impl ClaudeAccounts {
    fn email_of(&self, id: &str) -> String {
        self.saved_list()
            .into_iter()
            .find(|a| a.id == id)
            .map_or_else(|| id.to_string(), |a| a.email)
    }

    fn live_login(&self) -> Result<Option<Login>, AccountError> {
        let live = self.env.keys.read_json(LIVE_SERVICE, &self.env.keys.user)?;
        Ok(live.and_then(|l| l.object("claudeAiOauth")))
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

    pub(super) fn keep_signed_in(&self, fresh: &SignedInAs) -> Result<ClaudeAccount, AccountError> {
        let mut slot = Login::default();
        slot.0
            .insert("claudeAiOauth".into(), fresh.login.clone().into_value());
        slot.0.insert("oauthAccount".into(), fresh.info.clone());
        if let Err(e) = self.write_saved(&fresh.id, &slot) {
            self.push_login(&fresh.id, LoginAction::Added, DoneOrFailed::Failed);
            return Err(e);
        }
        self.push_login(&fresh.id, LoginAction::Added, DoneOrFailed::Done);
        Ok(fresh.account())
    }

    pub fn sign_in_again(
        &self,
        id: &str,
        seat: LoginSeat,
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
        self.capture(&mut state, &mut list)?;
        let lane = self.env.lanes.lane_for_account(id);
        let main = match state.active.as_deref() {
            Some(active) => active == id,
            None => seat == LoginSeat::Main,
        };
        if let Some(lane) = &lane {
            self.return_login_verified(lane)?;
        }
        if main && self.live_login()?.as_ref().is_some_and(holds_token) {
            self.live_is_saved(&state)?;
        }
        let account = self.keep_signed_in(&fresh)?;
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

    pub fn seat_login(&self, id: &str, seat: LoginSeat) -> Result<SeatLogin, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let _state = self.lock();
        let lane = self.env.lanes.lane_for_account(id);
        let login = match (seat, &lane) {
            (LoginSeat::Main, _) => self.live_login()?,
            (LoginSeat::Lane, Some(lane)) => self.env.lanes.login(&self.env.keys, lane)?,
            (LoginSeat::Lane, None) => return Ok(SeatLogin::Moved),
        };
        let Some(oauth) = login.filter(|oauth| !is_expired(oauth, self.now())) else {
            return Ok(SeatLogin::SignedOut);
        };
        let Some(access) = access_token(&oauth) else {
            return Ok(SeatLogin::SignedOut);
        };
        let Some(profile) = self.profile(&access) else {
            return Ok(SeatLogin::Unknown);
        };
        let Some(who) = account_id_from_profile(&profile) else {
            return Ok(SeatLogin::Unknown);
        };
        if who != id {
            let info = Login(
                oauth_account_from_profile(&profile)
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            );
            return Ok(SeatLogin::Other {
                got: info.str("emailAddress").unwrap_or("Unknown").to_string(),
                wanted: self.email_of(id),
            });
        }
        let _ = self.keep_proven(id, oauth);
        Ok(SeatLogin::Own)
    }

    fn keep_proven(&self, id: &str, oauth: Login) -> Result<(), AccountError> {
        let Some(mut saved) = self.saved_login(id)? else {
            return Ok(());
        };
        if saved.object("claudeAiOauth").as_ref() != Some(&oauth) {
            saved.0.insert("claudeAiOauth".into(), oauth.into_value());
            self.write_saved(id, &saved)?;
        }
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
