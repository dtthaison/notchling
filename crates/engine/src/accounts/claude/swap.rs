use super::profile::valid_id;
use super::{err, AccountError, ClaudeAccount, ClaudeAccounts, Snapshot, State, SwitchWhy};
use crate::accounts::Login;
use crate::lanes::Lane;
use notchling_events::kinds::accounts::LaneAction;
use notchling_events::spec::Outcome;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneMove {
    pub lane: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneSwap {
    pub to: String,
    pub lane: String,
    pub before: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switched {
    pub snapshot: Snapshot,
    pub lane_move: Option<LaneMove>,
}

pub fn lane_heir(
    accounts: &[ClaudeAccount],
    active: Option<&str>,
    lanes: &[Lane],
    leaving: &str,
) -> Option<String> {
    let usable = |a: &&ClaudeAccount| {
        !a.needs_login && a.id != leaving && !lanes.iter().any(|l| l.account_id == a.id)
    };
    if let Some(main) = active.and_then(|id| accounts.iter().filter(usable).find(|a| a.id == id)) {
        return Some(main.id.clone());
    }
    accounts
        .iter()
        .filter(usable)
        .find(|a| Some(a.id.as_str()) != active)
        .map(|a| a.id.clone())
}

impl ClaudeAccounts {
    pub fn switch_swapping(
        &self,
        id: &str,
        swap: Option<&LaneSwap>,
        why: &SwitchWhy,
    ) -> Result<Switched, AccountError> {
        if !valid_id(id) || swap.is_some_and(|s| !valid_id(&s.to)) {
            return Err(err("That isn't an account id."));
        }
        let mut state = self.lock();
        let mut list = self.saved_list();
        self.capture(&mut state, &mut list)?;
        let mut lanes = self.env.lanes.all();
        let Some(i) = lanes.iter().position(|l| l.account_id == id) else {
            if swap.is_some() {
                return Err(stale());
            }
            let snapshot = self.switch_captured(&mut state, list, id, why)?;
            return Ok(Switched {
                snapshot,
                lane_move: None,
            });
        };
        let lane = lanes[i].clone();
        if state.active.as_deref() == Some(id) {
            return Err(err("That account is already the main login."));
        }
        if swap.is_some_and(|s| s.lane != lane.name || s.before != state.active) {
            return Err(stale());
        }
        let heir = match swap {
            Some(swap) => {
                let to = swap.to.as_str();
                let free = !lanes.iter().any(|l| l.account_id == to);
                let listed = list.iter().any(|a| a.id == to && !a.needs_login);
                (to != id && free && listed).then(|| to.to_string())
            }
            None => lane_heir(&list, state.active.as_deref(), &lanes, id),
        }
        .ok_or_else(|| {
            err(format!(
                "{} is in use in the {} lane, and no other signed-in account is free to take its place. Add an account, or close that lane first.",
                lane.email, lane.name
            ))
        })?;
        let old_oauth = self.env.lanes.login(&self.env.keys, &lane)?.ok_or_else(|| {
            err(format!(
                "The {} lane is signed out, so its account can't move to the main login. Sign in to the lane or close it first.",
                lane.name
            ))
        })?;
        let heir_email = list
            .iter()
            .find(|a| a.id == heir)
            .map(|a| a.email.clone())
            .unwrap_or_default();
        let oauth = if state.active.as_deref() == Some(heir.as_str()) {
            self.saved_login(&heir)?
                .and_then(|s| s.object("claudeAiOauth"))
                .ok_or_else(|| err("Notchling has no saved login for the main account."))?
        } else {
            self.login_for_lane(&mut state, &mut list, &heir)?
        };
        let profile = self.saved_profile(&heir)?;
        self.live_is_saved(&state)?;
        let old_profile = self.saved_profile(id)?;
        self.return_login(&lane)?;
        self.lane_login_is_saved(&lane)?;
        let old_oauth = self
            .env
            .lanes
            .login(&self.env.keys, &lane)?
            .unwrap_or(old_oauth);
        self.env
            .lanes
            .set_login(&self.env.keys, &lane, &oauth)
            .map_err(|e| {
                err(format!(
                    "Couldn't write the lane's login to the Keychain: {e}"
                ))
            })?;
        if let Err(e) = self.env.lanes.set_profile(&lane, &profile) {
            let undone = self.put_lane_back(&lane, Some(&old_oauth), &old_profile, false);
            return Err(joined(
                format!("Couldn't write the lane's profile: {e}"),
                undone,
            ));
        }
        lanes[i].account_id = heir.clone();
        lanes[i].email = heir_email;
        if let Err(e) = self.env.lanes.save(&lanes) {
            let undone = self.put_lane_back(&lane, Some(&old_oauth), &old_profile, false);
            return Err(joined(e.to_string(), undone));
        }
        if let Err(e) = self.activate(id) {
            let undone = self.put_lane_back(&lane, Some(&old_oauth), &old_profile, true);
            return Err(joined(e.0, undone));
        }
        state.active = Some(id.to_string());
        self.note_active(&mut state, why);
        if let Some(entry) = list.iter_mut().find(|a| a.id == id) {
            entry.needs_login = false;
        }
        let saved = self.save_list(&list);
        self.push_lane(&lane.name, LaneAction::Switched, Some(&heir));
        if saved.is_err() {
            self.push_lane_as(
                &lane.name,
                LaneAction::Switched,
                Some(&heir),
                Outcome::Failed,
            );
        }
        Ok(Switched {
            snapshot: Snapshot {
                accounts: list,
                active: state.active.clone(),
            },
            lane_move: Some(LaneMove {
                lane: lane.name,
                from: id.to_string(),
                to: heir,
            }),
        })
    }

    pub(super) fn switch_captured(
        &self,
        state: &mut State,
        mut list: Vec<ClaudeAccount>,
        id: &str,
        why: &SwitchWhy,
    ) -> Result<Snapshot, AccountError> {
        if state.active.as_deref() != Some(id) {
            if let Some(lane) = self.env.lanes.lane_for_account(id) {
                return Err(err(format!(
                    "{} is in use in the {} lane. Switch or close that lane first.",
                    lane.email, lane.name
                )));
            }
            self.live_is_saved(state)?;
            self.activate(id)?;
            state.active = Some(id.to_string());
            self.note_active(state, why);
        }
        if let Some(entry) = list.iter_mut().find(|a| a.id == id) {
            entry.needs_login = false;
        }
        self.save_list(&list)?;
        Ok(Snapshot {
            accounts: list,
            active: state.active.clone(),
        })
    }

    fn put_lane_back(
        &self,
        lane: &Lane,
        oauth: Option<&Login>,
        profile: &serde_json::Value,
        restore_list: bool,
    ) -> Option<String> {
        let mut failed = Vec::new();
        match oauth {
            Some(oauth) => {
                if self
                    .env
                    .lanes
                    .set_login(&self.env.keys, lane, oauth)
                    .is_err()
                {
                    failed.push("login");
                }
            }
            None => {
                if self.env.lanes.remove_login(&self.env.keys, lane).is_err() {
                    failed.push("login");
                }
            }
        }
        if self.env.lanes.set_profile(lane, profile).is_err() {
            failed.push("profile");
        }
        if restore_list {
            let mut all = self.env.lanes.all();
            if let Some(slot) = all.iter_mut().find(|l| l.name == lane.name) {
                *slot = lane.clone();
            }
            if self.env.lanes.save(&all).is_err() {
                failed.push("list");
            }
        }
        (!failed.is_empty()).then(|| {
            format!(
                "The {} lane's {} couldn't be put back; open Accounts to check it.",
                lane.name,
                failed.join(" and ")
            )
        })
    }
}

fn stale() -> AccountError {
    err("The accounts or the lane changed since you were asked. Ask again.")
}

fn joined(message: String, undone: Option<String>) -> AccountError {
    match undone {
        Some(more) => err(format!("{message} {more}")),
        None => err(message),
    }
}
