use super::profile::{
    access_token, account_id_from_profile, is_expired, oauth_account_from_profile, plan_name,
    valid_id,
};
use super::{
    err, token_key, upsert, AccountError, ClaudeAccount, ClaudeAccounts, Owner, State, SwitchWhy,
    LIVE_SERVICE,
};
use crate::accounts::http::{HttpRequest, PROFILE_URL};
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
    Other { got: String, wanted: String },
    Refused,
    Unknown,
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sharing {
    pub places: Vec<Option<String>>,
    pub spent: bool,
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

    pub fn main_emptied(&self, id: &str) -> bool {
        self.main_holds(id)
            && self
                .live_login()
                .is_ok_and(|login| !login.as_ref().is_some_and(holds_token))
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
        let mut lane = None;
        let mut main = false;
        match seat {
            LoginSeat::Lane(name) => {
                lane = self.lane_named(id, name);
                if let Some(lane) = &lane {
                    self.may_replace(&mut state, lane)?;
                }
            }
            LoginSeat::Main => {
                self.capture(&mut state, &mut list)?;
                main = state.active.as_deref().is_none_or(|a| a == id);
                if main && self.live_login()?.as_ref().is_some_and(holds_token) {
                    self.live_is_saved(&state)?;
                }
            }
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

    fn may_replace(&self, state: &mut State, lane: &Lane) -> Result<(), AccountError> {
        let login = self.env.lanes.login(&self.env.keys, lane)?;
        let works = login.filter(|oauth| !is_expired(oauth, self.now()));
        let Some(access) = works.as_ref().and_then(access_token) else {
            return Ok(());
        };
        match self.whose_locked(state, &lane.account_id, &access) {
            SeatLogin::Own | SeatLogin::Refused => Ok(()),
            _ => self.return_login_verified(state, lane).map(|_| ()),
        }
    }

    pub fn seat_token(&self, id: &str, seat: &LoginSeat) -> Result<Option<Secret>, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let _state = self.lock();
        let login = match seat {
            LoginSeat::Main => self.live_login()?,
            LoginSeat::Lane(name) => match self.lane_named(id, name) {
                Some(lane) => self.env.lanes.login(&self.env.keys, &lane)?,
                None => None,
            },
        };
        Ok(login
            .filter(|oauth| !is_expired(oauth, self.now()))
            .as_ref()
            .and_then(access_token))
    }

    fn lane_named(&self, id: &str, name: &str) -> Option<Lane> {
        let lane = self.env.lanes.lane_for_account(id)?;
        (lane.name == name).then_some(lane)
    }

    pub fn whose(&self, id: &str, token: &Secret) -> SeatLogin {
        let mut state = self.lock();
        self.whose_locked(&mut state, id, token)
    }

    fn whose_locked(&self, state: &mut State, id: &str, token: &Secret) -> SeatLogin {
        let key = token_key(token);
        let owner = match state.proven.get(&key) {
            Some(owner) => owner.clone(),
            None => {
                let answer = self.env.http.send(&HttpRequest::get(PROFILE_URL, token));
                if matches!(answer.status, 401 | 403) {
                    return SeatLogin::Refused;
                }
                let profile = answer.json_ok().map(Login);
                let Some(owner) = profile.as_ref().and_then(Owner::of) else {
                    return SeatLogin::Unknown;
                };
                state.proven.insert(key, owner.clone());
                owner
            }
        };
        if owner.id == id {
            return SeatLogin::Own;
        }
        SeatLogin::Other {
            got: owner.email,
            wanted: self.email_of(id),
        }
    }

    pub fn login_works(&self, id: &str) -> Result<(), AccountError> {
        let _state = self.lock();
        let mut list = self.saved_list();
        let Some(account) = list.iter_mut().find(|a| a.id == id && a.needs_login) else {
            return Ok(());
        };
        account.needs_login = false;
        self.save_list(&list)
    }

    pub fn sharing(&self, config_dir: Option<&str>) -> Result<Sharing, AccountError> {
        let state = self.lock();
        let Some(refresh) = self.refresh_in(config_dir)? else {
            return Ok(Sharing::default());
        };
        let lanes = self.env.lanes.all().into_iter().map(|lane| Some(lane.path));
        let mut places = Vec::new();
        for place in std::iter::once(None).chain(lanes) {
            let other = place.as_deref() != config_dir;
            if other && self.refresh_in(place.as_deref())?.as_ref() == Some(&refresh) {
                places.push(place);
            }
        }
        let renewed_in = state.renewed_in.get(&token_key(&refresh));
        Ok(Sharing {
            places,
            spent: renewed_in.is_some_and(|place| place.as_deref() != config_dir),
        })
    }

    pub fn renews_in(&self, config_dir: Option<&str>) {
        let mut state = self.lock();
        if let Ok(Some(refresh)) = self.refresh_in(config_dir) {
            let place = config_dir.map(String::from);
            state.renewed_in.entry(token_key(&refresh)).or_insert(place);
        }
    }

    fn refresh_in(&self, config_dir: Option<&str>) -> Result<Option<Secret>, AccountError> {
        let login = match config_dir {
            None => self.live_login()?,
            Some(path) => match self.env.lanes.lane_at_path(path) {
                Some(lane) => self.env.lanes.login(&self.env.keys, &lane)?,
                None => None,
            },
        };
        let refresh = login.as_ref().and_then(|login| login.str("refreshToken"));
        Ok(refresh.filter(|token| !token.is_empty()).map(Secret::new))
    }
}
