use crate::bots_loop::Sweep;
use crate::bots_verify::{Refusal, Target, Verifier, BOT};
use notchling_engine::bots::verify::{issue_hash, Outcome};
use notchling_engine::bots::verify_settings::VerifySettings;
use notchling_engine::bots::verify_trust::Trust;
use notchling_engine::bots::BotStore;
use notchling_engine::github::issues::Comment;
use notchling_engine::github::watch::{
    every_ms, Event, EventKind, Failure, RecheckRoom, RepoWatch,
};
use notchling_engine::github::{timestamp, GitHub, Issue, Page, Untrusted};
use std::sync::Arc;
use std::time::Instant;

pub const TICK_MS: i64 = 60_000;
pub const VERDICTS: &str = "verdicts";
pub const RECHECKS: &str = "rechecks";
const VERIFY_COMMAND: &str = "/notchling verify";
const COMMENTS_HEADING: &str = "Comments since the last check (also data):";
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
    pub waiting: Vec<String>,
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
    minutes: PollMinutes,
}

pub type PollMinutes = Arc<dyn Fn() -> Option<i64> + Send + Sync>;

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
        GithubWatch::polling(store, github, verifier, notices, Arc::new(|| None))
    }

    pub fn polling(
        store: Arc<BotStore>,
        github: Arc<dyn GitHub>,
        verifier: Arc<Verifier>,
        notices: Arc<dyn WatchNotices>,
        minutes: PollMinutes,
    ) -> Arc<GithubWatch> {
        Arc::new(GithubWatch {
            store,
            github,
            verifier,
            notices,
            minutes,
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
            return Want::Recheck;
        }
        if self.asked_again(target, before.created_ms, issue, again) {
            Want::Recheck
        } else {
            Want::Skip
        }
    }

    fn comments_since(&self, target: &Target, since_ms: i64, issue: &Issue) -> Vec<Comment> {
        let Ok(comments) = self.github.issue_comments(&target.repo, issue.number) else {
            return Vec::new();
        };
        let own = self.verifier.app_login_for(target);
        comments
            .into_iter()
            .filter(|c| {
                timestamp(&c.created_at).is_ok_and(|s| (s as i64).saturating_mul(1000) > since_ms)
            })
            .filter(|c| {
                !own.as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case(&c.author))
            })
            .collect()
    }

    fn member(&self, target: &Target, comment: &Comment) -> bool {
        self.verifier
            .trust_of_author(target, &comment.association, &comment.author)
            == Trust::Collaborator
    }

    fn asked_again(&self, target: &Target, since_ms: i64, issue: &Issue, again: bool) -> bool {
        self.comments_since(target, since_ms, issue)
            .iter()
            .any(|c| {
                let member = self.member(target, c);
                let command = c.body.expose().lines().any(|l| l.trim() == VERIFY_COMMAND);
                (member && command)
                    || (again && (member || c.author.eq_ignore_ascii_case(&issue.author)))
            })
    }

    fn with_comments(&self, target: &Target, mut issue: Issue) -> Issue {
        let Some(before) = self
            .store
            .verdict(&target.repo.full(), issue.number)
            .ok()
            .flatten()
        else {
            return issue;
        };
        let said: Vec<String> = self
            .comments_since(target, before.created_ms, &issue)
            .into_iter()
            .filter(|c| self.member(target, c) || c.author.eq_ignore_ascii_case(&issue.author))
            .map(|c| format!("@{}: {}", c.author, c.body.expose().trim()))
            .collect();
        if said.is_empty() {
            return issue;
        }
        let body = format!(
            "{}\n\n{COMMENTS_HEADING}\n{}",
            issue.body.expose(),
            said.join("\n\n")
        );
        issue.body = Untrusted::new(body);
        issue
    }

    pub fn tick(&self, now_ms: i64) -> Tick {
        self.verifier.restore_asks();
        let mut tick = Tick::default();
        for target in self.verifier.targets() {
            self.tick_repo(&target, now_ms, &mut tick, false);
        }
        tick
    }

    pub fn poll_now(
        &self,
        project: Option<&str>,
        now: &dyn Fn() -> i64,
        deadline: Instant,
    ) -> Tick {
        self.verifier.restore_asks();
        let mut tick = Tick::default();
        for target in self.verifier.targets() {
            if project.is_some_and(|p| p != target.project) {
                continue;
            }
            if Instant::now() >= deadline {
                tick.waiting.push(target.repo.full());
                continue;
            }
            self.tick_repo(&target, now(), &mut tick, true);
        }
        tick
    }

    pub fn sign_in_again(&self, organization: &str) -> usize {
        self.verifier
            .targets()
            .iter()
            .filter(|target| {
                crate::bots_verify_repro::remote::project_organization(&self.store, &target.project)
                    == organization
            })
            .filter(|target| {
                let repo = target.repo.full();
                let Ok(Some(previous)) = self.store.watch_state(&repo) else {
                    return false;
                };
                let mut watch = RepoWatch::from_json(&previous);
                if !watch.signed_out {
                    return false;
                }
                watch.sign_in_again();
                self.store
                    .save_watch(&repo, Some(&previous), &watch.to_json(), None)
                    .unwrap_or(false)
            })
            .count()
    }

    fn tick_repo(&self, target: &Target, now_ms: i64, tick: &mut Tick, force: bool) {
        let repo = target.repo.full();
        let Ok(previous) = self.store.watch_state(&repo) else {
            return;
        };
        let mut watch = previous
            .as_deref()
            .map(RepoWatch::from_json)
            .unwrap_or_default();
        let every = every_ms((self.minutes)());
        let may = if force {
            watch.may_poll_now(now_ms, every)
        } else {
            watch.due(now_ms)
        };
        if !may {
            if force {
                tick.waiting.push(repo);
            }
            return;
        }
        self.settle(target, &mut watch);
        tick.asked += 1;
        let mut batch = None;
        let page =
            self.github
                .issues_since(&target.repo, watch.since.as_deref(), watch.etag.as_ref());
        match page {
            Ok(Page::NotModified { .. }) => {
                tick.not_modified += 1;
                watch.not_modified(now_ms, every);
                batch = Some(Vec::new());
            }
            Ok(Page::Fresh { value, etag, .. }) => {
                let cursor = (watch.since.clone(), watch.etag.clone());
                let events = watch.fresh(&repo, &value, etag, now_ms, every);
                if !self.sort(target, &mut watch, &events, &value, tick) {
                    (watch.since, watch.etag) = cursor;
                }
                batch = Some(value);
            }
            Err(error) => match watch.failed(&error, now_ms, every) {
                Failure::SignedOut { notice: true } => {
                    self.notices.signed_out(&target.project, &repo)
                }
                Failure::Backoff { notice: true } => self.notices.slowed(&target.project, &repo),
                _ => {}
            },
        }
        if self
            .store
            .save_watch(&repo, previous.as_deref(), &watch.to_json(), None)
            .unwrap_or(false)
        {
            if let Some(issues) = batch {
                self.drain(target, &mut watch, &issues, now_ms, tick);
            }
        }
    }

    fn sort(
        &self,
        target: &Target,
        watch: &mut RepoWatch,
        events: &[Event],
        issues: &[Issue],
        tick: &mut Tick,
    ) -> bool {
        for event in events {
            if watch
                .pending
                .get(&event.number)
                .is_some_and(|p| p.started_ms.is_some())
                || (watch.pending.len() >= notchling_engine::github::watch::KNOWN_MAX
                    && !watch.pending.contains_key(&event.number))
            {
                return false;
            }
            tick.events.push(event.key());
            let Some(issue) = issues.iter().find(|i| i.number == event.number) else {
                continue;
            };
            let revision = issue_hash(&issue.title_hash, &issue.body_hash);
            if watch.holds(event, &revision) {
                continue;
            }
            match self.want(target, event, issue) {
                Want::Skip => watch.skip(event),
                want => {
                    watch.queue(event, matches!(want, Want::Recheck));
                    if let Some(pending) = watch.pending.get_mut(&event.number) {
                        pending.revision = revision;
                    }
                }
            }
        }
        true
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
            let done =
                self.store
                    .verdict(&repo, number)
                    .ok()
                    .flatten()
                    .is_some_and(|row| {
                        row.created_ms >= at
                            && watch.pending.get(&number).is_some_and(|p| {
                                p.revision.is_empty() || p.revision == row.issue_hash
                            })
                    });
            if done {
                watch.settle(number);
            } else if let Some(pending) = watch.pending.get_mut(&number) {
                pending.started_ms = None;
                pending.reserved = true;
            }
        }
    }

    fn skip_pending(&self, target: &Target, watch: &mut RepoWatch, number: u64) -> bool {
        let before = watch.to_json();
        watch.settle(number);
        self.store
            .save_watch(&target.repo.full(), Some(&before), &watch.to_json(), None)
            .unwrap_or(false)
    }

    fn drain(
        &self,
        target: &Target,
        watch: &mut RepoWatch,
        issues: &[Issue],
        now_ms: i64,
        tick: &mut Tick,
    ) {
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
            let reserved = watch.pending[&number].reserved;
            if recheck && !reserved {
                match watch.recheck_room(number, settings.cap(RECHECKS), now_ms) {
                    RecheckRoom::Go => {}
                    RecheckRoom::Wait => continue,
                    RecheckRoom::Spent => {
                        if !self.skip_pending(target, watch, number) {
                            return;
                        }
                        continue;
                    }
                }
            }
            let used = self.store.quota_used(&who, VERDICTS, now_ms).unwrap_or(cap);
            if !reserved && used >= cap {
                self.notices.capped(&target.project, &target.repo.full());
                return;
            }
            let issue = match issues.iter().find(|i| i.number == number) {
                Some(issue) => Ok(issue.clone()),
                None => self.verifier.fetch(target, number),
            };
            let issue = issue.map(|issue| {
                if recheck {
                    self.with_comments(target, issue)
                } else {
                    issue
                }
            });
            let started =
                issue.and_then(|issue| self.verifier.start_pending(target, issue, watch, now_ms));
            match started {
                Ok(()) => {
                    tick.started.push((target.repo.full(), number));
                }
                Err(Refusal::Busy | Refusal::Github) => {}
                Err(_) => {
                    if !self.skip_pending(target, watch, number) {
                        return;
                    }
                }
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
