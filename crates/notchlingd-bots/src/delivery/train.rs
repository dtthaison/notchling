use crate::bots_loop::Sweep;
use crate::delivery_ops::{Clock, Projects};
use crate::switches::SwitchFlag;
use notchling_engine::forge::permission::{Gate, Permission};
use notchling_work::delivery::autonomy::{self, Conditions};
use notchling_work::delivery::config::{self, Config, State as ConfigState};
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::shadow;
use notchling_work::delivery::source::Source;
use notchling_work::delivery::sources::{self, Sources};
use notchling_work::delivery::tier::Rules;
use notchling_work::delivery::train::checks::{judge, Checks};
use notchling_work::delivery::train::gates::Policy;
use notchling_work::delivery::train::github::gate_app;
use notchling_work::delivery::train::history;
use notchling_work::delivery::train::host::{Built, Host, Moved, Reran};
use notchling_work::delivery::train::machine::{
    Command, Observation, Phase, Probe, State as TrainState,
};
use notchling_work::delivery::train::recheck;
use notchling_work::delivery::train::store;
use notchling_work::delivery::train::types::Member;
use notchling_work::github::Repo;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub const NAME: &str = "train";
pub const OFF: &str =
    "the train is off: no pull request lands until the maintainer turns it on with notchling delivery train run";
pub const MERGE_NAME: &str = "merge";
pub const MERGE_OFF: &str =
    "the merge switch is off: no pull request merges without the maintainer until the user turns it on";
pub const NOT_ALLOWED: &str =
    "Autonomy for this project is Ask: no pull request merges without the maintainer";
pub const EVERY_MS: i64 = 60_000;
pub const STEPS: usize = 24;
const NOTE_CHARS: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub project: String,
    pub position: String,
    pub steps: Vec<String>,
    pub notes: Vec<String>,
    pub error: Option<String>,
}

impl Report {
    fn new(project: &str) -> Report {
        Report {
            project: project.to_string(),
            position: "idle".to_string(),
            steps: Vec::new(),
            notes: Vec::new(),
            error: None,
        }
    }
}

pub const PHASE_OFF: &str = "The train does not run at phase 0 (shadow). Set phase to 1 in the project's delivery file to let it land approved pull requests.";

pub trait Notices: Send + Sync {
    fn landed(&self, project: &str, prs: &[u64], sha: &str);
    fn ejected(&self, project: &str, pr: u64, reason: &str);
    fn held(&self, project: &str, reason: &str);
    fn broken(&self, project: &str, reason: &str, _lowered: bool) {
        self.held(project, reason);
    }
    fn reverted(&self, project: &str, pr: u64, _prs: &[u64], sha: &str) {
        self.landed(project, &[pr], sha);
    }
}

pub struct Train {
    host: Arc<dyn Host>,
    source: Arc<dyn Source>,
    data_dir: PathBuf,
    projects: Projects,
    now: Clock,
    switch: Arc<SwitchFlag>,
    merge: Mutex<BTreeMap<String, Arc<SwitchFlag>>>,
    permissions: Mutex<BTreeMap<(String, Permission), Arc<SwitchFlag>>>,
    gate_pinned: Mutex<BTreeSet<String>>,
    #[cfg(test)]
    sourced: std::sync::atomic::AtomicBool,
    busy: Mutex<BTreeSet<String>>,
    shadowed: Mutex<BTreeMap<String, u64>>,
    notices: OnceLock<Arc<dyn Notices>>,
    record_told: std::sync::atomic::AtomicBool,
    upgrades: OnceLock<std::sync::Weak<crate::checks_ops::ChecksOps>>,
    stores: OnceLock<Arc<dyn crate::delivery_facts::Stores>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Gate for Train {
    fn allows(&self, project: &str, permission: Permission) -> bool {
        self.permission_switch(project, permission).is_on()
            && (permission != Permission::Merge
                || permission_record::merge_allowed(&self.data_dir, &shadow::key(project)))
    }

    fn allows_user(&self, project: &str, permission: Permission) -> bool {
        if permission == Permission::Merge {
            return permission_record::merge_allowed(&self.data_dir, &shadow::key(project));
        }
        self.allows(project, permission)
    }
}

struct Release<'a> {
    busy: &'a Mutex<BTreeSet<String>>,
    project: &'a str,
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        lock(self.busy).remove(self.project);
    }
}

fn short(text: &str) -> String {
    text.chars().take(NOTE_CHARS).collect()
}

fn names(commands: &[Command]) -> String {
    let words: Vec<&str> = commands
        .iter()
        .map(|c| match c {
            Command::Idle { .. } => "idle",
            Command::Wait => "wait",
            Command::Build { .. } => "build",
            Command::Rerun { .. } => "rerun",
            Command::Diagnose { .. } => "diagnose",
            Command::Land { .. } => "land",
            Command::Eject(_) => "eject",
            Command::Quarantine { .. } => "quarantine",
        })
        .collect();
    words.join(" ")
}

impl Train {
    pub fn new(
        host: Arc<dyn Host>,
        source: Arc<dyn Source>,
        data_dir: PathBuf,
        projects: Projects,
        now: Clock,
    ) -> Arc<Train> {
        Arc::new(Train {
            host,
            source,
            data_dir,
            projects,
            now,
            switch: SwitchFlag::off(NAME, OFF),
            merge: Mutex::new(BTreeMap::new()),
            permissions: Mutex::new(BTreeMap::new()),
            gate_pinned: Mutex::new(BTreeSet::new()),
            #[cfg(test)]
            sourced: std::sync::atomic::AtomicBool::new(false),
            busy: Mutex::new(BTreeSet::new()),
            shadowed: Mutex::new(BTreeMap::new()),
            notices: OnceLock::new(),
            record_told: std::sync::atomic::AtomicBool::new(false),
            upgrades: OnceLock::new(),
            stores: OnceLock::new(),
        })
    }

    pub fn link_upgrades(&self, checks: &Arc<crate::checks_ops::ChecksOps>) {
        let _ = self.upgrades.set(Arc::downgrade(checks));
    }

    pub fn set_notices(&self, notices: Arc<dyn Notices>) {
        let _ = self.notices.set(notices);
    }

    fn tell(&self, say: impl FnOnce(&dyn Notices)) {
        if let Some(notices) = self.notices.get() {
            say(notices.as_ref());
        }
    }

    pub fn switch(&self) -> &Arc<SwitchFlag> {
        &self.switch
    }

    pub fn merge_switch(&self, project: &str) -> Arc<SwitchFlag> {
        lock(&self.merge)
            .entry(shadow::key(project))
            .or_insert_with(|| SwitchFlag::off(MERGE_NAME, MERGE_OFF))
            .clone()
    }

    pub fn permission_switch(&self, project: &str, permission: Permission) -> Arc<SwitchFlag> {
        if permission == Permission::Merge {
            return self.merge_switch(project);
        }
        let key = shadow::key(project);
        if permission_record::unreadable(&self.data_dir) {
            lock(&self.permissions).retain(|(held, _), _| *held != key);
            if !self
                .record_told
                .swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let reason = notchling_locale::delivery::permissions_file_unreadable(
                    permission_record::FILE_NAME,
                );
                self.tell(|notices| notices.held(project, &reason));
            }
            return SwitchFlag::in_memory(
                permission.key(),
                notchling_locale::delivery::permission_off(),
                false,
            );
        }
        self.record_told
            .store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(flag) = lock(&self.permissions).get(&(key.clone(), permission)) {
            return flag.clone();
        }
        let loaded = permission_record::load(&self.data_dir, &key);
        let mut held = lock(&self.permissions);
        for (p, on) in loaded {
            held.entry((key.clone(), p)).or_insert_with(|| {
                SwitchFlag::in_memory(p.key(), notchling_locale::delivery::permission_off(), on)
            });
        }
        held[&(key, permission)].clone()
    }

    pub fn set_permission(
        &self,
        project: &str,
        permission: Permission,
        on: bool,
    ) -> Result<bool, String> {
        let flag = self.permission_switch(project, permission);
        match permission_record::save(&self.data_dir, &shadow::key(project), permission, on) {
            Ok(()) => Ok(flag.set(on)),
            Err(error) => {
                if !on {
                    flag.set(false);
                }
                Err(error)
            }
        }
    }

    pub fn gate_pinned(&self, project: &str) -> bool {
        lock(&self.gate_pinned).contains(&shadow::key(project))
    }

    pub fn merge_state(
        &self,
        project: &str,
    ) -> Result<(shadow::Report, Vec<shadow::Need>), String> {
        let report = shadow::report(&self.data_dir, Some(project), self.now())?;
        let missing = shadow::merge_missing(
            self.gate_pinned(project),
            report.compared,
            &self.sources_of(project),
        );
        #[cfg(test)]
        let missing = if self.sourced.load(std::sync::atomic::Ordering::SeqCst) {
            missing
                .into_iter()
                .filter(|need| {
                    matches!(
                        need,
                        shadow::Need::GatePinned | shadow::Need::ShadowCompared
                    )
                })
                .collect()
        } else {
            missing
        };
        Ok((report, missing))
    }

    pub fn spend(&self, project: &str) -> Option<Vec<notchling_work::delivery::budget::Use>> {
        self.stores.get()?.spend(project, self.now())
    }

    pub fn link_stores(&self, stores: Arc<dyn crate::delivery_facts::Stores>) {
        let _ = self.stores.set(stores);
    }

    fn sources_of(&self, project: &str) -> Sources {
        let Ok(repo) = Repo::parse(project) else {
            return Sources::default();
        };
        let Ok((config, text)) = self.config_text(&repo) else {
            return Sources::default();
        };
        let rules = Rules::from_text(text.as_deref());
        let stores = self.stores.get();
        let verified = match (stores, self.host.ready(&repo, &config)) {
            (Some(stores), Ok(pulls)) => {
                !pulls.is_empty()
                    && pulls
                        .iter()
                        .all(|pull| stores.issues_verified(&repo, pull.number, &config))
            }
            _ => false,
        };
        let beta = stores.is_some_and(|s| crate::delivery_facts::beta_first(s.as_ref(), &config));
        sources::sources_of(&config, &rules, verified, beta)
    }

    #[cfg(test)]
    pub fn assume_sourced(&self) {
        self.sourced
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn pin_gate(&self, project: &str) {
        lock(&self.gate_pinned).insert(shadow::key(project));
    }

    pub fn unpin_gate(&self, project: &str) {
        lock(&self.gate_pinned).remove(&shadow::key(project));
    }

    pub fn gate_policy(&self, repo: &Repo, config: &Config) -> Policy {
        let project = repo.full();
        if gate_app(config).is_some() {
            self.pin_gate(&project);
        } else {
            self.unpin_gate(&project);
        }
        let compared = shadow::report(&self.data_dir, Some(&project), self.now())
            .map(|report| report.compared)
            .unwrap_or(false);
        let conditions = Conditions {
            gate_pinned: self.gate_pinned(&project),
            merge_switch_on: self.merge_switch(&project).is_on(),
            shadow_compared: compared,
        };
        let local = autonomy::local_level(&self.data_dir, &project).unwrap_or_default();
        let stored = autonomy::repo_level(config.phase, &conditions);
        Policy {
            level: autonomy::effective(Some(stored), local),
            conditions,
        }
    }

    fn may_land(&self, repo: &Repo) -> Result<(), String> {
        let project = repo.full();
        if !self.merge_switch(&project).is_on() {
            return Err(MERGE_OFF.to_string());
        }
        let level = autonomy::local_level(&self.data_dir, &project)?;
        if level == autonomy::Level::Ask {
            return Err(NOT_ALLOWED.to_string());
        }
        Ok(())
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    pub fn source(&self) -> &Arc<dyn Source> {
        &self.source
    }

    pub fn projects(&self) -> Vec<(String, String)> {
        (self.projects)()
    }

    pub fn repos(&self) -> Vec<Repo> {
        let mut repos: Vec<Repo> = Vec::new();
        for (_, text) in self.projects() {
            if let Ok(repo) = Repo::parse(&text) {
                if !repos.contains(&repo) {
                    repos.push(repo);
                }
            }
        }
        repos
    }

    pub fn now(&self) -> u64 {
        (self.now)()
    }

    pub fn config(&self, repo: &Repo) -> Result<Config, String> {
        self.config_text(repo)
            .map(|(config, _)| crate::delivery_checks::applied(&self.data_dir, repo, config).0)
    }

    pub fn budget_of(
        &self,
        repo: &Repo,
    ) -> Result<notchling_work::delivery::budget::Budget, String> {
        let branch = self
            .source
            .default_branch(repo)
            .map_err(|e| format!("the default branch can't be read: {e}"))?;
        let text = self
            .source
            .config_text(repo, &branch)
            .map_err(|e| format!("{} can't be read: {e}", config::FILE))?;
        if text.is_none() {
            return Ok(Default::default());
        }
        let (config, _) = Self::parse_config(text)?;
        Ok(
            crate::delivery_checks::applied(&self.data_dir, repo, config)
                .0
                .budget,
        )
    }

    pub fn config_text(&self, repo: &Repo) -> Result<(Config, Option<String>), String> {
        let branch = self
            .source
            .default_branch(repo)
            .map_err(|e| format!("the default branch can't be read: {e}"))?;
        let text = self
            .source
            .config_text(repo, &branch)
            .map_err(|e| format!("{} can't be read: {e}", config::FILE))?;
        Self::parse_config(text)
    }

    fn parse_config(text: Option<String>) -> Result<(Config, Option<String>), String> {
        let loaded = config::load(text.as_deref());
        match loaded.state {
            ConfigState::Valid => Ok((loaded.config, text)),
            ConfigState::Missing => {
                Err(format!("{} is missing: the train stays off", config::FILE))
            }
            ConfigState::Broken => Err(format!(
                "{} is broken ({}): the train stays off",
                config::FILE,
                loaded
                    .problem
                    .map_or_else(|| "unreadable".to_string(), |p| p.to_string())
            )),
        }
    }

    pub fn tick(&self, repo: &Repo) -> Report {
        let project = repo.full();
        let mut report = Report::new(&project);
        if !lock(&self.busy).insert(project.clone()) {
            report.error = Some("a cycle is already running for this project".to_string());
            return report;
        }
        let _release = Release {
            busy: &self.busy,
            project: &project,
        };
        let result = self.cycle(repo, &mut report);
        if let Err(error) = result {
            report.error = Some(short(&error));
        }
        report
    }

    fn cycle(&self, repo: &Repo, report: &mut Report) -> Result<(), String> {
        let config = self.config(repo)?;
        if config.phase == 0 {
            return Err(PHASE_OFF.to_string());
        }
        let project = repo.full();
        let mut state = store::load(&self.data_dir, &project)?
            .unwrap_or_else(|| TrainState::new(&config.train));
        let mut pass = self.take_back(repo, &config, &mut state, report);
        report.position = state.position().to_string();
        for _ in 0..STEPS {
            if let Some(kept) = store::load(&self.data_dir, &project)? {
                state.holds = kept.holds;
            }
            let now = (self.now)();
            let observed = self.observe(repo, &config, &state, pass.as_ref(), now)?;
            if let Observation::Ready { main, pulls, .. } = &observed {
                let seen: Vec<(u64, u64)> = pulls.iter().map(|p| (p.number, p.ready_at)).collect();
                let _ = history::note_ready(&self.data_dir, &project, &seen);
                let _ = match &pass {
                    Some(pass) => self.shadow_with(repo, main, &pass.others(pulls)),
                    None => self.shadow_with(repo, main, pulls),
                };
            }
            let landing = match (&state.phase, &observed) {
                (Phase::Landing(landing), Observation::Landed) => Some((
                    landing
                        .members
                        .iter()
                        .map(|m| (m.number, m.head.clone()))
                        .collect::<Vec<(u64, String)>>(),
                    landing.sha.clone(),
                    landing.base.clone(),
                )),
                _ => None,
            };
            let was_held = state.holds.project.is_some();
            let first = state.advance(&config.train, observed);
            if let Some((members, sha, base)) = landing {
                let prs: Vec<u64> = members.iter().map(|(n, _)| *n).collect();
                let lines: u64 = prs
                    .iter()
                    .map(|n| self.host.changed_lines(repo, *n))
                    .collect::<Option<Vec<u64>>>()
                    .map_or(u64::MAX, |all| {
                        all.into_iter().fold(0u64, u64::saturating_add)
                    });
                let unattended = members.iter().any(|(number, head)| {
                    let member = Member {
                        number: *number,
                        head: head.clone(),
                    };
                    self.host.approved_by_person(repo, &config, &member) != Some(true)
                });
                let _ =
                    history::landed(&self.data_dir, &project, now, &prs, &sha, lines, unattended);
                let landed: Vec<Member> = members
                    .iter()
                    .map(|(number, head)| Member {
                        number: *number,
                        head: head.clone(),
                    })
                    .collect();
                let undoes = self.undoes(repo, &landed);
                if unattended {
                    let mut job = Revert::new(&project, &sha, &base, &members, now);
                    if undoes.is_some() {
                        job.seen = Seen::Left;
                    }
                    let _ = revert::arm(&self.data_dir, job);
                }
                crate::checks_mistakes::note_landed(&self.data_dir, &project, &members);
                let upgrades = crate::checks_upgrades::note_landed(
                    &self.data_dir,
                    &project,
                    &members,
                    now as i64,
                );
                if let Some(checks) = self.upgrades.get().and_then(std::sync::Weak::upgrade) {
                    for row in upgrades {
                        checks.upgrade_landed(&row);
                    }
                }
                match &undoes {
                    Some(record) => {
                        self.taken_back(repo, &mut state, record, &sha);
                        pass = None;
                    }
                    None => self.tell(|notices| notices.landed(&project, &prs, &sha)),
                }
            }
            if let (false, Some(reason)) = (was_held, state.holds.project.clone()) {
                let _ = history::held(&self.data_dir, &project, now, Vec::new(), &reason);
                self.tell(|notices| notices.held(&project, &reason));
            }
            report.steps.push(names(&first));
            let mut commands = VecDeque::from(first);
            let mut stop = false;
            while let Some(command) = commands.pop_front() {
                match command {
                    Command::Wait | Command::Idle { .. } => stop = true,
                    Command::Build { .. } | Command::Land { .. } | Command::Diagnose { .. } => {}
                    Command::Rerun { sha, names: asked } => {
                        let reran = self
                            .host
                            .rerun(repo, &sha, &asked)
                            .map_err(|e| format!("the diagnostic re-run was not started: {e}"))?;
                        if let Reran::Nothing(failed) = reran {
                            let result = Checks::Failed(failed);
                            let next =
                                state.advance(&config.train, Observation::Checks { result, now });
                            report.steps.push(names(&next));
                            commands.extend(next);
                        }
                    }
                    Command::Eject(eject) => {
                        let _ = history::ejected(
                            &self.data_dir,
                            &project,
                            now,
                            eject.number,
                            &eject.head,
                            &eject.reason,
                        );
                        crate::checks_mistakes::note_ejected(
                            &self.data_dir,
                            &project,
                            now,
                            eject.number,
                            &eject.reason,
                        );
                        self.tell(|notices| notices.ejected(&project, eject.number, &eject.reason));
                        self.revert_ejected(repo, eject.number, &eject.reason);
                        if let Err(error) = self.host.eject(repo, &eject) {
                            report
                                .notes
                                .push(short(&format!("#{} was not told: {error}", eject.number)));
                        }
                    }
                    Command::Quarantine { flaky } => {
                        match self.host.quarantine(repo, &config, &flaky, now) {
                            Ok(number) => {
                                state.priority.insert(number);
                            }
                            Err(error) => report
                                .notes
                                .push(short(&format!("no quarantine pull request: {error}"))),
                        }
                    }
                }
            }
            self.keep(&project, &mut state)?;
            report.position = state.position().to_string();
            if stop {
                break;
            }
        }
        Ok(())
    }

    fn keep(&self, project: &str, state: &mut TrainState) -> Result<(), String> {
        let mine = state.clone();
        let saved = store::modify(&self.data_dir, project, |kept| {
            let mut next = mine;
            if let Some(kept) = kept {
                next.holds = kept.holds;
            }
            Ok(next)
        })?;
        state.holds = saved.holds;
        Ok(())
    }

    fn observe(
        &self,

        repo: &Repo,
        config: &Config,
        state: &TrainState,
        pass: Option<&revert_pass::Pass>,
        now: u64,
    ) -> Result<Observation, String> {
        let host = |e: notchling_work::delivery::train::host::HostError| e.to_string();
        let branch = config.branch.as_str();
        match &state.phase {
            Phase::Idle => {
                let main = self.host.main_tip(repo, branch).map_err(host)?;
                let may = self.may_land(repo).is_ok();
                let mut pulls = if may || pass.is_some_and(|p| p.opens()) {
                    self.host.ready(repo, config).map_err(host)?
                } else {
                    Vec::new()
                };
                if let Some(pass) = pass {
                    if !may {
                        pass.keep_only(&mut pulls);
                    }
                    pass.mark_ready(&mut pulls);
                }
                Ok(Observation::Ready { main, pulls, now })
            }
            Phase::Building { n, base, members } => {
                self.build(repo, branch, *n, base, members, now)
            }
            Phase::Testing(run) => self.checks(repo, config, run, now),
            Phase::Diagnosing(run) => Ok(Observation::Diagnosed {
                flaky: self
                    .host
                    .diagnose(repo, &run.candidate, &run.retried)
                    .map_err(host)?,
            }),
            Phase::Bisecting(bisect) => match &bisect.probe {
                Probe::Building { n, len } => {
                    let upto = (*len).min(bisect.members.len());
                    self.build(repo, branch, *n, &bisect.base, &bisect.members[..upto], now)
                }
                Probe::Testing { run, .. } => self.checks(repo, config, run, now),
            },
            Phase::Landing(landing) => {
                if let Some(seen) = self
                    .revert_landing(repo, branch, landing, pass)
                    .map_err(host)?
                {
                    return Ok(seen);
                }
                let mut held = state.clone();
                if let Some(kept) = store::load(&self.data_dir, &repo.full())? {
                    held.holds = kept.holds;
                }
                if held.blocked(&landing.members) {
                    return Ok(Observation::MainMoved);
                }
                if let Err(reason) = self.may_land(repo) {
                    if !pass.is_some_and(|p| p.lands(&landing.members)) {
                        return Ok(Observation::NotAllowed { reason });
                    }
                }
                if self.host.main_tip(repo, branch).map_err(host)? != landing.sha {
                    let mut seen = self
                        .host
                        .recheck(repo, config, &landing.members)
                        .map_err(host)?;
                    if let Some(pass) = pass {
                        pass.mark_standing(&mut seen);
                    }
                    let refusals = recheck::judge(&landing.members, &seen);
                    if !refusals.is_empty() {
                        return Ok(Observation::Refused { refusals });
                    }
                }
                Ok(
                    match self
                        .host
                        .fast_forward(repo, branch, &landing.base, &landing.sha)
                        .map_err(host)?
                    {
                        Moved::Landed => Observation::Landed,
                        Moved::MainMoved => Observation::MainMoved,
                    },
                )
            }
        }
    }

    fn build(
        &self,
        repo: &Repo,
        branch: &str,
        n: u64,
        base: &str,
        members: &[notchling_work::delivery::train::types::Member],
        now: u64,
    ) -> Result<Observation, String> {
        Ok(
            match self
                .host
                .build(repo, branch, n, base, members)
                .map_err(|e| e.to_string())?
            {
                Built::Done {
                    sha,
                    included,
                    ejected,
                } => Observation::Built {
                    sha,
                    included,
                    ejected,
                    now,
                },
                Built::Failed(reason) => Observation::BuildFailed { reason },
            },
        )
    }

    fn checks(
        &self,
        repo: &Repo,
        config: &Config,
        run: &notchling_work::delivery::train::machine::Run,
        now: u64,
    ) -> Result<Observation, String> {
        let seen = self
            .host
            .checks(repo, &run.candidate)
            .map_err(|e| e.to_string())?;
        let rerun_seen: Vec<String> = seen
            .iter()
            .filter(|c| c.attempt > 1)
            .map(|c| c.name.clone())
            .collect();
        let lost = !run.rerun && run.retried.is_empty() && !rerun_seen.is_empty();
        let retried = if lost { &rerun_seen } else { &run.retried };
        let result = judge(
            &config.checks.train,
            &seen,
            now.saturating_sub(run.pushed_at),
            config.train.timeout_minutes,
            retried,
        );
        if lost {
            return Ok(Observation::Retried {
                names: rerun_seen,
                result,
            });
        }
        Ok(Observation::Checks { result, now })
    }
}

pub struct TrainSweep {
    train: Arc<Train>,
}

impl TrainSweep {
    pub fn new(train: Arc<Train>) -> TrainSweep {
        TrainSweep { train }
    }
}

impl Sweep for TrainSweep {
    fn sweep(&self, _now_ms: i64) {
        if !self.train.switch.is_on() {
            return;
        }
        for repo in self.train.repos() {
            if !self.train.switch.is_on() {
                return;
            }
            self.train.tick(&repo);
        }
    }

    fn every_ms(&self) -> i64 {
        EVERY_MS
    }
}

#[path = "train_asks.rs"]
pub mod asks;
#[path = "budget_ops.rs"]
pub mod budget_ops;
#[path = "merge_ops.rs"]
pub mod merge_ops;
#[path = "train_notes.rs"]
pub mod notes;
#[path = "train_ops.rs"]
pub mod ops;
#[path = "permission_ops.rs"]
pub mod permission_ops;
#[path = "permission_record.rs"]
pub mod permission_record;
#[path = "revert_pass.rs"]
mod revert_pass;
#[path = "revert_runner.rs"]
mod revert_runner;
#[path = "revert_watch.rs"]
mod revert_watch;
#[path = "shadow_ops.rs"]
pub mod shadow_ops;
#[path = "train_shadow.rs"]
pub mod shadow_pass;

#[cfg(test)]
#[path = "merge_ops_tests.rs"]
mod merge_ops_tests;
#[cfg(test)]
#[path = "permission_ops_tests.rs"]
mod permission_ops_tests;
#[cfg(test)]
#[path = "shadow_ops_tests.rs"]
mod shadow_ops_tests;
#[cfg(test)]
#[path = "train_shadow_tests.rs"]
mod shadow_tests;

#[cfg(test)]
#[path = "train_asks_tests.rs"]
mod asks_tests;
#[cfg(test)]
#[path = "train_git_tests.rs"]
mod git_tests;
#[cfg(test)]
#[path = "train_notes_tests.rs"]
mod notes_tests;
#[cfg(test)]
#[path = "train_recheck_tests.rs"]
mod recheck_tests;
#[cfg(test)]
#[path = "train_revert_tests.rs"]
mod revert_tests;
#[cfg(test)]
#[path = "train_rig_tests.rs"]
pub(crate) mod rig_tests;
#[cfg(test)]
#[path = "train_tests.rs"]
mod tests;
