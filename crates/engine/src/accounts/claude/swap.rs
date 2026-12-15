use super::profile::valid_id;
use super::{err, AccountError, ClaudeAccount, ClaudeAccounts, Snapshot, SwitchWhy};
use crate::accounts::Login;
use crate::lanes::Lane;
use notchling_events::kinds::accounts::LaneAction;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneMove {
    pub lane: String,
    pub from: String,
    pub to: String,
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
    let usable = |a: &&ClaudeAccount| !a.needs_login && a.id != leaving;
    if let Some(main) = active.and_then(|id| accounts.iter().filter(usable).find(|a| a.id == id)) {
        return Some(main.id.clone());
    }
    accounts
        .iter()
        .filter(usable)
        .find(|a| Some(a.id.as_str()) != active && !lanes.iter().any(|l| l.account_id == a.id))
        .map(|a| a.id.clone())
}

impl ClaudeAccounts {
    pub fn switch_swapping(
        &self,
        id: &str,
        lane_to: Option<&str>,
        why: &SwitchWhy,
    ) -> Result<Switched, AccountError> {
        if !valid_id(id) {
            return Err(err("That isn't an account id."));
        }
        if self.env.lanes.lane_for_account(id).is_none() {
            let snapshot = self.switch_for(id, why)?;
            return Ok(Switched {
                snapshot,
                lane_move: None,
            });
        }
        let mut state = self.lock();
        let mut list = self.saved_list();
        self.capture(&mut state, &mut list)?;
        let mut lanes = self.env.lanes.all();
        let i = lanes
            .iter()
            .position(|l| l.account_id == id)
            .ok_or_else(|| err("That account left its lane. Try again."))?;
        let lane = lanes[i].clone();
        if state.active.as_deref() == Some(id) {
            return Err(err("That account is already the main login."));
        }
        let heir = match lane_to {
            Some(to) => {
                let free = state.active.as_deref() == Some(to)
                    || !lanes.iter().any(|l| l.account_id == to);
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
        let old_oauth = self.env.lanes.login(&self.env.keys, &lane)?;
        self.return_login(&lane)?;
        self.lane_login_is_saved(&lane)?;
        self.env
            .lanes
            .set_login(&self.env.keys, &lane, &oauth)
            .map_err(|e| {
                err(format!(
                    "Couldn't write the lane's login to the Keychain: {e}"
                ))
            })?;
        let _ = self.env.lanes.set_profile(&lane, &profile);
        lanes[i].account_id = heir.clone();
        lanes[i].email = heir_email;
        if let Err(e) = self.env.lanes.save(&lanes) {
            let undone = self.put_lane_back(&lane, old_oauth.as_ref(), &old_profile, false);
            return Err(joined(e.to_string(), undone));
        }
        if let Err(e) = self.activate(id) {
            let undone = self.put_lane_back(&lane, old_oauth.as_ref(), &old_profile, true);
            return Err(joined(e.0, undone));
        }
        state.active = Some(id.to_string());
        self.note_active(&mut state, why);
        if let Some(entry) = list.iter_mut().find(|a| a.id == id) {
            entry.needs_login = false;
        }
        self.save_list(&list)?;
        self.push_lane(&lane.name, LaneAction::Switched, Some(&heir));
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

fn joined(message: String, undone: Option<String>) -> AccountError {
    match undone {
        Some(more) => err(format!("{message} {more}")),
        None => err(message),
    }
}
