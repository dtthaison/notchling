use super::profile::{
    access_token, account_id_from_config, account_id_from_profile, is_expired, valid_id,
};
use super::{
    config, err, token_key, AccountError, ClaudeAccount, ClaudeAccounts, Owner, State, SwitchWhy,
};
use crate::accounts::Login;
use crate::control::MoveAllPlan;
use crate::lanes::{new_name, service_for, take_turn, Lane, LaneError, Leaving, Turn, TURN_WAIT};
use crate::sessions::fresh::{by_pid, ProcessOf};
use crate::sessions::Agent;
use crate::words::accounts as words;
use notchling_events::kinds::accounts::LaneAction;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveAllAccounts {
    pub closed_lane: Option<String>,
    pub switched_to: Option<String>,
    pub errors: Vec<String>,
    pub lane_stays: bool,
    pub held: Option<String>,
    pub not_switched: Option<String>,
    pub folder: Option<Lane>,
}

impl ClaudeAccounts {
    pub fn lanes(&self) -> Vec<Lane> {
        self.env.lanes.all()
    }

    fn now_secs(&self) -> u64 {
        u64::try_from(self.now() / 1000).unwrap_or(0)
    }

    pub fn tell_processes_by(&self, process: ProcessOf) {
        let _ = self.process.set(process);
    }

    fn process(&self) -> ProcessOf {
        self.process.get().copied().unwrap_or(by_pid)
    }

    fn leaving<'a>(&self, moving: &'a [String], went_on: &'a [String]) -> Leaving<'a> {
        Leaving {
            moving,
            went_on,
            terminals_stay: true,
            process: self.process(),
            now_secs: self.now_secs(),
        }
    }

    pub fn moves_turn(&self) -> Result<Turn, AccountError> {
        take_turn(&self.env.lanes.lanes_file, TURN_WAIT)
            .ok_or_else(|| err(words::sessions_moving()))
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
        let state = self.lock();
        match self.env.lanes.lane_for_account(id) {
            Some(lane) => self.return_login(&state, &lane),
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
        self.return_login_verified(&state, &lanes[i])?;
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
        let turn = self.moves_turn()?;
        let state = self.lock();
        let starts =
            |lane: &Lane| lane.name == name && allowed(lane) && turn.claimed_in(&lane.path);
        if self.env.lanes.all().iter().any(starts) {
            return Err(err(words::sessions_moving()));
        }
        let leaving = Leaving {
            terminals_stay: false,
            ..self.leaving(&[], &[])
        };
        let Some(lane) = self.give_up_lane(&state, name, &leaving, allowed)? else {
            return Ok(false);
        };
        match self.env.lanes.remove_folder_after(&lane, &leaving) {
            Ok(()) => Ok(true),
            Err(e) => Err(folder_stays(&lane, &e)),
        }
    }

    fn give_up_lane(
        &self,
        state: &State,
        name: &str,
        leaving: &Leaving,
        allowed: impl Fn(&Lane) -> bool,
    ) -> Result<Option<Lane>, LaneError> {
        let mut lanes = self.env.lanes.all();
        let Some(i) = lanes.iter().position(|l| l.name == name) else {
            return Ok(None);
        };
        if !allowed(&lanes[i]) {
            return Ok(None);
        }
        self.env.lanes.jobs_to_keep(&lanes[i], leaving)?;
        self.return_login_verified(state, &lanes[i])
            .map_err(|e| LaneError::Login(e.0))?;
        self.env.lanes.keep_records(&lanes[i], leaving)?;
        self.env.lanes.jobs_to_keep(&lanes[i], leaving)?;
        self.env.lanes.remove_login(&self.env.keys, &lanes[i])?;
        let gone = lanes.remove(i);
        self.env.lanes.save(&lanes)?;
        self.push_lane(&gone.name, LaneAction::Removed, Some(&gone.account_id));
        Ok(Some(gone))
    }

    pub fn clear_lane_folder(
        &self,
        lane: &Lane,
        moving: &[String],
        went_on: &[String],
    ) -> Result<(), AccountError> {
        let _state = self.lock();
        if self.env.lanes.lane_at_path(&lane.path).is_some() {
            return Ok(());
        }
        let running: Vec<String> = self
            .env
            .lanes
            .jobs(lane, self.process())
            .map_err(|e| folder_stays(lane, &e))?
            .iter()
            .filter(|job| job.live && !went_on.contains(&job.id))
            .map(|job| job.name().to_string())
            .collect();
        if !running.is_empty() {
            let held = LaneError::Held {
                lane: lane.name.clone(),
                names: running.join(", "),
            };
            return Err(folder_stays(lane, &held));
        }
        self.env
            .lanes
            .remove_folder_after(lane, &self.leaving(moving, went_on))
            .map_err(|e| folder_stays(lane, &e))
    }

    pub fn move_all_accounts(&self, plan: &MoveAllPlan) -> MoveAllAccounts {
        let mut done = MoveAllAccounts::default();
        if let Some(name) = &plan.close_lane {
            let given_up = {
                let state = self.lock();
                self.give_up_lane(&state, name, &self.leaving(&plan.job_ids(), &[]), |_| true)
            };
            match given_up {
                Ok(Some(lane)) => {
                    done.closed_lane = Some(name.clone());
                    done.folder = Some(lane);
                }
                Ok(None) => {}
                Err(e) => {
                    done.errors
                        .push(format!("Couldn't close the {name} lane: {e}"));
                    done.held = matches!(e, LaneError::Held { .. }).then(|| e.to_string());
                    done.lane_stays = true;
                    return done;
                }
            }
        }
        if let Some(id) = &plan.switch_main {
            match self.switch_for(id, &SwitchWhy::MOVE_ALL) {
                Ok(_) => done.switched_to = Some(id.clone()),
                Err(e) => {
                    done.errors
                        .push(format!("Couldn't switch the main login: {e}"));
                    done.not_switched = Some(e.0);
                }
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
        let lanes = self.env.lanes.all();
        let plan = MoveAllPlan::make(agents, &lanes, active.as_deref(), target);
        let left = plan
            .left_behind(agents, &lanes, &self.env.lanes.main_dir, &self.process())
            .map_err(|e| err(e.to_string()))?;
        match &plan.close_lane {
            Some(lane) if !left.is_empty() => {
                Err(err(words::move_all_held(lane, &left.join(", "))))
            }
            _ => Ok(plan),
        }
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

    pub(super) fn return_login_verified(
        &self,
        state: &State,
        lane: &Lane,
    ) -> Result<bool, AccountError> {
        let (wrote, unreachable) = self.return_login_checked(state, lane)?;
        self.lane_login_is_saved(state, lane, unreachable)?;
        Ok(wrote)
    }

    fn lane_login_is_saved(
        &self,
        state: &State,
        lane: &Lane,
        unreachable: bool,
    ) -> Result<(), AccountError> {
        let Some(oauth) = self.env.lanes.login(&self.env.keys, lane)? else {
            return Ok(());
        };
        let saved = self
            .saved_login(&lane.account_id)?
            .and_then(|s| s.object("claudeAiOauth"));
        if is_expired(&oauth, self.now()) {
            let only_named = proven_owner(state, &oauth).is_none() && names_another(lane);
            if !only_named || !outlives(&oauth, &saved) {
                return Ok(());
            }
        }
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

    pub(super) fn return_login(&self, state: &State, lane: &Lane) -> Result<bool, AccountError> {
        Ok(self.return_login_checked(state, lane)?.0)
    }

    fn return_login_checked(
        &self,
        state: &State,
        lane: &Lane,
    ) -> Result<(bool, bool), AccountError> {
        let Some(oauth) = self.env.lanes.login(&self.env.keys, lane)? else {
            return Ok((false, false));
        };
        let Some(mut saved) = self.saved_login(&lane.account_id)? else {
            return Ok((false, false));
        };
        if is_expired(&oauth, self.now()) {
            let newer = outlives(&oauth, &saved.object("claudeAiOauth"));
            let anothers = match proven_owner(state, &oauth) {
                Some(owner) => owner.id != lane.account_id,
                None => names_another(lane),
            };
            if !newer || anothers {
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

fn folder_stays(lane: &Lane, e: &LaneError) -> AccountError {
    let why = match e {
        LaneError::Held { names, .. } => words::lane_folder_held(names),
        LaneError::InUse => words::lane_folder_in_use().to_string(),
        other => other.to_string(),
    };
    err(words::lane_folder_stays(&lane.name, &lane.path, &why))
}

fn proven_owner<'a>(state: &'a State, oauth: &Login) -> Option<&'a Owner> {
    state.proven.get(&token_key(&access_token(oauth)?))
}

fn names_another(lane: &Lane) -> bool {
    config::oauth_account(&Path::new(&lane.path).join(".claude.json"))
        .as_ref()
        .and_then(account_id_from_config)
        .is_some_and(|who| who != lane.account_id)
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
