use crate::bots_loop::Sweep;
use crate::bots_verify::{Target, Verifier, BOT};
use notchling_engine::bots::verify::{issue_hash, Outcome};
use notchling_engine::bots::verify_settings::VerifySettings;
use notchling_engine::bots::BotStore;
use notchling_engine::github::watch::{every_ms, Event, EventKind, Failure, RepoWatch, DAY_MS};
use notchling_engine::github::{GitHub, Issue, Page};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

pub const TICK_MS: i64 = 60_000;
pub const SEEN_MAX: usize = 4_096;
const RECHECK: [Outcome; 3] = [
    Outcome::NeedsDetails,
    Outcome::NotReproduced,
    Outcome::Failed,
];

pub trait WatchNotices: Send + Sync {
    fn signed_out(&self, project: &str, repo: &str);
    fn slowed(&self, project: &str, repo: &str);
    fn capped(&self, project: &str, repo: &str);
}

pub struct NoNotices;

impl WatchNotices for NoNotices {
    fn signed_out(&self, _project: &str, _repo: &str) {}
    fn slowed(&self, _project: &str, _repo: &str) {}
    fn capped(&self, _project: &str, _repo: &str) {}
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    pub asked: usize,
    pub not_modified: usize,
    pub events: Vec<String>,
    pub started: Vec<(String, u64)>,
}

pub struct GithubWatch {
    store: Arc<BotStore>,
    github: Arc<dyn GitHub>,
    verifier: Arc<Verifier>,
    notices: Arc<dyn WatchNotices>,
    seen: Mutex<HashSet<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl GithubWatch {
    pub fn new(
        store: Arc<BotStore>,
        github: Arc<dyn GitHub>,
        verifier: Arc<Verifier>,
        notices: Arc<dyn WatchNotices>,
    ) -> Arc<GithubWatch> {
        Arc::new(GithubWatch {
            store,
            github,
            verifier,
            notices,
            seen: Mutex::new(HashSet::new()),
        })
    }

    fn first_time(&self, key: String) -> bool {
        let mut seen = lock(&self.seen);
        if seen.len() >= SEEN_MAX {
            seen.clear();
        }
        seen.insert(key)
    }

    fn verdicts_today(&self, project: &str, now_ms: i64) -> u32 {
        self.store
            .latest_verdicts(project, 1_000)
            .map(|rows| {
                rows.iter()
                    .filter(|r| r.created_ms > now_ms - DAY_MS)
                    .count()
            })
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    }

    fn wanted(&self, target: &Target, event: &Event, issue: &Issue) -> bool {
        let Ok(found) = self.store.verdict(&target.repo.full(), event.number) else {
            return false;
        };
        let Some(before) = found else {
            return true;
        };
        if event.kind == EventKind::IssueNew {
            return false;
        }
        let again = Outcome::parse(&before.outcome).is_some_and(|o| RECHECK.contains(&o));
        again && before.issue_hash != issue_hash(&issue.title_hash, &issue.body_hash)
    }

    pub fn tick(&self, now_ms: i64) -> Tick {
        let mut tick = Tick::default();
        for target in self.verifier.targets() {
            self.tick_repo(&target, now_ms, &mut tick);
        }
        tick
    }

    fn tick_repo(&self, target: &Target, now_ms: i64, tick: &mut Tick) {
        let repo = target.repo.full();
        let mut watch = self
            .store
            .watch_state(&repo)
            .ok()
            .flatten()
            .map(|text| RepoWatch::from_json(&text))
            .unwrap_or_default();
        if !watch.due(now_ms) {
            return;
        }
        let every = every_ms(None);
        tick.asked += 1;
        let page =
            self.github
                .issues_since(&target.repo, watch.since.as_deref(), watch.etag.as_ref());
        match page {
            Ok(Page::NotModified { .. }) => {
                tick.not_modified += 1;
                watch.not_modified(now_ms, every);
            }
            Ok(Page::Fresh { value, etag, .. }) => {
                let events = watch.fresh(&repo, &value, etag, now_ms, every);
                self.dispatch(target, &events, &value, now_ms, tick);
            }
            Err(error) => match watch.failed(&error, now_ms, every) {
                Failure::SignedOut { notice: true } => {
                    self.notices.signed_out(&target.project, &repo)
                }
                Failure::Backoff { notice: true } => self.notices.slowed(&target.project, &repo),
                _ => {}
            },
        }
        let _ = self.store.put_watch_state(&repo, &watch.to_json());
    }

    fn dispatch(
        &self,
        target: &Target,
        events: &[Event],
        issues: &[Issue],
        now_ms: i64,
        tick: &mut Tick,
    ) {
        let settings = self
            .store
            .verify_settings(&target.project)
            .unwrap_or_else(|_| VerifySettings::default());
        let mut room = settings
            .cap("verdicts")
            .saturating_sub(self.verdicts_today(&target.project, now_ms));
        let mut told = false;
        for event in events {
            if !self.first_time(event.key()) {
                continue;
            }
            tick.events.push(event.key());
            let Some(issue) = issues.iter().find(|i| i.number == event.number) else {
                continue;
            };
            if !self.wanted(target, event, issue) {
                continue;
            }
            if room == 0 {
                if !told {
                    self.notices.capped(&target.project, &target.repo.full());
                    told = true;
                }
                continue;
            }
            if self.verifier.start_issue(target, issue.clone()).is_ok() {
                room -= 1;
                tick.started.push((target.repo.full(), issue.number));
            }
        }
    }
}

impl Sweep for GithubWatch {
    fn sweep(&self, now_ms: i64) {
        if self
            .store
            .list_instances(None, None)
            .is_ok_and(|all| all.iter().any(|i| i.bot == BOT))
        {
            self.tick(now_ms);
        }
    }

    fn every_ms(&self) -> i64 {
        TICK_MS
    }
}

#[path = "github_read.rs"]
pub mod read;

#[cfg(test)]
#[path = "github_watch_tests.rs"]
mod tests;
