use super::*;
use crate::accounts_login::{LoginSessions, Place, Used};
use notchling_engine::sessions::jobs::{agent_from_job, parse_object, read_jobs, FIRST_PROMPT};
use std::sync::Weak;

const LOGIN_FOLDER: &str = "login-sessions";
const LOGIN_NO_FOLDER: &str = "There is no folder to sign in from.";
const LOGIN_NOT_RUNNING: &str = "No Log In is running for that account.";
const UNTOUCHED_BYTES: u64 = 1024 * 1024;

pub struct ActingSessions(pub Weak<ActingOps>);

impl LoginSessions for ActingSessions {
    fn open(&self, place: &Place, name: &str) -> Result<Option<String>, String> {
        let acting = self
            .0
            .upgrade()
            .ok_or_else(|| LOGIN_NO_FOLDER.to_string())?;
        acting.open_login(place, name).map_err(|e| e.message)
    }

    fn find(&self, name: &str) -> Option<String> {
        self.0.upgrade()?.find_login(name)
    }

    fn used(&self, job: &str) -> Used {
        self.0
            .upgrade()
            .map_or(Used::Unknown, |acting| acting.login_used(job))
    }

    fn close(&self, job: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|acting| acting.close_login(job))
    }
}

fn login_transcripts(claude: &Path, state: &Value) -> Option<Vec<PathBuf>> {
    let text = |key: &str| state[key].as_str().filter(|text| !text.is_empty());
    let ids = [text("sessionId"), text("resumeSessionId")];
    let names: Vec<String> = ids
        .iter()
        .flatten()
        .map(|id| format!("{id}.jsonl"))
        .collect();
    let mut found: Vec<PathBuf> = text("linkScanPath")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if found.is_empty() && names.is_empty() {
        return None;
    }
    match std::fs::read_dir(claude.join("projects")) {
        Ok(folders) => {
            for folder in folders.flatten().filter(|f| f.path().is_dir()) {
                found.extend(names.iter().map(|name| folder.path().join(name)));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    Some(found)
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
        .filter_map(|line| parse_object(line.as_bytes()))
        .any(|line| line["type"] == "user" && line["isMeta"] != json!(true))
}

impl ActingOps {
    pub fn attach_logins(&self, logins: Arc<crate::accounts_login::Logins>) {
        let _ = self.logins.set(logins);
    }

    pub fn attach_main_holds(
        &self,
        holds: crate::acting_ops::Holds,
        emptied: crate::acting_ops::Holds,
    ) {
        let _ = self.main_holds.set((holds, emptied));
    }

    fn main_holds(&self, account: &str) -> bool {
        self.main_holds
            .get()
            .is_some_and(|(holds, _)| holds(account))
    }

    fn main_emptied(&self, account: &str) -> bool {
        self.main_holds
            .get()
            .is_some_and(|(_, emptied)| emptied(account))
    }

    pub(super) fn login_session(&self, args: &Value) -> Result<Value, ApiError> {
        let account = text_arg(args, "account")?;
        let logins = self
            .logins
            .get()
            .ok_or_else(|| ApiError::internal("Log In is not wired".to_string()))?;
        if args["cancel"] == json!(true) {
            return logins
                .cancel(account)
                .map(|run| run.to_json())
                .ok_or_else(|| bad(LOGIN_NOT_RUNNING));
        }
        if let Some(opened) = logins.open_again(account) {
            return opened
                .map(|run| run.to_json())
                .map_err(|why| ApiError::new(ErrorCode::Failed, why));
        }
        let lane = read_lanes(&self.roots.lanes_file)
            .into_iter()
            .find(|lane| lane.account_id == account);
        let main = self
            .main_holds(account)
            .then(|| self.login_place(account, None))
            .transpose()?;
        let lane = lane
            .map(|lane| self.login_place(account, Some(lane)))
            .transpose()?;
        let mut held: Vec<Place> = main.into_iter().chain(lane).collect();
        if self.main_emptied(account) {
            held.reverse();
        }
        let mut held = held.into_iter();
        let Some(first) = held.next() else {
            return Err(bad(crate::account_asks::LOGIN_NOT_IN_USE).with_reason("not_in_use"));
        };
        Ok(logins.start(first, held.next()).to_json())
    }

    fn login_place(&self, account: &str, lane: Option<Lane>) -> Result<Place, ApiError> {
        let config_dir = lane.as_ref().map(|lane| lane.path.clone());
        let folder = self.login_folder(lane.as_ref(), config_dir.as_deref())?;
        Ok(Place {
            account: account.to_string(),
            lane: lane.map(|l| l.name),
            config_dir,
            folder,
        })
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
        let trusted = parse_object(json.as_bytes())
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

    fn open_login(&self, place: &Place, name: &str) -> Result<Option<String>, ApiError> {
        if !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        let dir = place.config_dir.as_deref();
        self.onboard_lane(dir);
        let plan = plan_new_session(&NewSession {
            folder: &place.folder,
            config_dir: dir,
            flags: &["--name".to_string(), name.to_string()],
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

    fn find_login(&self, name: &str) -> Option<String> {
        let lanes = read_lanes(&self.roots.lanes_file);
        let named = |state: &Value| {
            let flags = state["respawnFlags"].as_array();
            state["name"] == name || flags.is_some_and(|flags| flags.contains(&json!(name)))
        };
        std::iter::once(self.roots.main_dir.clone())
            .chain(lanes.into_iter().map(|lane| PathBuf::from(lane.path)))
            .find_map(|dir| {
                let mut jobs = read_jobs(&dir).into_iter();
                jobs.find(|(_, state)| named(state)).map(|(id, _)| id)
            })
    }

    fn login_used(&self, job: &str) -> Used {
        let Some((state, agent)) = self.login_job(job) else {
            return Used::Gone;
        };
        let unprompted = state["needs"] == FIRST_PROMPT || state["state"] == "stopped";
        match self.login_typed(job, &state, &agent) {
            Some(true) => Used::Yes,
            Some(false) if unprompted => Used::No,
            _ => Used::Unknown,
        }
    }

    fn login_typed(&self, job: &str, state: &Value, agent: &Agent) -> Option<bool> {
        let file = notchling_engine::control::job_state_path(&self.roots, job);
        let written = login_transcripts(file.ancestors().nth(3)?, state)?;
        if written.iter().any(|path| typed_in(path)) {
            return Some(true);
        }
        let rows = self.outbox()?.store().list(Some(&agent.outbox_key()));
        rows.ok().map(|rows| !rows.is_empty())
    }

    fn close_login(&self, job: &str) -> bool {
        if !self.acting.is_on() {
            return false;
        }
        let Some((_, agent)) = self.login_job(job) else {
            return false;
        };
        let Ok(plan) = plan_stop(&agent, &self.roots) else {
            return false;
        };
        self.about_to_stop(job);
        if let Err(e) = self.run_raw(&plan) {
            if !matches!(e, ControlError::TimedOut(_)) {
                self.not_stopped(job);
            }
        }
        if self.job_runs(job) {
            return false;
        }
        let typed = self
            .login_job(job)
            .and_then(|(state, agent)| self.login_typed(job, &state, &agent));
        if typed != Some(false) {
            return false;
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
