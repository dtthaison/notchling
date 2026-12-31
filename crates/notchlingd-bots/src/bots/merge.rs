use crate::bots_loop::Sweep;
use crate::bots_publish_config::app_login;
use crate::bots_reviews::shown;
use crate::inbox_ops::{InboxOps, Responder, Why};
use notchling_engine::forge::github::{pull_url, CLI as FORGE_CLI};
use notchling_engine::forge::{Forge as PullWrites, ForgeError, RepoId};
use notchling_engine::inbox::{
    outcome, Action, ActionId, Item, Kind, Outcome, OutcomeState, State,
};
use notchling_locale as t;
use notchling_work::bots::BotStore;
use notchling_work::delivery::config::{self, State as ConfigState};
use notchling_work::github::{passes, CheckSummary, Error, GitHub, Pull, Repo, Required};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const ID_PREFIX: &str = "pr-merge:";
pub const EVERY_MS: i64 = 120_000;
const SECOND_LOOK_MS: i64 = 60_000;
const SHOWN_MAX: usize = 10;
const TITLE_CHARS: usize = 120;
const WHY_CHARS: usize = 200;
const CHECK_CHARS: usize = 40;
const CHECKS_NAMED: usize = 3;
pub const WRITE_SECS: u64 = 120;
const OTHER_BOTS: [&str; 4] = ["dependabot", "renovate", "github-actions", "copilot"];
const AUTO_OFF: [&str; 2] = ["auto merge is not allowed", "clean status"];

#[path = "merge_verdict.rs"]
mod verdict;
pub use verdict::Checks;
use verdict::{Demands, Known, Quiet, Reports, Says, Told, Verdict, RUNNING_MS};

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

pub fn thread_spawn() -> Spawn {
    Arc::new(|job| {
        let _ = std::thread::Builder::new()
            .name("bots-merge".to_string())
            .spawn(job);
    })
}

pub trait Forge: Send + Sync {
    fn pulls(&self, repo: &Repo) -> Result<Vec<Pull>, Error>;
    fn files(&self, repo: &Repo, number: u64) -> Result<u64, Error>;
    fn checks(&self, repo: &Repo, sha: &str) -> Result<CheckSummary, Error>;
    fn required(&self, repo: &Repo, branch: &str) -> Result<Required, Error>;
    fn enforced(&self, repo: &Repo, branch: &str) -> Result<Required, Error>;
    fn statuses(&self, repo: &Repo, sha: &str) -> Result<Reports, Error>;
}

pub struct GhForge {
    github: Arc<dyn GitHub>,
}

impl GhForge {
    pub fn new(github: Arc<dyn GitHub>) -> GhForge {
        GhForge { github }
    }
}

const NO_REPLY: Error = Error::Unavailable("no reply from gh");

impl Forge for GhForge {
    fn pulls(&self, repo: &Repo) -> Result<Vec<Pull>, Error> {
        self.github.open_pulls(repo, None)?.fresh().ok_or(NO_REPLY)
    }

    fn files(&self, repo: &Repo, number: u64) -> Result<u64, Error> {
        let files = self
            .github
            .pull_files(repo, number, None)?
            .fresh()
            .ok_or(NO_REPLY)?;
        Ok(files.len() as u64)
    }

    fn checks(&self, repo: &Repo, sha: &str) -> Result<CheckSummary, Error> {
        self.github
            .check_runs(repo, sha, None)?
            .fresh()
            .ok_or(NO_REPLY)
    }

    fn required(&self, repo: &Repo, branch: &str) -> Result<Required, Error> {
        let text = self.github.file_at(repo, config::FILE, branch)?;
        let loaded = config::load(text.as_deref());
        Ok(Required {
            complete: loaded.state != ConfigState::Broken,
            names: match loaded.state {
                ConfigState::Valid => loaded.config.checks.pr,
                ConfigState::Missing | ConfigState::Broken => Vec::new(),
            },
        })
    }

    fn enforced(&self, repo: &Repo, branch: &str) -> Result<Required, Error> {
        self.github.required_checks(repo, branch)
    }

    fn statuses(&self, repo: &Repo, sha: &str) -> Result<Reports, Error> {
        self.github.commit_statuses(repo, sha)
    }
}

pub fn opened_by_app(author: &str, login: Option<&str>) -> bool {
    let bare = |name: &str| {
        name.strip_suffix("[bot]")
            .unwrap_or(name)
            .to_ascii_lowercase()
    };
    if !author.ends_with("[bot]") {
        return false;
    }
    match login {
        Some(login) => bare(author) == bare(login),
        None => !OTHER_BOTS.contains(&bare(author).as_str()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub head: String,
    pub files: u64,
    pub checks: Checks,
    pub says: Says,
    pub unmet: Vec<String>,
}

impl Card {
    pub fn url(&self) -> String {
        pull_url(&self.repo, self.number)
    }

    fn named(&self) -> String {
        let named: Vec<String> = self
            .unmet
            .iter()
            .take(CHECKS_NAMED)
            .map(|name| shown(name, CHECK_CHARS))
            .collect();
        named.join(", ")
    }

    fn checks_words(&self) -> String {
        match self.says {
            Says::NotPassedYet => t::bots::merge_checks_waiting(&self.named()),
            Says::FailedAfterApproval => t::bots::merge_checks_failed(&self.named()),
            Says::NoneReported => t::bots::merge_checks_none().to_string(),
            Says::NotAllReported => t::bots::merge_checks_partial().to_string(),
            Says::CannotTell => t::bots::merge_checks_unsure().to_string(),
            Says::Passing => t::bots::merge_checks_passing().to_string(),
        }
    }

    pub fn item(&self, id: &str, created_ms: i64) -> Item {
        let files = t::bots::merge_files(self.files);
        let detail = t::bots::merge_detail(&self.repo, &self.checks_words(), &files);
        let failed = self.says == Says::FailedAfterApproval;
        let action = |id, label: &str, primary| Action {
            id,
            label: label.to_string(),
            primary,
        };
        let actions = if failed {
            vec![
                action(ActionId::Open, t::bots::merge_open(), true),
                action(ActionId::Done, t::inbox::decided_done(), false),
            ]
        } else {
            vec![
                action(ActionId::Done, t::bots::merge_approve(), true),
                action(ActionId::Open, t::bots::merge_open(), false),
            ]
        };
        let number = self.number.to_string();
        Item {
            id: id.to_string(),
            kind: Kind::Notice,
            title: if failed {
                t::bots::merge_failed_title(&number, &self.title)
            } else {
                t::bots::merge_title(&number, &self.title)
            },
            detail,
            created_ms,
            actions,
            state: State::Open,
            open: Some(json!({
                "url": self.url(),
                "pr": {"repo": self.repo, "number": self.number, "head": self.head,
                       "checks": self.checks.word()}
            })),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Open,
    Working,
    Queued,
}

struct Tracked {
    id: String,
    head: String,
    base: String,
    phase: Phase,
    created: i64,
    item: Item,
    quiet: Quiet,
    last: Checks,
    last_since: i64,
    steady: bool,
    named: Vec<String>,
    says_passing: bool,
    passed: bool,
    failed: Option<Outcome>,
    seen: bool,
    red: Vec<String>,
    back: bool,
    moved: bool,
}

impl Tracked {
    fn new(key: &Key, head: &str, now: i64) -> Tracked {
        Tracked {
            id: format!("{ID_PREFIX}{}#{}:{head}", key.0, key.1),
            head: head.to_string(),
            base: String::new(),
            phase: Phase::Waiting,
            created: now,
            item: Item::default(),
            quiet: Quiet::from(now),
            last: Checks::Running,
            last_since: now,
            steady: false,
            named: Vec::new(),
            says_passing: false,
            passed: false,
            failed: None,
            seen: false,
            red: Vec::new(),
            back: false,
            moved: false,
        }
    }

    fn awaits(&self, head: &str) -> bool {
        self.phase == Phase::Queued && self.head == head && !self.back
    }

    fn left_alone(&self, head: &str) -> bool {
        match self.phase {
            Phase::Working => true,
            Phase::Queued => self.head == head,
            Phase::Waiting | Phase::Open => false,
        }
    }

    fn told(&self) -> Told {
        Told {
            open: self.phase == Phase::Open,
            named: self.named.clone(),
        }
    }

    fn look(&mut self, checks: Checks, at: i64) {
        if self.last != checks {
            self.last = checks;
            self.last_since = at;
        }
        self.steady = at - self.last_since >= SECOND_LOOK_MS;
    }

    fn settled(&self) -> bool {
        let passing = self.last == Checks::Passing;
        let open = self.phase == Phase::Open;
        self.steady || (passing && self.passed) || (open && (!passing || self.says_passing))
    }
}

struct Look {
    head: String,
    base: String,
    quiet: Quiet,
    said_passing: bool,
}

struct Judged {
    known: Known,
    verdict: Verdict,
    quiet: Quiet,
}

type Key = (String, u64);

#[derive(Clone, Debug)]
pub struct Target {
    pub project: String,
    pub repo: Repo,
    pub login: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NoProject,
    WhichProject,
    NoPull,
    NotApp,
    Draft,
    Failing(Vec<String>),
    Github,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Ready {
    pub id: String,
    pub number: u64,
    pub checks: Checks,
    pub project: String,
}

struct Shown {
    id: String,
    checks: Checks,
    failing: Vec<String>,
}

type Lists = HashMap<String, Result<Demands, Error>>;

pub struct MergeCards {
    me: Weak<MergeCards>,
    store: Arc<BotStore>,
    inbox: Arc<InboxOps>,
    forge: Arc<dyn Forge>,
    writes: Arc<dyn PullWrites>,
    spawn: Spawn,
    now: Clock,
    tracked: Mutex<HashMap<Key, Tracked>>,
    adopted: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct MergeResponder {
    cards: Weak<MergeCards>,
    why: Why,
}

impl Responder for MergeResponder {
    fn answered(&self, item: &Item, action: ActionId) -> bool {
        if action != ActionId::Done {
            return false;
        }
        let Some(cards) = self.cards.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        self.why
            .done_or(cards.start(&item.id), t::inbox::refused_merge())
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

impl MergeCards {
    pub fn new(
        store: Arc<BotStore>,
        inbox: Arc<InboxOps>,
        forge: Arc<dyn Forge>,
        writes: Arc<dyn PullWrites>,
        spawn: Spawn,
        now: Clock,
    ) -> Arc<MergeCards> {
        Arc::new_cyclic(|me| MergeCards {
            me: me.clone(),
            store,
            inbox,
            forge,
            writes,
            spawn,
            now,
            tracked: Mutex::new(HashMap::new()),
            adopted: AtomicBool::new(false),
        })
    }

    fn now(&self) -> i64 {
        (self.now)()
    }

    pub fn targets(&self) -> Vec<Target> {
        let Ok(instances) = self.store.list_instances(None, None) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for instance in instances {
            let Ok(Some(row)) = self.store.project_repo(&instance.project) else {
                continue;
            };
            let Ok(repo) = Repo::parse(&row.repo) else {
                continue;
            };
            if !seen.insert(repo.full()) {
                continue;
            }
            out.push(Target {
                project: instance.project,
                repo,
                login: app_login(Path::new(&row.root)),
            });
        }
        out
    }

    fn pick(&self, project: Option<&str>) -> Result<Target, Refusal> {
        let mut targets = self.targets();
        match project {
            Some(name) => targets
                .into_iter()
                .find(|target| target.project == name)
                .ok_or(Refusal::NoProject),
            None => match targets.len() {
                0 => Err(Refusal::NoProject),
                1 => Ok(targets.remove(0)),
                _ => Err(Refusal::WhichProject),
            },
        }
    }

    fn adopt(&self) {
        if self.adopted.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut tracked = lock(&self.tracked);
        let mut cards = self.inbox.items();
        cards.retain(|item| item.id.starts_with(ID_PREFIX));
        cards.sort_by_key(|item| (item.state == State::Open, item.created_ms));
        for item in cards {
            let Some(pr) = item.open.as_ref().and_then(|open| open.get("pr")) else {
                continue;
            };
            let (Some(repo), Some(number), Some(head)) = (
                pr.get("repo").and_then(Value::as_str),
                pr.get("number").and_then(Value::as_u64),
                pr.get("head").and_then(Value::as_str),
            ) else {
                continue;
            };
            let word = pr.get("checks").and_then(Value::as_str);
            let back = word == Some(Checks::Failing.word());
            let applied = item
                .outcome
                .as_ref()
                .is_some_and(|outcome| outcome.state == OutcomeState::Applied);
            let approved = back || (item.state != State::Open && applied);
            if item.state != State::Open && !approved {
                continue;
            }
            let key = (repo.to_string(), number);
            let mut entry = Tracked::new(&key, head, item.created_ms);
            entry.id = item.id.clone();
            if approved {
                entry.phase = Phase::Queued;
                entry.back = back;
                tracked.insert(key, entry);
                continue;
            }
            entry.phase = Phase::Open;
            entry.says_passing = word == Some(Checks::Passing.word());
            entry.passed = entry.says_passing;
            entry.quiet = Quiet::from(match entry.says_passing {
                true => self.now(),
                false => item.created_ms.saturating_sub(RUNNING_MS),
            });
            entry.failed = item
                .outcome
                .filter(|outcome| outcome.state == OutcomeState::Failed);
            tracked.insert(key, entry);
        }
    }

    pub fn refresh(&self) {
        self.adopt();
        for target in self.targets() {
            self.refresh_repo(&target);
        }
    }

    fn refresh_repo(&self, target: &Target) {
        let Ok(pulls) = self.forge.pulls(&target.repo) else {
            return;
        };
        let eligible: Vec<&Pull> = pulls
            .iter()
            .filter(|p| !p.is_draft && opened_by_app(&p.author, target.login.as_deref()))
            .collect();
        let mut lists = Lists::new();
        for pull in &eligible {
            let key: Key = (target.repo.full(), pull.number);
            let (left_alone, awaits) = lock(&self.tracked)
                .get(&key)
                .map_or((false, false), |held| {
                    (held.left_alone(&pull.head_sha), held.awaits(&pull.head_sha))
                });
            if awaits {
                let _ = self.watch_approved(&target.repo, pull, &mut lists);
            } else if !left_alone {
                let _ = self.show(&target.repo, pull, false, &mut lists);
            }
        }
        let open: HashSet<u64> = eligible.iter().map(|p| p.number).collect();
        self.close_gone(&target.repo.full(), &open);
    }

    fn close_gone(&self, repo: &str, open: &HashSet<u64>) {
        let gone: Vec<Tracked> = {
            let mut tracked = lock(&self.tracked);
            let keys: Vec<Key> = tracked
                .keys()
                .filter(|(name, number)| name == repo && !open.contains(number))
                .cloned()
                .collect();
            keys.iter().filter_map(|key| tracked.remove(key)).collect()
        };
        for entry in &gone {
            self.drop_card(&entry.id);
        }
    }

    fn drop_card(&self, id: &str) {
        let open = self.inbox.own_item(id);
        if open.is_some_and(|item| item.state == State::Open) {
            self.inbox.remove(id);
        }
    }

    fn watch_approved(&self, repo: &Repo, pull: &Pull, lists: &mut Lists) -> Result<(), Error> {
        let key: Key = (repo.full(), pull.number);
        let at = (pull.head_sha.as_str(), pull.base_ref.as_str());
        let quiet = Quiet::from(self.now());
        let known = self
            .judge(repo, at, (&quiet, &Told::default()), lists)?
            .known;
        let went_red: Vec<String> = {
            let mut tracked = lock(&self.tracked);
            let held = tracked.get_mut(&key).filter(|t| t.awaits(&pull.head_sha));
            let Some(entry) = held else {
                return Ok(());
            };
            let fresh = known.red.iter().filter(|name| !entry.red.contains(name));
            let fresh = fresh.cloned().collect();
            if !known.cut() {
                entry.red.retain(|name| known.red.contains(name));
            }
            fresh
        };
        if went_red.is_empty() {
            return Ok(());
        }
        let card = Card {
            repo: repo.full(),
            number: pull.number,
            title: shown(pull.title.expose(), TITLE_CHARS),
            head: pull.head_sha.clone(),
            files: self.forge.files(repo, pull.number)?,
            checks: Checks::Failing,
            says: Says::FailedAfterApproval,
            unmet: went_red,
        };
        let mut tracked = lock(&self.tracked);
        if let Some(entry) = tracked.get_mut(&key).filter(|t| t.awaits(&pull.head_sha)) {
            entry.back = true;
            self.inbox.remove(&entry.id);
            self.inbox.raise(card.item(&entry.id, self.now()), None);
        }
        Ok(())
    }

    fn demands(&self, repo: &Repo, base: &str, lists: &mut Lists) -> Result<Demands, Error> {
        lists
            .entry(base.to_string())
            .or_insert_with(|| {
                let listed = unless_it_passes(self.forge.required(repo, base))?;
                let enforced = unless_it_passes(self.forge.enforced(repo, base))?;
                Ok(Demands::of(
                    listed.unwrap_or_default(),
                    enforced.unwrap_or_default(),
                ))
            })
            .clone()
    }

    fn judge(
        &self,
        repo: &Repo,
        (head, base): (&str, &str),
        (quiet, told): (&Quiet, &Told),
        lists: &mut Lists,
    ) -> Result<Judged, Error> {
        let summary = self.forge.checks(repo, head)?;
        let demands = self.demands(repo, base, lists)?;
        let statuses = if demands.needs_statuses(&summary) {
            unless_it_passes(self.forge.statuses(repo, head))?
        } else {
            Some(Reports::new())
        };
        let known = Known::of(&summary, statuses, &demands);
        let now = self.now();
        let quiet = quiet.after(&known, now);
        Ok(Judged {
            verdict: known.verdict(quiet.for_ms(now), told),
            known,
            quiet,
        })
    }

    fn show(
        &self,
        repo: &Repo,
        pull: &Pull,
        again: bool,
        lists: &mut Lists,
    ) -> Result<Shown, Error> {
        let key: Key = (repo.full(), pull.number);
        let started = self.now();
        let (quiet, told) = lock(&self.tracked)
            .get(&key)
            .filter(|t| t.head == pull.head_sha)
            .map_or_else(
                || (Quiet::from(started), Told::default()),
                |t| (t.quiet.clone(), t.told()),
            );
        let at = (pull.head_sha.as_str(), pull.base_ref.as_str());
        let Judged {
            known,
            verdict,
            quiet,
        } = self.judge(repo, at, (&quiet, &told), lists)?;
        let checks = verdict.checks;
        let card = match verdict.card {
            Some(says) => Some(Card {
                repo: repo.full(),
                number: pull.number,
                title: shown(pull.title.expose(), TITLE_CHARS),
                head: pull.head_sha.clone(),
                files: self.forge.files(repo, pull.number)?,
                checks,
                says,
                unmet: known.unmet,
            }),
            None => None,
        };
        let failing = known.failing;
        let answer = |id: String| Shown {
            id,
            checks,
            failing,
        };

        let mut tracked = lock(&self.tracked);
        let mut entry = match tracked.remove(&key) {
            Some(held) if held.left_alone(&pull.head_sha) => {
                let id = held.id.clone();
                tracked.insert(key, held);
                return Ok(answer(id));
            }
            Some(held) if held.head == pull.head_sha => held,
            held => {
                let mut next = Tracked::new(&key, &pull.head_sha, self.now());
                if let Some(old) = held {
                    self.drop_card(&old.id);
                    next.failed = old.failed.filter(|_| old.moved);
                }
                next
            }
        };
        entry.red = known.red;
        entry.base = pull.base_ref.clone();
        entry.quiet = quiet;
        entry.look(checks, started);
        let open = entry.phase == Phase::Open;
        match card {
            Some(card) if entry.settled() => {
                let room = tracked
                    .iter()
                    .filter(|((name, _), t)| *name == key.0 && t.phase == Phase::Open)
                    .count()
                    < SHOWN_MAX;
                if open || again || room {
                    entry.says_passing = checks == Checks::Passing;
                    entry.passed |= entry.says_passing;
                    entry.named = known.pending;
                    let item = card.item(&entry.id, entry.created);
                    self.raise(&mut entry, item);
                }
            }
            None if open => self.take_back(&mut entry),
            _ => {}
        }
        let id = entry.id.clone();
        tracked.insert(key, entry);
        Ok(answer(id))
    }

    fn take_back(&self, entry: &mut Tracked) {
        entry.seen = self.inbox.own_item(&entry.id).is_some_and(|item| item.seen);
        self.inbox.remove(&entry.id);
        entry.phase = Phase::Waiting;
        entry.item = Item::default();
    }

    fn raise(&self, entry: &mut Tracked, mut item: Item) {
        let held = self.inbox.own_item(&entry.id);
        let allowed = held.as_ref().is_some_and(|item| {
            item.state != State::Open
                && item
                    .outcome
                    .as_ref()
                    .is_some_and(|outcome| outcome.state == OutcomeState::Applied)
        });
        if allowed {
            entry.phase = Phase::Queued;
            return;
        }
        if entry.phase != Phase::Open {
            entry.created = self.now();
        }
        item.created_ms = entry.created;
        item.outcome = entry.failed.clone();
        if entry.phase == Phase::Open && entry.item == item && held.is_some() {
            return;
        }
        let mut raised = item.clone();
        raised.seen = match &held {
            Some(held) if held.state == State::Open => held.seen,
            Some(_) => {
                self.inbox.remove(&entry.id);
                false
            }
            None => entry.seen,
        };
        entry.item = item;
        entry.phase = Phase::Open;
        self.inbox.raise(
            raised,
            Some(Arc::new(MergeResponder {
                cards: self.me.clone(),
                why: Why::default(),
            })),
        );
    }

    pub fn ready(&self, project: Option<&str>, number: u64) -> Result<Ready, Refusal> {
        let target = self.pick(project)?;
        let pulls = self
            .forge
            .pulls(&target.repo)
            .map_err(|_| Refusal::Github)?;
        let pull = pulls
            .iter()
            .find(|p| p.number == number)
            .ok_or(Refusal::NoPull)?;
        if !opened_by_app(&pull.author, target.login.as_deref()) {
            return Err(Refusal::NotApp);
        }
        if pull.is_draft {
            return Err(Refusal::Draft);
        }
        let shown = self
            .show(&target.repo, pull, true, &mut Lists::new())
            .map_err(|_| Refusal::Github)?;
        if shown.checks == Checks::Failing {
            return Err(Refusal::Failing(shown.failing));
        }
        Ok(Ready {
            id: shown.id,
            number,
            checks: shown.checks,
            project: target.project,
        })
    }

    fn start(&self, id: &str) -> bool {
        let work = {
            let mut tracked = lock(&self.tracked);
            let found = tracked.iter_mut().find(|(_, t)| {
                t.id == id
                    && t.phase == Phase::Open
                    && t.item.actions.iter().any(|a| a.id == ActionId::Done)
            });
            let Some((key, entry)) = found else {
                return false;
            };
            entry.phase = Phase::Working;
            let look = Look {
                head: entry.head.clone(),
                base: entry.base.clone(),
                quiet: entry.quiet.clone(),
                said_passing: entry.says_passing,
            };
            (key.clone(), look)
        };
        let me = self.me.clone();
        let id = id.to_string();
        (self.spawn)(Box::new(move || {
            if let Some(cards) = me.upgrade() {
                cards.merge(&work.0, &id, &work.1);
            }
        }));
        true
    }

    fn merge(&self, key: &Key, id: &str, look: &Look) {
        self.inbox
            .set_outcome(id, outcome(OutcomeState::Applying, None, self.now()));
        let result = self.approve_and_merge(&key.0, key.1, look);
        let moved = result.is_err() && self.head_moved(key, &look.head);
        let mut tracked = lock(&self.tracked);
        let entry = tracked.get_mut(key).filter(|entry| entry.id == id);
        let done = match result {
            Ok(()) => {
                if let Some(entry) = entry {
                    entry.phase = Phase::Queued;
                }
                outcome(OutcomeState::Applied, None, self.now())
            }
            Err(why) => {
                let failed = outcome(OutcomeState::Failed, Some(&why), self.now());
                if let Some(entry) = entry {
                    entry.failed = Some(failed.clone());
                    entry.phase = Phase::Waiting;
                    entry.moved = moved;
                    if !moved {
                        let item = entry.item.clone();
                        self.raise(entry, item);
                        return;
                    }
                }
                failed
            }
        };
        drop(tracked);
        self.inbox.set_outcome(id, done);
    }

    fn head_moved(&self, (repo, number): &Key, head: &str) -> bool {
        Repo::parse(repo)
            .ok()
            .and_then(|repo| self.forge.pulls(&repo).ok())
            .is_some_and(|pulls| {
                pulls
                    .iter()
                    .any(|pull| pull.number == *number && pull.head_sha != head)
            })
    }

    fn approve_and_merge(&self, repo: &str, number: u64, look: &Look) -> Result<(), String> {
        let id = RepoId::from_slug(repo).map_err(|e| why(&e))?;
        self.writes.approve_pull(&id, number).map_err(|e| why(&e))?;
        let queued = match self
            .writes
            .merge_pull_by_user(&id, number, &look.head, true)
        {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        let said = queued.message.to_ascii_lowercase();
        if !AUTO_OFF.iter().any(|text| said.contains(text)) {
            return Err(why(&queued));
        }
        let allowed = Repo::parse(repo).ok().is_some_and(|repo| {
            let at = (look.head.as_str(), look.base.as_str());
            self.judge(
                &repo,
                at,
                (&look.quiet, &Told::default()),
                &mut Lists::new(),
            )
            .is_ok_and(|now| now.verdict.plain.allows(look.said_passing))
        });
        if !allowed {
            return Err(why(&queued));
        }
        self.writes
            .merge_pull_by_user(&id, number, &look.head, false)
            .map_err(|e| why(&e))
    }
}

fn unless_it_passes<T>(read: Result<T, Error>) -> Result<Option<T>, Error> {
    match read {
        Err(error) if passes(&error) => Err(error),
        read => Ok(read.ok()),
    }
}

fn why(error: &ForgeError) -> String {
    match error.message.trim() {
        "timed out" => format!("{FORGE_CLI} timed out"),
        message => message
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(|line| shown(line, WHY_CHARS))
            .unwrap_or_else(|| format!("{FORGE_CLI} failed")),
    }
}

impl Sweep for MergeCards {
    fn sweep(&self, _now_ms: i64) {
        self.refresh();
    }

    fn every_ms(&self) -> i64 {
        EVERY_MS
    }
}

#[cfg(test)]
#[path = "merge_tests.rs"]
pub(crate) mod tests;
