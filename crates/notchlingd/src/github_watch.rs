use crate::bots_loop::Sweep;
use crate::bots_verify::{Refusal, Target, Verifier, BOT};
use notchling_engine::bots::verify::{issue_hash, Outcome};
use notchling_engine::bots::verify_settings::VerifySettings;
use notchling_engine::bots::BotStore;
use notchling_engine::github::watch::{
    every_ms, Event, EventKind, Failure, RecheckRoom, RepoWatch,
};
use notchling_engine::github::{GitHub, Issue, Page};
use std::sync::Arc;

pub const TICK_MS: i64 = 60_000;
pub const VERDICTS: &str = "verdicts";
pub const RECHECKS: &str = "rechecks";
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Skip,
    New,
    Recheck,
}

pub struct GithubWatch {
    store: Arc<BotStore>,
    github: Arc<dyn GitHub>,
    verifier: Arc<Verifier>,
    notices: Arc<dyn WatchNotices>,
}

pub fn verdicts_key(project: &str) -> String {
    format!("{VERDICTS}:{project}")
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
        })
    }

    fn want(&self, target: &Target, event: &Event, issue: &Issue) -> Want {
        let Ok(found) = self.store.verdict(&target.repo.full(), event.number) else {
            return Want::New;
        };
        let Some(before) = found else {
            return Want::New;
        };
        if event.kind == EventKind::IssueNew {
            return Want::Skip;
        }
        let again = Outcome::parse(&before.outcome).is_some_and(|o| RECHECK.contains(&o));
        if again && before.issue_hash != issue_hash(&issue.title_hash, &issue.body_hash) {
            Want::Recheck
        } else {
            Want::Skip
        }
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
                self.drain(target, &mut watch, &[], now_ms, tick);
            }
            Ok(Page::Fresh { value, etag, .. }) => {
                let events = watch.fresh(&repo, &value, etag, now_ms, every);
                self.sort(target, &mut watch, &events, &value, tick);
                self.drain(target, &mut watch, &value, now_ms, tick);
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

    fn sort(
        &self,
        target: &Target,
        watch: &mut RepoWatch,
        events: &[Event],
        issues: &[Issue],
        tick: &mut Tick,
    ) {
        for event in events {
            tick.events.push(event.key());
            let Some(issue) = issues.iter().find(|i| i.number == event.number) else {
                continue;
            };
            match self.want(target, event, issue) {
                Want::Skip => watch.skip(event),
                Want::New => watch.queue(event, false),
                Want::Recheck => watch.queue(event, true),
            }
        }
    }

    fn settle(&self, target: &Target, watch: &mut RepoWatch) {
        let repo = target.repo.full();
        let started: Vec<(u64, i64)> = watch
            .pending
            .iter()
            .filter_map(|(number, p)| p.started_ms.map(|at| (*number, at)))
            .collect();
        for (number, at) in started {
            if self.verifier.flying(&target.repo, number) {
                continue;
            }
            let done = self
                .store
                .verdict(&repo, number)
                .ok()
                .flatten()
                .is_some_and(|row| row.created_ms >= at);
            if done {
                watch.settle(number);
            } else if let Some(pending) = watch.pending.get_mut(&number) {
                pending.started_ms = None;
            }
        }
    }

    fn drain(
        &self,
        target: &Target,
        watch: &mut RepoWatch,
        issues: &[Issue],
        now_ms: i64,
        tick: &mut Tick,
    ) {
        self.settle(target, watch);
        let settings = self
            .store
            .verify_settings(&target.project)
            .unwrap_or_else(|_| VerifySettings::default());
        let who = verdicts_key(&target.project);
        let cap = settings.cap(VERDICTS);
        let waiting: Vec<(u64, bool)> = watch
            .pending
            .iter()
            .filter(|(_, p)| p.started_ms.is_none())
            .map(|(number, p)| (*number, p.recheck))
            .collect();
        for (number, recheck) in waiting {
            if recheck {
                match watch.recheck_room(number, settings.cap(RECHECKS), now_ms) {
                    RecheckRoom::Go => {}
                    RecheckRoom::Wait => continue,
                    RecheckRoom::Spent => {
                        watch.settle(number);
                        continue;
                    }
                }
            }
            let used = self.store.quota_used(&who, VERDICTS, now_ms).unwrap_or(cap);
            if used >= cap {
                self.notices.capped(&target.project, &target.repo.full());
                return;
            }
            let started = match issues.iter().find(|i| i.number == number) {
                Some(issue) => self.verifier.start_issue(target, issue.clone()),
                None => self.verifier.start(target, number),
            };
            match started {
                Ok(()) => {
                    let _ = self.store.take_quota(&who, VERDICTS, cap, now_ms);
                    watch.begin(number, now_ms);
                    tick.started.push((target.repo.full(), number));
                }
                Err(Refusal::Busy | Refusal::Github) => {}
                Err(_) => watch.settle(number),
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
