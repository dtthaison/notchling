use super::profile::{access_token, account_id_from_profile, is_expired, valid_id};
use super::{err, AccountError, ClaudeAccount, ClaudeAccounts, State, SwitchWhy};
use crate::accounts::Login;
use crate::control::MoveAllPlan;
use crate::lanes::{new_name, service_for, Lane};
use crate::sessions::Agent;
use notchling_events::kinds::accounts::LaneAction;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveAllAccounts {
    pub closed_lane: Option<String>,
    pub switched_to: Option<String>,
    pub errors: Vec<String>,
}

impl ClaudeAccounts {
    pub fn lanes(&self) -> Vec<Lane> {
        self.env.lanes.all()
    }

    fn now_secs(&self) -> u64 {
        u64::try_from(self.now() / 1000).unwrap_or(0)
    }

    pub fn open_lane(&self, id: &str) -> Result<Lane, AccountError> {
        self.open_lane_as(id, false)
    }

    pub fn open_temporary_lane(&self, id: &str) -> Result<Lane, AccountError> {
        self.open_lane_as(id, true)
    }

    fn open_lane_as(&self, id: &str, temporary: bool) -> Result<Lane, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let mut state = self.lock();
        let mut list = self.saved_list();
        let mut lanes = self.env.lanes.all();
        if let Some(lane) = lanes.iter().find(|l| l.account_id == id) {
            crate::lanes::relink(lane, &self.env.lanes.main_dir, self.now_secs());
            return Ok(lane.clone());
        }
        self.capture(&mut state, &mut list)?;
        if state.active.as_deref() == Some(id) {
            return Err(err(
                "That account is the main login. Open Claude Code as usual for it.",
            ));
        }
        let account = find(&list, id)?;
        let oauth = self.login_for_lane(&mut state, &mut list, id)?;
        let profile = self.saved_profile(id)?;
        let names: Vec<String> = lanes.iter().map(|l| l.name.clone()).collect();
        let name = new_name(&account.email, &names);
        let lane = Lane {
            path: self.env.lanes.path_for(&name),
            name,
            account_id: id.to_string(),
            email: account.email.clone(),
            folder: None,
            temporary,
        };
        service_for(&lane.path)?;
        self.env.lanes.prepare(&lane, &profile, self.now_secs())?;
        if let Err(e) = self.env.lanes.set_login(&self.env.keys, &lane, &oauth) {
            let _ = self.env.lanes.remove_folder(&lane, self.now_secs());
            return Err(err(format!(
                "Couldn't write the lane's login to the Keychain: {e}"
            )));
        }
        lanes.push(lane.clone());
        self.env.lanes.save(&lanes)?;
        self.save_list(&list)?;
        self.push_lane(&lane.name, LaneAction::Created, Some(id));
        Ok(lane)
    }

    pub fn sync_lane_login(&self, id: &str) -> Result<bool, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let _state = self.lock();
        match self.env.lanes.lane_for_account(id) {
            Some(lane) => self.return_login(&lane),
            None => Ok(false),
        }
    }

    pub fn switch_lane(&self, name: &str, id: &str) -> Result<Lane, AccountError> {
        self.switch_lane_as(name, id, false)
    }

    pub fn switch_lane_for_limit(&self, name: &str, id: &str) -> Result<Lane, AccountError> {
        self.switch_lane_as(name, id, true)
    }

    pub fn mark_lane_temporary(&self, name: &str, account: &str) -> Result<bool, AccountError> {
        let _state = self.lock();
        let mut lanes = self.env.lanes.all();
        let Some(lane) = lanes
            .iter_mut()
            .find(|l| l.name == name && l.account_id == account && !l.temporary)
        else {
            return Ok(false);
        };
        lane.temporary = true;
        self.env.lanes.save(&lanes)?;
        Ok(true)
    }

    fn switch_lane_as(&self, name: &str, id: &str, automatic: bool) -> Result<Lane, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        let mut state = self.lock();
        let mut list = self.saved_list();
        let mut lanes = self.env.lanes.all();
        let i = lanes
            .iter()
            .position(|l| l.name == name)
            .ok_or_else(|| err(format!("There's no {name} lane.")))?;
        if lanes[i].account_id == id {
            return Ok(lanes[i].clone());
        }
        self.capture(&mut state, &mut list)?;
        if state.active.as_deref() == Some(id) || lanes.iter().any(|l| l.account_id == id) {
            return Err(err(
                "That account is already in use in the main login or another lane.",
            ));
        }
        let account = find(&list, id)?;
        let oauth = self.login_for_lane(&mut state, &mut list, id)?;
        let profile = self.saved_profile(id)?;
        self.return_login_verified(&lanes[i])?;
        self.env
            .lanes
            .set_login(&self.env.keys, &lanes[i], &oauth)
            .map_err(|e| {
                err(format!(
                    "Couldn't write the lane's login to the Keychain: {e}"
                ))
            })?;
        let _ = self.env.lanes.set_profile(&lanes[i], &profile);
        lanes[i].account_id = id.to_string();
        lanes[i].email = account.email;
        lanes[i].temporary = automatic && lanes[i].temporary;
        self.env.lanes.save(&lanes)?;
        self.save_list(&list)?;
        self.push_lane(&lanes[i].name, LaneAction::Switched, Some(id));
        Ok(lanes[i].clone())
    }

    pub fn close_lane(&self, name: &str) -> Result<bool, AccountError> {
        self.close_lane_if(name, |_| true)
    }

    pub fn close_temporary_lane(&self, name: &str) -> Result<bool, AccountError> {
        self.close_lane_if(name, |lane| lane.temporary)
    }

    fn close_lane_if(
        &self,
        name: &str,
        allowed: impl Fn(&Lane) -> bool,
    ) -> Result<bool, AccountError> {
        let _state = self.lock();
        let mut lanes = self.env.lanes.all();
        let Some(i) = lanes.iter().position(|l| l.name == name) else {
            return Ok(false);
        };
        if !allowed(&lanes[i]) {
            return Ok(false);
        }
        self.return_login_verified(&lanes[i])?;
        self.env.lanes.remove_login(&self.env.keys, &lanes[i])?;
        let _ = self.env.lanes.remove_folder(&lanes[i], self.now_secs());
        let gone = lanes.remove(i);
        self.env.lanes.save(&lanes)?;
        self.push_lane(&gone.name, LaneAction::Removed, Some(&gone.account_id));
        Ok(true)
    }

    pub fn move_all_accounts(&self, plan: &MoveAllPlan) -> MoveAllAccounts {
        let mut done = MoveAllAccounts::default();
        if let Some(name) = &plan.close_lane {
            match self.close_lane(name) {
                Ok(true) => done.closed_lane = Some(name.clone()),
                Ok(false) => {}
                Err(e) => done
                    .errors
                    .push(format!("Couldn't close the {name} lane: {e}")),
            }
        }
        if let Some(id) = &plan.switch_main {
            match self.switch_for(id, &SwitchWhy::MOVE_ALL) {
                Ok(_) => done.switched_to = Some(id.clone()),
                Err(e) => done
                    .errors
                    .push(format!("Couldn't switch the main login: {e}")),
            }
        }
        done
    }

    pub fn move_all_plan(
        &self,
        agents: &[Agent],
        target: Option<&str>,
    ) -> Result<MoveAllPlan, AccountError> {
        let active = self.sync()?.active;
        Ok(MoveAllPlan::make(
            agents,
            &self.env.lanes.all(),
            active.as_deref(),
            target,
        ))
    }

    pub(super) fn login_for_lane(
        &self,
        state: &mut State,
        list: &mut [ClaudeAccount],
        id: &str,
    ) -> Result<Login, AccountError> {
        let signed_out = || {
            err("The saved login for that account is signed out. Add the account again in Notchling.")
        };
        self.token_locked(state, list, id)?;
        if list.iter().any(|a| a.id == id && a.needs_login) {
            let _ = self.save_list(list);
            return Err(signed_out());
        }
        self.saved_login(id)?
            .and_then(|s| s.object("claudeAiOauth"))
            .ok_or_else(signed_out)
    }

    pub(super) fn saved_profile(&self, id: &str) -> Result<serde_json::Value, AccountError> {
        self.saved_login(id)?
            .and_then(|s| s.get("oauthAccount").cloned())
            .ok_or_else(|| {
                err("Notchling has no profile saved for that account. Add the account again.")
            })
    }

    pub(super) fn return_login_verified(&self, lane: &Lane) -> Result<bool, AccountError> {
        let (wrote, unreachable) = self.return_login_checked(lane)?;
        self.lane_login_is_saved(lane, unreachable)?;
        Ok(wrote)
    }

    fn lane_login_is_saved(&self, lane: &Lane, unreachable: bool) -> Result<(), AccountError> {
        let Some(oauth) = self.env.lanes.login(&self.env.keys, lane)? else {
            return Ok(());
        };
        if is_expired(&oauth, self.now()) {
            return Ok(());
        }
        let saved = self
            .saved_login(&lane.account_id)?
            .and_then(|s| s.object("claudeAiOauth"));
        if saved.as_ref() == Some(&oauth) {
            return Ok(());
        }
        if unreachable {
            return Err(err(format!(
                "Couldn't check the {} lane's login: no connection. Try again when online.",
                lane.name
            )));
        }
        Err(err(format!(
            "The {} lane's login couldn't be saved (it may be signed in to another account), so the lane was left as it is.",
            lane.name
        )))
    }

    pub(super) fn return_login(&self, lane: &Lane) -> Result<bool, AccountError> {
        Ok(self.return_login_checked(lane)?.0)
    }

    fn return_login_checked(&self, lane: &Lane) -> Result<(bool, bool), AccountError> {
        let Some(oauth) = self.env.lanes.login(&self.env.keys, lane)? else {
            return Ok((false, false));
        };
        let Some(mut saved) = self.saved_login(&lane.account_id)? else {
            return Ok((false, false));
        };
        if is_expired(&oauth, self.now()) {
            if !outlives(&oauth, &saved.object("claudeAiOauth")) {
                return Ok((false, false));
            }
        } else {
            let profile = access_token(&oauth).and_then(|t| self.profile(&t));
            let who = profile.as_ref().and_then(account_id_from_profile);
            if who.as_deref() != Some(lane.account_id.as_str()) {
                return Ok((false, profile.is_none()));
            }
        }
        if saved.object("claudeAiOauth").as_ref() == Some(&oauth) {
            return Ok((false, false));
        }
        saved.0.insert("claudeAiOauth".into(), oauth.into_value());
        self.write_saved(&lane.account_id, &saved)?;
        Ok((true, false))
    }
}

fn outlives(lane: &Login, saved: &Option<Login>) -> bool {
    let expiry = |login: &Login| login.get("expiresAt").and_then(serde_json::Value::as_f64);
    match (expiry(lane), saved.as_ref().and_then(expiry)) {
        (Some(lane), Some(saved)) => lane > saved,
        (Some(_), None) => true,
        _ => false,
    }
}

fn find(list: &[ClaudeAccount], id: &str) -> Result<ClaudeAccount, AccountError> {
    list.iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or_else(|| err("Notchling has no saved login for that account."))
}
