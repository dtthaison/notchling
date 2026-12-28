pub use crate::bots_merge::{Clock, Spawn};
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{Delegate, Pick};
use crate::bots_review_real::ROLE;
use line::Line;
use notchling_engine::delegate::target::may_answer_outside_text;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::{
    classify_prompt, find_duplicate, fit_prompt, issue_hash, parse_classified, parse_fit, plain,
    Candidate, Class, Classified, Outcome, ParseError, BODY_CHARS, GOALS_CHARS,
};
use notchling_work::bots::verify_settings::MAC;
use notchling_work::bots::verify_trust::{
    confidence, duplicate_recent, failed_in_assertion, never_matched, parse_same, parse_sure,
    protected_issue, same_prompt, trust_of, Evidence, Trust,
};
use notchling_work::bots::BotStore;
use notchling_work::github::watch::RepoWatch;
use notchling_work::github::{timestamp, Error, GitHub, Issue, Repo};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use turn::Why;

pub const BOT: &str = "verifier";
pub const CLOSED_WINDOW_SECS: u64 = 90 * 86_400;
pub const DETAIL_CHARS: usize = 300;
pub const TEST_CHARS: usize = 120;
const GOALS_FILE: &str = "docs/goals.md";
const OFF: &str = "off";
const NO_PICK: &str = "no_model";
const JUDGE_FAILED: &str = "judge_failed";
const UNPARSABLE: &str = "unparsable";
const REPRO_FAILED: &str = "reproducer_failed";
const GITHUB_FAILED: &str = "github";
const TRIES: usize = 3;

pub fn thread_spawn() -> Spawn {
    Arc::new(|job| {
        let _ = std::thread::Builder::new()
            .name("bots-verify".to_string())
            .spawn(job);
    })
}

fn settings_cap(store: &BotStore, project: &str, kind: &str) -> u32 {
    store.verify_settings(project).map_or(0, |s| s.cap(kind))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReproRequest {
    pub pinned: bool,
    pub project: String,
    pub repo: String,
    pub root: String,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub on: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub base: Option<String>,
    pub repro: Repro,
    pub on: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Repro {
    Reproduced { test: String, how: String },
    NotReproduced { why: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReproError {
    Unavailable,
    Failed,
    Cancelled,
}

pub trait Reproducer: Send + Sync {
    fn ready(&self) -> bool {
        true
    }

    fn reproduce(&self, request: &ReproRequest, cancel: &CancelToken) -> Result<Ran, ReproError>;
}

pub struct NoReproducer;

impl Reproducer for NoReproducer {
    fn reproduce(&self, _request: &ReproRequest, _cancel: &CancelToken) -> Result<Ran, ReproError> {
        Err(ReproError::Unavailable)
    }
}

#[derive(Default)]
pub struct FakeReproducer {
    script: Mutex<VecDeque<Result<Repro, ReproError>>>,
    seen: Mutex<Vec<ReproRequest>>,
}

impl FakeReproducer {
    pub fn new(script: Vec<Result<Repro, ReproError>>) -> FakeReproducer {
        FakeReproducer {
            script: Mutex::new(script.into()),
            seen: Mutex::new(Vec::new()),
        }
    }

    pub fn reply(&self, reply: Result<Repro, ReproError>) {
        lock(&self.script).push_back(reply);
    }

    pub fn requests(&self) -> Vec<ReproRequest> {
        lock(&self.seen).clone()
    }
}

impl Reproducer for FakeReproducer {
    fn reproduce(&self, request: &ReproRequest, _cancel: &CancelToken) -> Result<Ran, ReproError> {
        lock(&self.seen).push(request.clone());
        lock(&self.script)
            .pop_front()
            .unwrap_or(Err(ReproError::Failed))
            .map(|repro| Ran {
                base: Some("a".repeat(40)),
                repro,
                on: MAC.to_string(),
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub project: String,
    pub repo: Repo,
    pub root: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NoProject,
    WhichProject,
    NotOpen,
    Busy,
    Github,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Now,
    Queued,
}

type Key = (String, u64);

struct Flight {
    project: String,
    token: CancelToken,
    asked: bool,
    owed: bool,
}

fn key(repo: &Repo, number: u64) -> Key {
    (repo.full().to_ascii_lowercase(), number)
}

fn revision(issue: &Issue) -> String {
    issue_hash(&issue.title_hash, &issue.body_hash)
}

pub type AppLogin = Arc<dyn Fn(&Target) -> Option<String> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppView {
    pub id: Option<String>,
    pub grants: String,
}

impl AppView {
    pub fn fingerprint(&self) -> String {
        format!("{}|{}", self.id.as_deref().unwrap_or_default(), self.grants)
    }
}

pub type AppState = Arc<dyn Fn(&Target) -> AppView + Send + Sync>;

pub trait AfterVerdict: Send + Sync {
    fn verdict(&self, target: &Target, before: Option<&VerdictRow>, row: &VerdictRow);
}

pub trait StrangerAsk: Send + Sync {
    fn restore(&self) {}
    fn reissue(&self, _id: &str, _value: &str) {}
    fn ask(&self, target: &Target, issue: &Issue, on: &str, cards: u32);
}

pub struct Verifier {
    me: Weak<Verifier>,
    store: Arc<BotStore>,
    github: Arc<dyn GitHub>,
    judge: Arc<dyn Delegate>,
    reproducer: Arc<dyn Reproducer>,
    line: Line,
    now: Clock,
    flying: Mutex<HashMap<Key, Flight>>,
    app_login: Mutex<Option<AppLogin>>,
    app_state: Mutex<Option<AppState>>,
    stranger_ask: Mutex<Option<Arc<dyn StrangerAsk>>>,
    after: Mutex<Option<Arc<dyn AfterVerdict>>>,
}

impl Verifier {
    pub fn new(
        store: Arc<BotStore>,
        github: Arc<dyn GitHub>,
        judge: Arc<dyn Delegate>,
        reproducer: Arc<dyn Reproducer>,
        spawn: Spawn,
        now: Clock,
    ) -> Arc<Verifier> {
        Arc::new_cyclic(|me| Verifier {
            me: me.clone(),
            store,
            github,
            judge,
            reproducer,
            line: Line::new(spawn),
            now,
            flying: Mutex::new(HashMap::new()),
            app_login: Mutex::new(None),
            app_state: Mutex::new(None),
            stranger_ask: Mutex::new(None),
            after: Mutex::new(None),
        })
    }

    pub fn set_app_login(&self, login: AppLogin) {
        *lock(&self.app_login) = Some(login);
    }

    pub fn set_app_state(&self, state: AppState) {
        *lock(&self.app_state) = Some(state);
    }

    pub(crate) fn app_view(&self, target: &Target) -> AppView {
        let state = lock(&self.app_state).clone();
        state.map(|f| f(target)).unwrap_or_default()
    }

    pub(crate) fn restore_asks(&self) {
        let ask = lock(&self.stranger_ask).clone();
        if let Some(ask) = ask {
            ask.restore();
        }
    }

    fn give_back(&self, id: &str, value: &str) {
        if self.store.remember_ask(id, value).is_err() {
            return;
        }
        if let Some(ask) = lock(&self.stranger_ask).clone() {
            ask.reissue(id, value);
        }
    }

    pub fn set_stranger_ask(&self, ask: Arc<dyn StrangerAsk>) {
        *lock(&self.stranger_ask) = Some(ask);
    }

    pub fn set_after(&self, after: Arc<dyn AfterVerdict>) {
        *lock(&self.after) = Some(after);
    }

    pub(crate) fn app_login_for(&self, target: &Target) -> Option<String> {
        lock(&self.app_login).clone().and_then(|f| f(target))
    }

    pub(crate) fn trust_of_author(
        &self,
        target: &Target,
        association: &str,
        author: &str,
    ) -> Trust {
        let login = self.app_login_for(target);
        let trusted = self
            .store
            .verify_settings(&target.project)
            .map(|s| s.trusted)
            .unwrap_or_default();
        trust_of(association, author, login.as_deref(), &trusted)
    }

    fn trust(&self, target: &Target, issue: &Issue) -> &'static str {
        self.trust_of_author(target, &issue.association, &issue.author)
            .as_str()
    }

    fn rated(mut row: VerdictRow, outcome: Outcome, evidence: &Evidence) -> VerdictRow {
        row.confidence = Some(confidence(outcome, evidence).as_str().to_string());
        row
    }

    fn now(&self) -> i64 {
        (self.now)()
    }

    fn listed(&self, running_only: bool) -> Vec<Target> {
        let Ok(instances) = self.store.list_instances(None, None) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for instance in instances {
            if instance.bot != BOT || (running_only && instance.level.as_str() == OFF) {
                continue;
            }
            if running_only
                && self
                    .store
                    .paused(&instance.bot, &instance.project)
                    .unwrap_or(true)
            {
                continue;
            }
            let Ok(Some(row)) = self.store.project_repo(&instance.project) else {
                continue;
            };
            let Ok(repo) = Repo::parse(&row.repo) else {
                continue;
            };
            if !seen.insert(repo.full().to_ascii_lowercase()) {
                continue;
            }
            out.push(Target {
                project: instance.project,
                repo,
                root: row.root,
            });
        }
        out
    }

    pub fn targets(&self) -> Vec<Target> {
        self.listed(true)
    }

    pub fn pick(&self, project: Option<&str>) -> Result<Target, Refusal> {
        let mut targets = self.listed(false);
        match project {
            Some(name) => {
                let Ok(Some(row)) = self.store.project_repo(name) else {
                    return Err(Refusal::NoProject);
                };
                let repo = Repo::parse(&row.repo).map_err(|_| Refusal::NoProject)?;
                Ok(Target {
                    project: name.to_string(),
                    repo,
                    root: row.root,
                })
            }
            None => match targets.len() {
                0 => Err(Refusal::NoProject),
                1 => Ok(targets.remove(0)),
                _ => Err(Refusal::WhichProject),
            },
        }
    }

    fn row(
        &self,
        target: &Target,
        issue: &Issue,
        class: Class,
        outcome: Outcome,
        detail: &str,
    ) -> VerdictRow {
        VerdictRow {
            project: target.project.clone(),
            repo: target.repo.full(),
            number: issue.number,
            class: class.as_str().to_string(),
            outcome: outcome.as_str().to_string(),
            detail: detail.to_string(),
            duplicate_of: None,
            missing: Vec::new(),
            test: None,
            issue_hash: issue_hash(&issue.title_hash, &issue.body_hash),
            trust: Some(self.trust(target, issue).to_string()),
            confidence: Some(
                confidence(outcome, &Evidence::default())
                    .as_str()
                    .to_string(),
            ),
            posting: Default::default(),
            ran_on: None,
            created_ms: self.now(),
        }
    }

    fn ask<T>(
        &self,
        pick: &Pick,
        prompt: &str,
        cancel: &CancelToken,
        parse: impl Fn(&str) -> Result<T, ParseError>,
    ) -> Result<T, &'static str> {
        for _ in 0..2 {
            let reply = self
                .judge
                .ask(pick, prompt, cancel)
                .map_err(|_| JUDGE_FAILED)?;
            if let Ok(found) = parse(&reply) {
                return Ok(found);
            }
        }
        Err(UNPARSABLE)
    }

    pub fn verify_issue(&self, target: &Target, issue: &Issue, others: &[Candidate]) -> VerdictRow {
        self.verify_as(target, issue, others, false)
    }

    fn outsider(&self, target: &Target, issue: &Issue) -> VerdictRow {
        let on = self
            .store
            .verify_settings(&target.project)
            .map_or_else(|_| MAC.to_string(), |s| s.reproduce_on);
        let ask = lock(&self.stranger_ask).clone();
        if let Some(ask) = ask {
            let cap = settings_cap(&self.store, &target.project, "cards");
            ask.ask(target, issue, &on, cap);
        }
        self.row(target, issue, Class::Other, Outcome::NeedsMaintainer, "")
    }

    pub(crate) fn judge_pick(&self) -> Option<Pick> {
        self.judge
            .picks(ROLE)
            .into_iter()
            .find(|(tool, _, _)| may_answer_outside_text(tool))
    }

    fn verify_as(
        &self,
        target: &Target,
        issue: &Issue,
        others: &[Candidate],
        allowed: bool,
    ) -> VerdictRow {
        let cancel = self.token(&target.repo, issue.number);
        if cancel.is_cancelled() {
            return self.row(target, issue, Class::Other, Outcome::Failed, REPRO_FAILED);
        }
        if !allowed && self.trust(target, issue) == Trust::Stranger.as_str() {
            return self.outsider(target, issue);
        }
        let Some(pick) = self.judge_pick() else {
            return self.row(target, issue, Class::Other, Outcome::Failed, NO_PICK);
        };
        let prompt = classify_prompt(issue.title.expose(), issue.body.expose());
        let classified = match self.ask(&pick, &prompt, &cancel, parse_classified) {
            Ok(found) => found,
            Err(why) => return self.row(target, issue, Class::Other, Outcome::Failed, why),
        };
        match classified.class {
            Class::Bug => match self.bug(target, issue, classified, others, &pick, &cancel) {
                Some(row) => row,
                None => {
                    let on = self
                        .store
                        .verify_settings(&target.project)
                        .map_or_else(|_| MAC.to_string(), |s| s.reproduce_on);
                    self.reproduce(target, issue, on, allowed, &cancel)
                }
            },
            Class::Feature | Class::Enhancement => {
                self.fit(target, issue, classified.class, &pick, &cancel)
            }
            Class::Other => self.row(target, issue, Class::Other, Outcome::Other, ""),
        }
    }

    fn bug(
        &self,
        target: &Target,
        issue: &Issue,
        classified: Classified,
        others: &[Candidate],
        pick: &Pick,
        cancel: &CancelToken,
    ) -> Option<VerdictRow> {
        let title = issue.title.expose();
        if let Some(of) = find_duplicate(issue.number, title, others) {
            let found = others.iter().find(|c| c.number == of);
            let other = found.map(|c| c.title.as_str()).unwrap_or_default();
            let now_secs = u64::try_from(self.now() / 1000).unwrap_or(0);
            let recent = found.is_some_and(|c| duplicate_recent(now_secs, c.at_secs));
            let prompt = same_prompt(title, issue.body.expose(), other);
            let evidence = Evidence {
                duplicate_by_code: true,
                duplicate_model_agrees: found.is_some_and(|c| !c.outside)
                    && self.ask(pick, &prompt, cancel, parse_same) == Ok(true),
                duplicate_recent: recent,
                ..Evidence::default()
            };
            let mut row = self.row(target, issue, Class::Bug, Outcome::Duplicate, "");
            row.duplicate_of = Some(of);
            return Some(Self::rated(row, Outcome::Duplicate, &evidence));
        }
        if !classified.missing.is_empty() {
            let evidence = Evidence {
                missing: classified.missing.clone(),
                ..Evidence::default()
            };
            let mut row = self.row(target, issue, Class::Bug, Outcome::NeedsDetails, "");
            row.missing = classified.missing;
            return Some(Self::rated(row, Outcome::NeedsDetails, &evidence));
        }
        if !self.reproducer.ready() {
            return Some(self.row(target, issue, Class::Bug, Outcome::Unverified, ""));
        }
        None
    }

    fn reproduce(
        &self,
        target: &Target,
        issue: &Issue,
        on: String,
        pinned: bool,
        cancel: &CancelToken,
    ) -> VerdictRow {
        let title = issue.title.expose();
        let request = ReproRequest {
            pinned,
            project: target.project.clone(),
            repo: target.repo.full(),
            root: target.root.clone(),
            number: issue.number,
            title: title.to_string(),
            body: issue.body.expose().chars().take(BODY_CHARS).collect(),
            on,
        };
        if cancel.is_cancelled() {
            return self.row(target, issue, Class::Bug, Outcome::Failed, REPRO_FAILED);
        }
        match self.reproducer.reproduce(&request, cancel) {
            Ok(Ran {
                base,
                repro: Repro::Reproduced { test, how },
                on,
            }) => {
                let detail = plain(&how, DETAIL_CHARS);
                let mut row = self.row(target, issue, Class::Bug, Outcome::Reproduced, &detail);
                row.test = Some(plain(&test, TEST_CHARS));
                row.posting.base = base;
                row.ran_on = Some(plain(&on, DETAIL_CHARS));
                let evidence = Evidence {
                    failed_in_assertion: failed_in_assertion(&how),
                    ..Evidence::default()
                };
                Self::rated(row, Outcome::Reproduced, &evidence)
            }
            Ok(Ran {
                base,
                repro: Repro::NotReproduced { why },
                on,
            }) => {
                let mut row = self.row(
                    target,
                    issue,
                    Class::Bug,
                    Outcome::NotReproduced,
                    &plain(&why, DETAIL_CHARS),
                );
                row.posting.base = base;
                row.ran_on = Some(plain(&on, DETAIL_CHARS));
                row
            }
            Err(ReproError::Unavailable) => {
                self.row(target, issue, Class::Bug, Outcome::Unverified, "")
            }
            Err(ReproError::Failed | ReproError::Cancelled) => {
                self.row(target, issue, Class::Bug, Outcome::Failed, REPRO_FAILED)
            }
        }
    }

    fn fit(
        &self,
        target: &Target,
        issue: &Issue,
        class: Class,
        pick: &Pick,
        cancel: &CancelToken,
    ) -> VerdictRow {
        let Some(goals) = goals_of(&target.root) else {
            return self.row(target, issue, class, Outcome::Unverified, "");
        };
        let (title, body) = (issue.title.expose(), issue.body.expose());
        let prompt = fit_prompt(title, body, &goals);
        let parse = |reply: &str| parse_fit(reply).map(|fit| (fit, parse_sure(reply)));
        match self.ask(pick, &prompt, cancel, parse) {
            Ok((fit, sure)) => {
                let outcome = if fit.fits {
                    Outcome::Fits
                } else {
                    Outcome::NoFit
                };
                let evidence = Evidence {
                    judge_high: sure,
                    touches_protected: protected_issue(title, body),
                    never_matched: never_matched(title, &goals),
                    ..Evidence::default()
                };
                let row = self.row(target, issue, class, outcome, &fit.why);
                Self::rated(row, outcome, &evidence)
            }
            Err(why) => self.row(target, issue, class, Outcome::Failed, why),
        }
    }

    pub(crate) fn read(&self, target: &Target, number: u64) -> Result<Issue, Refusal> {
        match self.github.issue(&target.repo, number, None) {
            Ok(page) => page.fresh().ok_or(Refusal::Github),
            Err(Error::NotFound) => Err(Refusal::NotOpen),
            Err(_) => Err(Refusal::Github),
        }
    }

    pub(crate) fn fetch(&self, target: &Target, number: u64) -> Result<Issue, Refusal> {
        let issue = self.read(target, number)?;
        if !is_open_issue(&issue) {
            return Err(Refusal::NotOpen);
        }
        Ok(issue)
    }

    fn others(&self, target: &Target, own: u64) -> Option<Vec<Candidate>> {
        let repo = &target.repo;
        let open = self.github.open_issues(repo, None).ok()?.fresh()?;
        let closed = self.github.closed_issues(repo, None).ok()?.fresh()?;
        let now = u64::try_from(self.now() / 1000).unwrap_or(0);
        let cutoff = now.saturating_sub(CLOSED_WINDOW_SECS);
        let recent = closed
            .into_iter()
            .filter(|issue| timestamp(&issue.updated_at).is_ok_and(|at| at >= cutoff));
        Some(
            open.into_iter()
                .chain(recent)
                .filter(|issue| issue.number != own && !issue.is_pull_request)
                .map(|issue| Candidate {
                    number: issue.number,
                    title: issue.title.expose().to_string(),
                    at_secs: timestamp(&issue.updated_at).unwrap_or(0),
                    outside: self.trust(target, &issue) == Trust::Stranger.as_str(),
                })
                .collect(),
        )
    }

    fn judge_and_store(&self, target: &Target, issue: &Issue) -> VerdictRow {
        self.judge_as(target, issue, false)
    }

    fn judge_as(&self, target: &Target, issue: &Issue, allowed: bool) -> VerdictRow {
        let row = match self.others(target, issue.number) {
            Some(others) => self.verify_as(target, issue, &others, allowed),
            None => self.row(target, issue, Class::Other, Outcome::Failed, GITHUB_FAILED),
        };
        self.keep(target, row)
    }

    fn keep(&self, target: &Target, row: VerdictRow) -> VerdictRow {
        let before = self
            .store
            .verdict(&target.repo.full(), row.number)
            .ok()
            .flatten();
        let _ = self.store.put_verdict(&row);
        let after = lock(&self.after).clone();
        if let Some(after) = after {
            after.verdict(target, before.as_ref(), &row);
        }
        self.store
            .verdict(&target.repo.full(), row.number)
            .ok()
            .flatten()
            .unwrap_or(row)
    }

    pub fn verify_one(&self, target: &Target, number: u64) -> Result<VerdictRow, Refusal> {
        let issue = self.fetch(target, number)?;
        Ok(self.judge_and_store(target, &issue))
    }

    fn claim(&self, target: &Target, number: u64, asked: bool) -> bool {
        let mut live = lock(&self.flying);
        let key = key(&target.repo, number);
        let std::collections::hash_map::Entry::Vacant(slot) = live.entry(key) else {
            return false;
        };
        slot.insert(Flight {
            project: target.project.clone(),
            token: CancelToken::new(),
            asked,
            owed: asked,
        });
        true
    }

    fn token(&self, repo: &Repo, number: u64) -> CancelToken {
        lock(&self.flying)
            .get(&key(repo, number))
            .map(|flight| flight.token.clone())
            .unwrap_or_default()
    }

    pub(crate) fn stop(&self, project: Option<&str>) -> usize {
        let stopped: Vec<(Key, String)> = lock(&self.flying)
            .iter()
            .filter(|(_, f)| project.is_none_or(|id| id == f.project) && !f.token.is_cancelled())
            .map(|(key, f)| {
                f.token.cancel();
                (key.clone(), f.project.clone())
            })
            .collect();
        for (key, project) in &stopped {
            if let Some(job) = self.line.take(project, key) {
                job();
            }
        }
        stopped.len()
    }

    pub fn flying(&self, repo: &Repo, number: u64) -> bool {
        lock(&self.flying).contains_key(&key(repo, number))
    }

    fn release(&self, repo: &Repo, number: u64) {
        lock(&self.flying).remove(&key(repo, number));
    }

    pub(crate) fn owed(&self, project: &str, besides: u64) -> u32 {
        let live = lock(&self.flying);
        let owed = live
            .iter()
            .filter(|((_, number), f)| f.owed && f.project == project && *number != besides);
        u32::try_from(owed.count()).unwrap_or(u32::MAX)
    }

    fn move_up(&self, target: &Target, number: u64) -> bool {
        let key = key(&target.repo, number);
        let mut live = lock(&self.flying);
        let Some(flight) = live.get_mut(&key) else {
            return false;
        };
        let moved = !flight.token.is_cancelled() && self.line.move_up(&flight.project, &key);
        flight.asked |= moved;
        moved
    }

    pub fn start(&self, target: &Target, number: u64) -> Result<Place, Refusal> {
        let issue = self.fetch(target, number)?;
        self.start_issue(target, issue)
    }

    pub fn start_issue(&self, target: &Target, issue: Issue) -> Result<Place, Refusal> {
        self.dispatch(target, issue, None, None)
    }

    pub(crate) fn start_pending(
        &self,
        target: &Target,
        issue: Issue,
        watch: &mut RepoWatch,
        now: i64,
    ) -> Result<(), Refusal> {
        self.dispatch(target, issue, None, Some((watch, now)))
            .map(|_| ())
    }

    fn plan(
        &self,
        target: &Target,
        issue: &Issue,
        pending: Option<(&RepoWatch, i64)>,
        approved: bool,
    ) -> Result<Plan, Refusal> {
        let number = issue.number;
        let repo = target.repo.full();
        let settings = self
            .store
            .verify_settings(&target.project)
            .map_err(|_| Refusal::Busy)?;
        let (before, mut next, now) = match pending {
            Some((watch, now)) => (Some(watch.to_json()), watch.clone(), now),
            None => {
                let before = self.store.watch_state(&repo).map_err(|_| Refusal::Busy)?;
                let state = before
                    .as_deref()
                    .map(RepoWatch::from_json)
                    .unwrap_or_default();
                (before, state, self.now())
            }
        };
        let mut reserved = false;
        let recheck = if pending.is_some() {
            let p = next.pending.get_mut(&number).ok_or(Refusal::Busy)?;
            let revision = revision(issue);
            reserved = p.reserved && (p.revision.is_empty() || p.revision == revision);
            p.reserved = reserved;
            p.revision = revision;
            p.updated_at = issue.updated_at.clone();
            p.recheck
        } else {
            !approved
                && self
                    .store
                    .verdict(&repo, number)
                    .map_err(|_| Refusal::Busy)?
                    .is_some()
        };
        if recheck
            && !reserved
            && next.recheck_room(number, settings.cap("rechecks"), now)
                != notchling_work::github::watch::RecheckRoom::Go
        {
            return Err(Refusal::Busy);
        }
        if pending.is_some() {
            next.begin(number, now);
        } else if recheck {
            next.count_recheck(number, now);
        }
        let left = settings
            .cap("verdicts")
            .saturating_sub(self.owed(&target.project, number));
        Ok(Plan {
            before,
            next,
            now,
            cap: (!reserved).then_some(left),
        })
    }

    fn room(
        &self,
        target: &Target,
        issue: &Issue,
        ask: Option<&(String, String)>,
    ) -> Result<(), Refusal> {
        let plan = self.plan(target, issue, None, ask.is_some())?;
        let who = crate::github_watch::verdicts_key(&target.project);
        let used = self
            .store
            .quota_used(&who, "verdicts", plan.now)
            .map_err(|_| Refusal::Busy)?;
        let open = ask.is_none_or(|a| self.store.open_asks().is_ok_and(|all| all.contains(a)));
        if open && plan.cap.is_none_or(|cap| used < cap) {
            Ok(())
        } else {
            Err(Refusal::Busy)
        }
    }

    fn admit(
        &self,
        target: &Target,
        issue: &Issue,
        pending: Option<(&mut RepoWatch, i64)>,
        ask: Option<&(String, String)>,
    ) -> Result<(), Refusal> {
        let watched = pending.as_ref().map(|(watch, now)| (&**watch, *now));
        let plan = self.plan(target, issue, watched, ask.is_some())?;
        let who = crate::github_watch::verdicts_key(&target.project);
        let quota = plan.cap.map(|cap| (who.as_str(), cap, plan.now));
        let (before, next) = (plan.before.as_deref(), plan.next.to_json());
        if !self
            .store
            .commit_verification(&target.repo.full(), before, &next, quota, ask)
            .unwrap_or(false)
        {
            return Err(Refusal::Busy);
        }
        if let Some((watch, _)) = pending {
            *watch = plan.next;
        }
        if let Some(flight) = lock(&self.flying).get_mut(&key(&target.repo, issue.number)) {
            flight.owed = false;
        }
        Ok(())
    }

    fn dispatch(
        &self,
        target: &Target,
        issue: Issue,
        approval: Option<stranger::Approval>,
        pending: Option<(&mut RepoWatch, i64)>,
    ) -> Result<Place, Refusal> {
        if issue.is_pull_request || !issue.state.eq_ignore_ascii_case("open") {
            return Err(Refusal::NotOpen);
        }
        let number = issue.number;
        let asked = pending.is_none();
        if !self.claim(target, number, asked) {
            let moved = asked && approval.is_none() && self.move_up(target, number);
            return moved.then_some(Place::Queued).ok_or(Refusal::Busy);
        }
        let hold = Hold::new(self.me.clone(), &target.repo, number);
        let why = if let Some((watch, now)) = pending {
            self.admit(target, &issue, Some((&mut *watch, now)), None)?;
            let recheck = watch.pending.get(&number).is_some_and(|p| p.recheck);
            Why::Watched { recheck }
        } else {
            let ticket = approval.as_ref().and_then(|a| a.ticket.as_ref());
            self.room(target, &issue, ticket)?;
            approval.map_or(Why::Asked, |a| Why::Approved(Box::new(a)))
        };
        Ok(self.enqueue(target, issue, why, hold, |_| {}))
    }
}

struct Plan {
    before: Option<String>,
    next: RepoWatch,
    now: i64,
    cap: Option<u32>,
}

struct Hold {
    verifier: Weak<Verifier>,
    repo: Repo,
    number: u64,
}

impl Hold {
    fn new(verifier: Weak<Verifier>, repo: &Repo, number: u64) -> Hold {
        Hold {
            verifier,
            repo: repo.clone(),
            number,
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(verifier) = self.verifier.upgrade() {
            verifier.release(&self.repo, self.number);
        }
    }
}

fn is_open_issue(issue: &Issue) -> bool {
    !issue.is_pull_request && issue.state.eq_ignore_ascii_case("open")
}

fn goals_of(root: &str) -> Option<String> {
    let text = std::fs::read_to_string(Path::new(root).join(GOALS_FILE)).ok()?;
    let goals: String = text.chars().take(GOALS_CHARS).collect();
    (!goals.trim().is_empty()).then_some(goals)
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "verify_tests.rs"]
pub mod tests;

#[path = "verify_line.rs"]
mod line;

#[path = "verify_turn.rs"]
pub(crate) mod turn;

#[path = "verify_comments.rs"]
mod comments;

#[path = "verify_stranger.rs"]
pub mod stranger;

#[path = "verify_post.rs"]
pub mod post;

#[path = "verify_head.rs"]
pub mod head;
