use super::profile::{access_token, account_id_from_profile, is_expired, valid_id};
use super::tokens::Renewal;
use super::{
    token_key, AccountError, ClaudeAccount, ClaudeAccounts, State, TokenKey, SAVED_SERVICE,
};
use crate::accounts::http::{HttpRequest, PROFILE_URL};
use crate::accounts::keychain::KeychainError;
use crate::accounts::{Login, Secret};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub id: String,
    pub email: String,
}

impl Owner {
    fn of(profile: &Login) -> Option<Owner> {
        let account = profile.object("account").unwrap_or_default();
        Some(Owner {
            id: account_id_from_profile(profile).filter(|id| valid_id(id))?,
            email: account.str("email").unwrap_or("Unknown").to_string(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    Proven(Owner),
    Dead,
    NotKnown,
}

impl Whose {
    pub(super) fn is(&self, id: &str) -> bool {
        matches!(self, Whose::Proven(owner) if owner.id == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kept {
    Wrote,
    Same,
    Older,
    Aside,
    Others,
    NoSlot,
    NotKnown,
}

impl Kept {
    pub(super) fn is_safe(self) -> bool {
        matches!(self, Kept::Wrote | Kept::Same | Kept::Older | Kept::Aside)
    }
}

pub(super) enum Lives {
    InAPlace,
    Nowhere,
    NotKnown,
}

pub(super) fn holds_token(oauth: &Login) -> bool {
    let has = |key: &str| oauth.str(key).is_some_and(|token| !token.is_empty());
    has("accessToken") || has("refreshToken")
}

pub(super) fn refresh_token(oauth: &Login) -> Option<&str> {
    oauth.str("refreshToken").filter(|token| !token.is_empty())
}

pub(super) fn sharing(places: &[(Option<String>, Login)], oauth: &Login) -> usize {
    let refresh = refresh_token(oauth);
    let same = |login: &Login| refresh.is_some() && refresh_token(login) == refresh;
    places.iter().filter(|(_, login)| same(login)).count()
}

fn outlives(login: &Login, other: &Login) -> bool {
    let expiry = |login: &Login| login.get("expiresAt").and_then(Value::as_f64);
    match (expiry(login), expiry(other)) {
        (Some(login), Some(other)) => login > other,
        (Some(_), None) => true,
        _ => false,
    }
}

fn aside(id: &str) -> String {
    format!("{id}:aside")
}

impl ClaudeAccounts {
    pub(super) fn whose_token(&self, state: &mut State, token: &Secret) -> (Whose, Option<Login>) {
        let key = token_key(token);
        if let Some(owner) = state.proven.get(&key) {
            return (Whose::Proven(owner.clone()), None);
        }
        let answer = self.env.http.send(&HttpRequest::get(PROFILE_URL, token));
        let status = answer.status;
        let profile = answer.json_ok().map(Login);
        if let Some(owner) = profile.as_ref().and_then(Owner::of) {
            state.proven.insert(key, owner.clone());
            return (Whose::Proven(owner), profile);
        }
        if status == 401 {
            state.refused.insert(key);
        }
        match status {
            401 | 403 => (Whose::Dead, None),
            _ => (Whose::NotKnown, None),
        }
    }

    pub(super) fn whose_login(&self, state: &mut State, oauth: &Login) -> (Whose, Option<Login>) {
        let Some(access) = access_token(oauth) else {
            return (Whose::Dead, None);
        };
        if self.is_dead(state, oauth) && !state.proven.contains_key(&token_key(&access)) {
            return (Whose::Dead, None);
        }
        self.whose_token(state, &access)
    }

    pub(super) fn is_dead(&self, state: &State, oauth: &Login) -> bool {
        let refused = |key: TokenKey| state.refused.contains(&key);
        is_expired(oauth, self.now())
            || access_token(oauth).is_none_or(|token| refused(token_key(&token)))
    }

    pub(super) fn is_others(&self, state: &State, id: &str, oauth: &Login) -> bool {
        access_token(oauth)
            .and_then(|token| state.proven.get(&token_key(&token)))
            .is_some_and(|owner| owner.id != id)
    }

    pub(super) fn saved_slot(&self, id: &str) -> Result<Option<Login>, AccountError> {
        match self.env.keys.read_json(SAVED_SERVICE, id) {
            Err(KeychainError::Damaged) => Ok(None),
            read => Ok(read?),
        }
    }

    pub(super) fn keep(
        &self,
        state: &State,
        id: &str,
        oauth: &Login,
        whose: &Whose,
        info: Option<Value>,
    ) -> Result<Kept, AccountError> {
        if matches!(whose, Whose::Proven(owner) if owner.id != id) {
            return Ok(Kept::Others);
        }
        let slot = self.saved_slot(id)?;
        let saved = slot.as_ref().and_then(|s| s.object("claudeAiOauth"));
        let same = saved.as_ref() == Some(oauth);
        if let Some(saved) = saved.filter(|_| !same) {
            match whose {
                Whose::Proven(_) if !self.saved_is_better(state, id, &saved, oauth) => {}
                Whose::NotKnown => return Ok(Kept::NotKnown),
                Whose::Dead if outlives(oauth, &saved) => {
                    if self.saved_for_another(id, oauth)? {
                        return Ok(Kept::Same);
                    }
                    self.set_aside(id, oauth)?;
                    return Ok(Kept::Aside);
                }
                _ => return Ok(Kept::Older),
            }
        }
        let mut next = slot.clone().unwrap_or_default();
        next.0
            .insert("claudeAiOauth".into(), oauth.clone().into_value());
        if let Some(info) = info {
            next.0.insert("oauthAccount".into(), info);
        }
        if next.object("oauthAccount").is_none() {
            return Ok(Kept::NoSlot);
        }
        if slot.as_ref() != Some(&next) {
            self.write_saved(id, &next)?;
        }
        if same {
            return Ok(Kept::Same);
        }
        self.tidy_aside(id, oauth);
        Ok(Kept::Wrote)
    }

    pub(super) fn saved_is_better(
        &self,
        state: &State,
        id: &str,
        saved: &Login,
        oauth: &Login,
    ) -> bool {
        if self.is_others(state, id, saved) {
            return false;
        }
        match (self.is_dead(state, saved), self.is_dead(state, oauth)) {
            (true, false) => false,
            (false, true) => true,
            _ => oauth.get("expiresAt").is_some() && outlives(saved, oauth),
        }
    }

    pub(super) fn best_login(
        &self,
        state: &State,
        id: &str,
        held: Option<Login>,
    ) -> Result<Option<Login>, AccountError> {
        let saved = self
            .saved_login(id)?
            .and_then(|s| s.object("claudeAiOauth"));
        let own = |held: &Login| holds_token(held) && !self.is_others(state, id, held);
        let Some(held) = held.filter(own) else {
            return Ok(saved);
        };
        let better = |saved: &Login| self.saved_is_better(state, id, saved, &held);
        Ok(saved.filter(better).or(Some(held)))
    }

    fn saved_for_another(&self, id: &str, oauth: &Login) -> Result<bool, AccountError> {
        if self.read_aside(id)?.as_ref() == Some(oauth) {
            return Ok(false);
        }
        let mut saved = Vec::new();
        for account in self.saved_list().into_iter().filter(|a| a.id != id) {
            let slot = self.saved_slot(&account.id)?;
            if let Some(login) = slot.and_then(|s| s.object("claudeAiOauth")) {
                saved.push((Some(account.id), login));
            }
        }
        Ok(sharing(&saved, oauth) > 0)
    }

    fn set_aside(&self, id: &str, oauth: &Login) -> Result<(), AccountError> {
        let name = aside(id);
        if self.read_aside(id)?.as_ref() == Some(oauth) {
            return Ok(());
        }
        let mut slot = Login::default();
        slot.0
            .insert("claudeAiOauth".into(), oauth.clone().into_value());
        self.write_saved(&name, &slot)
    }

    fn read_aside(&self, id: &str) -> Result<Option<Login>, AccountError> {
        let slot = self.saved_slot(&aside(id))?;
        Ok(slot.and_then(|s| s.object("claudeAiOauth")))
    }

    pub(super) fn drop_aside(&self, id: &str) -> Result<(), KeychainError> {
        self.env.keys.delete(SAVED_SERVICE, &aside(id)).map(|_| ())
    }

    pub(super) fn tidy_aside(&self, id: &str, saved: &Login) {
        let old = |login: Login| !outlives(&login, saved);
        if self.read_aside(id).ok().flatten().is_some_and(old) {
            let _ = self.drop_aside(id);
        }
    }

    pub(super) fn places(
        &self,
        state: &State,
        of: Option<&str>,
    ) -> Result<Vec<(Option<String>, Login)>, AccountError> {
        let asked = |holder: Option<&str>| of.is_none() || holder == of;
        let mut found = Vec::new();
        if asked(state.active.as_deref()) {
            if let Some(login) = self.live_login()? {
                found.push((state.active.clone(), login));
            }
        }
        for lane in self.env.lanes.all() {
            if !asked(Some(&lane.account_id)) {
                continue;
            }
            if let Some(login) = self.env.lanes.login(&self.env.keys, &lane)? {
                found.push((Some(lane.account_id), login));
            }
        }
        Ok(found)
    }

    pub(super) fn in_a_place(&self, state: &State, oauth: &Login) -> Result<bool, AccountError> {
        Ok(sharing(&self.places(state, None)?, oauth) > 0)
    }

    pub(super) fn lives(
        &self,
        state: &mut State,
        id: &str,
        oauth: &Login,
    ) -> Result<Lives, AccountError> {
        if self.live_somewhere(state, id) {
            return Ok(Lives::InAPlace);
        }
        let places = self.places(state, None)?;
        if sharing(&places, oauth) > 0 {
            return Ok(Lives::InAPlace);
        }
        let mut sure = true;
        for (holder, login) in places {
            if let Some(holder) = holder {
                let saved = self.saved_slot(&holder)?;
                if saved.and_then(|s| s.object("claudeAiOauth")).as_ref() == Some(&login) {
                    continue;
                }
            }
            match self.whose_login(state, &login).0 {
                whose if whose.is(id) => return Ok(Lives::InAPlace),
                Whose::NotKnown => sure = false,
                _ => {}
            }
        }
        Ok(if sure {
            Lives::Nowhere
        } else {
            Lives::NotKnown
        })
    }

    pub(super) fn renew_aside(
        &self,
        state: &mut State,
        list: &mut [ClaudeAccount],
        id: &str,
        saved: &Login,
    ) -> Result<Option<Renewal>, AccountError> {
        let Some(mut oauth) = self.read_aside(id)? else {
            return Ok(None);
        };
        if !outlives(&oauth, saved) {
            let _ = self.drop_aside(id);
            return Ok(None);
        }
        if self.is_dead(state, &oauth) {
            match self.lives(state, id, &oauth)? {
                Lives::Nowhere => {}
                Lives::InAPlace => return Ok(Some(Renewal::Live)),
                Lives::NotKnown => return Ok(Some(Renewal::Failed)),
            }
            oauth = match self.renewed(oauth) {
                Ok(fresh) => fresh,
                Err(Renewal::Refused) => {
                    let _ = self.drop_aside(id);
                    return Ok(None);
                }
                Err(renewal) => return Ok(Some(renewal)),
            };
            self.set_aside(id, &oauth)?;
        }
        let whose = self.whose_login(state, &oauth).0;
        let owner = match &whose {
            Whose::Proven(owner) => owner.id.clone(),
            Whose::Dead => {
                let _ = self.drop_aside(id);
                return Ok(None);
            }
            Whose::NotKnown => return Ok(Some(Renewal::Failed)),
        };
        if self.keep(state, &owner, &oauth, &whose, None)?.is_safe() {
            let _ = self.drop_aside(id);
            for account in list.iter_mut().filter(|a| a.id == owner) {
                account.needs_login = false;
            }
        }
        Ok((owner == id).then_some(Renewal::Renewed))
    }
}
