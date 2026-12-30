use super::*;
use crate::accounts_login::{LoginSessions, Place};
use notchling_engine::sessions::jobs::parse_object;
use notchling_engine::sessions::jobs::{agent_from_job, FIRST_PROMPT};
use std::sync::Weak;

const LOGIN_FOLDER: &str = "login-sessions";
const LOGIN_NO_FOLDER: &str = "There is no folder to sign in from.";
const UNTOUCHED_BYTES: u64 = 1024 * 1024;

pub struct ActingSessions(pub Weak<ActingOps>);

impl LoginSessions for ActingSessions {
    fn open(&self, place: &Place) -> Result<Option<String>, String> {
        let acting = self
            .0
            .upgrade()
            .ok_or_else(|| LOGIN_NO_FOLDER.to_string())?;
        acting.open_login(place).map_err(|e| e.message)
    }

    fn untouched(&self, job: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|acting| acting.login_untouched(job))
    }

    fn close(&self, job: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|acting| acting.close_login(job))
    }
}

fn typed_in(transcript: &Path) -> bool {
    let size = match std::fs::metadata(transcript) {
        Ok(meta) => meta.len(),
        Err(e) => return e.kind() != std::io::ErrorKind::NotFound,
    };
    if size > UNTOUCHED_BYTES {
        return true;
    }
    let Ok(text) = std::fs::read(transcript) else {
        return true;
    };
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|line| line["type"] == "user" && line["isMeta"] != json!(true))
}

impl ActingOps {
    pub fn attach_logins(&self, logins: Arc<crate::accounts_login::Logins>) {
        let _ = self.logins.set(logins);
    }

    pub fn attach_main_holds(&self, holds: crate::acting_ops::Holds) {
        let _ = self.main_holds.set(holds);
    }

    fn main_holds(&self, account: &str) -> bool {
        self.main_holds.get().is_some_and(|holds| holds(account))
    }

    pub(super) fn login_session(&self, args: &Value) -> Result<Value, ApiError> {
        let account = text_arg(args, "account")?;
        let lane = read_lanes(&self.roots.lanes_file)
            .into_iter()
            .find(|lane| lane.account_id == account);
        if lane.is_none() && !self.main_holds(account) {
            return Err(bad(crate::account_asks::LOGIN_NOT_IN_USE).with_reason("not_in_use"));
        }
        let config_dir = lane.as_ref().map(|lane| lane.path.clone());
        let folder = self.login_folder(lane.as_ref(), config_dir.as_deref())?;
        let logins = self
            .logins
            .get()
            .ok_or_else(|| ApiError::internal("Log In is not wired".to_string()))?;
        let progress = logins.start(Place {
            account: account.to_string(),
            lane: lane.map(|l| l.name),
            config_dir,
            folder,
        });
        Ok(progress.to_json())
    }

    fn login_folder(
        &self,
        lane: Option<&Lane>,
        config_dir: Option<&str>,
    ) -> Result<String, ApiError> {
        let usable = |folder: &str| {
            std::fs::canonicalize(folder)
                .map(|real| real.is_dir() && !self.never_trusted(&real))
                .unwrap_or(false)
        };
        if let Some(folder) = lane.and_then(|lane| lane.folder.as_deref()) {
            if usable(folder) {
                return Ok(folder.to_string());
            }
        }
        let json =
            std::fs::read_to_string(claude_json_for(&self.roots, config_dir)).unwrap_or_default();
        let trusted = serde_json::from_str::<Value>(&json)
            .ok()
            .and_then(|root| root.get("projects").and_then(Value::as_object).cloned())
            .unwrap_or_default();
        for (folder, entry) in &trusted {
            if entry["hasTrustDialogAccepted"] == json!(true) && usable(folder) {
                return Ok(folder.clone());
            }
        }
        let data = self
            .agent_data
            .clone()
            .or_else(|| self.roots.lanes_file.parent().map(Path::to_path_buf))
            .ok_or_else(|| bad(LOGIN_NO_FOLDER))?;
        let name = lane.map(|lane| lane.name.as_str()).unwrap_or("main");
        let own = data.join(LOGIN_FOLDER).join(name);
        std::fs::create_dir_all(&own).map_err(|_| bad(LOGIN_NO_FOLDER))?;
        Ok(own.to_string_lossy().into_owned())
    }

    fn open_login(&self, place: &Place) -> Result<Option<String>, ApiError> {
        if !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        let dir = place.config_dir.as_deref();
        self.onboard_lane(dir);
        let plan = plan_new_session(&NewSession {
            folder: &place.folder,
            config_dir: dir,
            flags: &[],
            trust: self.needs_trust(&place.folder, dir),
        })
        .map_err(refused)?;
        self.run_raw(&plan)
            .map_err(|e| auth_lost(&self.roots, dir, e))
    }

    fn login_job(&self, job: &str) -> Option<(Value, Agent)> {
        let state =
            std::fs::read(notchling_engine::control::job_state_path(&self.roots, job)).ok()?;
        let state = parse_object(&state)?;
        let agent = agent_from_job(&state, job, None, &|_| None);
        Some((state, agent))
    }

    fn login_untouched(&self, job: &str) -> bool {
        let Some((state, agent)) = self.login_job(job) else {
            return false;
        };
        if state["needs"] != FIRST_PROMPT {
            return false;
        }
        if let Some(transcript) = state["linkScanPath"].as_str() {
            if typed_in(Path::new(transcript)) {
                return false;
            }
        }
        self.outbox().is_none_or(|outbox| {
            outbox
                .store()
                .list(Some(&agent.outbox_key()))
                .is_ok_and(|rows| rows.is_empty())
        })
    }

    fn close_login(&self, job: &str) -> bool {
        let Some((_, agent)) = self.login_job(job) else {
            return false;
        };
        if let Ok(plan) = plan_stop(&agent, &self.roots) {
            self.about_to_stop(job);
            if self.run_raw(&plan).is_err() {
                self.not_stopped(job);
            }
        }
        let Ok(plan) = plan_remove(&agent, &self.roots) else {
            return false;
        };
        if self.run(&plan).is_err() {
            return false;
        }
        self.room.publish(
            topics::TOOLS,
            topics::SESSION_CHANGED,
            &json!({"id": agent.id, "session": agent.session_id(),
                    "row": Value::Null, "deleted": true}),
        );
        true
    }
}
