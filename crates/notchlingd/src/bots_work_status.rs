use crate::bots_loop::Sweep;
use crate::bots_verify::post::Poster;
use crate::bots_verify::{Target, Verifier};
use crate::bots_verify_repro::remote::project_organization;
use notchling_engine::bots::publish::Failure;
use notchling_engine::bots::publish_verdict::MISSING;
use notchling_engine::bots::verify_trust::Trust;
use notchling_engine::bots::work_status::{
    closing_in_body, issue_of_branch, item_key, list_backoff_ms, plan, Held, Plan, Rule,
    StatusMove, WorkWatch, BRANCH_PREFIX, CAP, EVERY_MS, LIST_NOTICE_AFTER, MAX_CLOSING, PER_TICK,
    QUOTA, SOON_MS, UNAVAILABLE_BLOCK_AFTER,
};
use notchling_engine::bots::BotStore;
use notchling_engine::github::{Backoff, Error, GitHub, Page};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_locale as t;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

pub const TICK_MS: i64 = 60_000;
pub const NOTICE_PREFIX: &str = "work-status-notice:";
pub const DIGEST_PREFIX: &str = "work-status-digest:";
const DAY_MS: i64 = 86_400_000;
const DIGEST_ROWS: u32 = 100;
const RATE_HOLD_MS: i64 = 15 * 60_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    pub asked: usize,
    pub moved: Vec<(String, u64, &'static str)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Settled,
    Deferred,
    Retry,
    Halt,
    Hold(i64),
    Delay(i64),
    Blocked(Held),
}

enum TokenError {
    Keys(Failure),
    Github(Error),
}

impl From<Error> for TokenError {
    fn from(error: Error) -> Self {
        TokenError::Github(error)
    }
}

pub struct WorkStatus {
    store: Arc<BotStore>,
    poster: Arc<Poster>,
    verifier: Arc<Verifier>,
}

fn notice(id: String, title: String, detail: &str, now: i64) -> Item {
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail: detail.to_string(),
        created_ms: now,
        expires_ms: Some(now + DAY_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

fn transient(error: &Error) -> bool {
    matches!(
        error,
        Error::Timeout | Error::Unavailable(_) | Error::Server(_)
    )
}

#[derive(Clone, Copy)]
enum Fault {
    Listing,
    Reading,
    Token,
}

fn until_ms(backoff: Backoff) -> i64 {
    i64::try_from(backoff.not_before)
        .unwrap_or(i64::MAX / 1000)
        .saturating_mul(1000)
}

fn hold_until(backoff: Backoff, now: i64) -> i64 {
    if backoff.is_none() {
        now.saturating_add(RATE_HOLD_MS)
    } else {
        until_ms(backoff)
    }
}

impl WorkStatus {
    pub fn new(
        store: Arc<BotStore>,
        poster: Arc<Poster>,
        verifier: Arc<Verifier>,
    ) -> Arc<WorkStatus> {
        Arc::new(WorkStatus {
            store,
            poster,
            verifier,
        })
    }

    fn reads(&self) -> &dyn GitHub {
        self.poster.ports().reads.as_ref()
    }

    fn now(&self) -> i64 {
        (self.poster.ports().now)()
    }

    pub fn tick(&self, now_ms: i64) -> Tick {
        let mut tick = Tick::default();
        for target in self.verifier.targets() {
            if self.store.work_status_on(&target.project).unwrap_or(false) {
                self.tick_repo(&target, now_ms, &mut tick);
            }
        }
        tick
    }

    fn app_state(&self, target: &Target) -> String {
        self.verifier.app_view(target).fingerprint()
    }

    fn tick_repo(&self, target: &Target, now: i64, tick: &mut Tick) {
        let repo = target.repo.full();
        let generation = self
            .store
            .work_status_generation(&target.project)
            .unwrap_or(0);
        let mut watch = self
            .store
            .work_watch(&repo)
            .ok()
            .flatten()
            .as_deref()
            .map(WorkWatch::from_json)
            .unwrap_or_default();
        if watch.generation != generation {
            watch = WorkWatch {
                generation,
                ..WorkWatch::default()
            };
        }
        if watch.hold.is_some() {
            if watch.holds(&self.app_state(target), now) {
                return;
            }
            watch.hold = None;
        }
        if !watch.due(now) {
            return;
        }
        watch.next_ms = now + EVERY_MS;
        if !watch.seeded {
            tick.asked += 1;
            let step = self.seed(target, &mut watch, now);
            self.finish(target, &mut watch, step, now);
            return;
        }
        let used = self
            .store
            .work_moves_today(&target.project, now)
            .unwrap_or(CAP);
        if used >= CAP {
            self.tell_limit(target, now);
            self.save(&repo, &watch);
            return;
        }
        tick.asked += 1;
        let moved_before = tick.moved.len();
        let step = self.branches(target, &mut watch, now, tick);
        let step = if matches!(step, Step::Settled | Step::Deferred) {
            self.pulls(target, &mut watch, now, tick)
        } else {
            step
        };
        self.finish(target, &mut watch, step, now);
        if tick.moved.len() > moved_before {
            self.digest(target, now);
        }
    }

    fn finish(&self, target: &Target, watch: &mut WorkWatch, step: Step, now: i64) {
        match step {
            Step::Retry => {
                watch.step_fails = 0;
                watch.next_ms = now + SOON_MS;
            }
            Step::Hold(until) => watch.next_ms = watch.next_ms.max(until),
            Step::Delay(ms) => watch.next_ms = now + ms,
            Step::Blocked(kind) => watch.hold_for(kind, self.app_state(target), now),
            Step::Settled | Step::Deferred => watch.step_fails = 0,
            Step::Halt => {}
        }
        self.save(&target.repo.full(), watch);
    }

    fn save(&self, repo: &str, watch: &WorkWatch) {
        let _ = self.store.put_work_watch(repo, &watch.to_json());
    }

    fn seed(&self, target: &Target, watch: &mut WorkWatch, now: i64) -> Step {
        let branches = match self
            .reads()
            .branches_matching(&target.repo, BRANCH_PREFIX, None)
        {
            Ok(Page::Fresh { value, .. }) => value,
            Ok(Page::NotModified { .. }) => return Step::Retry,
            Err(error) => return self.read_failed(target, watch, &error, Fault::Listing, now),
        };
        watch.list_fails = 0;
        let pulls = match self.reads().open_pulls(&target.repo, None) {
            Ok(Page::Fresh { value, .. }) => value,
            Ok(Page::NotModified { .. }) => return Step::Retry,
            Err(error) => return self.read_failed(target, watch, &error, Fault::Reading, now),
        };
        watch.branches = branches.into_iter().map(|b| b.name).collect();
        watch.pulls = pulls
            .into_iter()
            .map(|p| (p.number, p.updated_at))
            .collect();
        watch.seeded = true;
        watch.list_fails = 0;
        watch.step_fails = 0;
        Step::Settled
    }

    fn flaky(&self, target: &Target, watch: &mut WorkWatch, fault: Fault, now: i64) -> Step {
        let count = match fault {
            Fault::Listing => &mut watch.list_fails,
            Fault::Reading | Fault::Token => &mut watch.step_fails,
        };
        *count = count.saturating_add(1);
        let count = *count;
        if count >= LIST_NOTICE_AFTER {
            match fault {
                Fault::Token => self.tell_token(target, now),
                Fault::Listing | Fault::Reading => self.tell_unreadable(target, now),
            }
        }
        Step::Delay(list_backoff_ms(count))
    }

    fn read_failed(
        &self,
        target: &Target,
        watch: &mut WorkWatch,
        error: &Error,
        fault: Fault,
        now: i64,
    ) -> Step {
        match error {
            Error::RateLimited(backoff) => Step::Hold(hold_until(*backoff, now)),
            Error::NotFound | Error::Forbidden | Error::Invalid(_) => {
                self.tell_unreadable(target, now);
                Step::Halt
            }
            _ => self.flaky(target, watch, fault, now),
        }
    }

    fn branches(&self, target: &Target, watch: &mut WorkWatch, now: i64, tick: &mut Tick) -> Step {
        let page = self
            .reads()
            .branches_matching(&target.repo, BRANCH_PREFIX, None);
        let current: BTreeSet<String> = match page {
            Ok(Page::Fresh { value, .. }) => value.into_iter().map(|b| b.name).collect(),
            Ok(Page::NotModified { .. }) => {
                watch.list_fails = 0;
                return Step::Settled;
            }
            Err(error) => return self.read_failed(target, watch, &error, Fault::Listing, now),
        };
        watch.list_fails = 0;
        watch.branches.retain(|name| current.contains(name));
        let fresh: Vec<(String, u64)> = current
            .into_iter()
            .filter(|name| !watch.branches.contains(name))
            .filter_map(|name| issue_of_branch(&name).map(|n| (name, n)))
            .filter(|(_, n)| !watch.waiting(&item_key(Rule::Branch, *n), now))
            .collect();
        let more = fresh.len() > PER_TICK;
        for (name, number) in fresh.into_iter().take(PER_TICK) {
            match self.decide(target, Rule::Branch, number, watch, now, tick) {
                Step::Settled => {
                    watch.branches.insert(name);
                }
                Step::Deferred => {}
                other => return other,
            }
        }
        if more {
            Step::Retry
        } else {
            Step::Settled
        }
    }

    fn pulls(&self, target: &Target, watch: &mut WorkWatch, now: i64, tick: &mut Tick) -> Step {
        let page = self.reads().open_pulls(&target.repo, None);
        let pulls = match page {
            Ok(Page::Fresh { value, .. }) => value,
            Ok(Page::NotModified { .. }) => return Step::Settled,
            Err(error) => return self.read_failed(target, watch, &error, Fault::Reading, now),
        };
        let open: BTreeSet<u64> = pulls.iter().map(|p| p.number).collect();
        watch.pulls.retain(|number, _| open.contains(number));
        let changed: Vec<_> = pulls
            .iter()
            .filter(|p| watch.pulls.get(&p.number) != Some(&p.updated_at))
            .collect();
        let more = changed.len() > PER_TICK;
        for pull in changed.into_iter().take(PER_TICK) {
            let trusted = !pull.is_draft
                && self
                    .verifier
                    .trust_of_author(target, &pull.association, &pull.author)
                    == Trust::Collaborator;
            if !trusted {
                watch.pulls.insert(pull.number, pull.updated_at.clone());
                continue;
            }
            let mut numbers = match self.reads().pull_closing(&target.repo, pull.number) {
                Ok(found) => found,
                Err(Error::RateLimited(backoff)) => return Step::Hold(hold_until(backoff, now)),
                Err(error) if transient(&error) => {
                    return self.flaky(target, watch, Fault::Reading, now)
                }
                Err(_) => closing_in_body(pull.body.expose()),
            };
            numbers.sort_unstable();
            numbers.dedup();
            numbers.truncate(MAX_CLOSING);
            let mut complete = true;
            for number in numbers {
                match self.decide(target, Rule::Pull, number, watch, now, tick) {
                    Step::Settled => {}
                    Step::Deferred => complete = false,
                    other => return other,
                }
            }
            if complete {
                watch.pulls.insert(pull.number, pull.updated_at.clone());
            }
        }
        if more {
            Step::Retry
        } else {
            Step::Settled
        }
    }

    fn decide(
        &self,
        target: &Target,
        rule: Rule,
        number: u64,
        watch: &mut WorkWatch,
        now: i64,
        tick: &mut Tick,
    ) -> Step {
        let key = item_key(rule, number);
        if watch.waiting(&key, now) {
            return Step::Deferred;
        }
        let status = match self.reads().issue_status(&target.repo, number, true) {
            Ok(status) => status,
            Err(Error::Unreadable(_) | Error::NotFound) => return Step::Settled,
            Err(error) if transient(&error) => {
                return self.flaky(target, watch, Fault::Reading, now)
            }
            Err(Error::RateLimited(backoff)) => return Step::Hold(hold_until(backoff, now)),
            Err(_) => return self.item_failed(target, rule, number, watch, now),
        };
        if status
            .name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(rule.target()))
        {
            let _ = self
                .store
                .work_settle(&target.repo, number, rule.target(), now);
        }
        let to = match plan(rule, &status) {
            Plan::Skip | Plan::Unavailable => return Step::Settled,
            Plan::Move(to) => to,
        };
        let ports = self.poster.ports();
        let repo = &target.repo;
        let repo_text = repo.full();
        let item = format!("{}#{number}", repo_text.to_ascii_lowercase());
        let organization = project_organization(&self.store, &target.project);
        let gate = || (ports.gate)();
        let token = ports.app.token_for::<TokenError>(
            &organization,
            repo,
            Duration::ZERO,
            || {
                ports
                    .keys
                    .jwt(&target.project, &item, &repo_text, "write")
                    .map_err(TokenError::Keys)
            },
            || gate().map_err(TokenError::Keys),
        );
        let token = match token {
            Ok(token) => {
                watch.unavailable = 0;
                token
            }
            Err(error) => return self.token_failed(target, error, watch, now),
        };
        let moved = StatusMove {
            store: &self.store,
            app: &ports.app,
            token: &token,
            organization: &organization,
            project: &target.project,
            repo,
            now,
            gate: &gate,
        }
        .run(number, &status.id, &to);
        match moved {
            Ok(moved) => {
                watch.recovered(&key);
                if moved.fresh {
                    tick.moved.push((repo_text, number, rule.target()));
                }
                Step::Settled
            }
            Err(failure) => self.failed(target, failure, rule, number, watch, now),
        }
    }

    fn token_failed(
        &self,
        target: &Target,
        error: TokenError,
        watch: &mut WorkWatch,
        now: i64,
    ) -> Step {
        let failure = match error {
            TokenError::Keys(failure) => failure,
            TokenError::Github(error) => return self.token_refused(target, &error, watch, now),
        };
        match failure.reason() {
            "no_app_id" => {
                self.tell_no_app(target, now);
                Step::Blocked(Held::NoApp)
            }
            "key_unavailable" | "vault_unavailable" => {
                watch.unavailable = watch.unavailable.saturating_add(1);
                if watch.unavailable >= UNAVAILABLE_BLOCK_AFTER {
                    watch.unavailable = 0;
                    self.tell_credentials(target, now);
                    Step::Blocked(Held::Credentials)
                } else {
                    Step::Hold(now + EVERY_MS)
                }
            }
            _ => self.repo_step(target, failure, now).unwrap_or_else(|| {
                self.tell_token(target, now);
                Step::Hold(now + EVERY_MS)
            }),
        }
    }

    fn token_refused(
        &self,
        target: &Target,
        error: &Error,
        watch: &mut WorkWatch,
        now: i64,
    ) -> Step {
        match error {
            Error::NotFound => {
                self.tell_no_app(target, now);
                Step::Blocked(Held::NoApp)
            }
            Error::Status(401 | 403) | Error::Forbidden => {
                self.tell_credentials(target, now);
                Step::Blocked(Held::Credentials)
            }
            Error::Status(400 | 422) => {
                self.tell_missing(target, now);
                Step::Blocked(Held::Permission)
            }
            Error::RateLimited(_) | Error::Status(429) => Step::Hold(now + RATE_HOLD_MS),
            Error::Server(_)
            | Error::Status(500..=599)
            | Error::Timeout
            | Error::Unavailable(_) => self.flaky(target, watch, Fault::Token, now),
            _ => {
                self.tell_token(target, now);
                Step::Hold(now + EVERY_MS)
            }
        }
    }

    fn repo_step(&self, target: &Target, failure: Failure, now: i64) -> Option<Step> {
        match failure.reason() {
            "key_denied" | "key_not_released" | "key_invalid" | "github_auth"
            | "github_forbidden" => {
                self.tell_credentials(target, now);
                Some(Step::Blocked(Held::Credentials))
            }
            "switch_off" | "vault_off" => Some(Step::Halt),
            "github_rate" => Some(Step::Hold(now + RATE_HOLD_MS)),
            _ => None,
        }
    }

    fn item_failed(
        &self,
        target: &Target,
        rule: Rule,
        number: u64,
        watch: &mut WorkWatch,
        now: i64,
    ) -> Step {
        if watch.failed(&item_key(rule, number), now) {
            self.tell_failed(target, rule, number, now);
            Step::Settled
        } else {
            Step::Deferred
        }
    }

    fn failed(
        &self,
        target: &Target,
        failure: Failure,
        rule: Rule,
        number: u64,
        watch: &mut WorkWatch,
        now: i64,
    ) -> Step {
        if failure == MISSING {
            self.tell_missing(target, now);
            return Step::Blocked(Held::Permission);
        }
        if failure.reason() == QUOTA {
            self.tell_limit(target, now);
            return Step::Halt;
        }
        match self.repo_step(target, failure, now) {
            Some(step) => step,
            None => self.item_failed(target, rule, number, watch, now),
        }
    }

    fn tell_limit(&self, target: &Target, now: i64) {
        let repo = target.repo.full();
        let id = format!(
            "{NOTICE_PREFIX}{}:limit:{}",
            repo.to_ascii_lowercase(),
            now / DAY_MS
        );
        let title = t::bots::work_status_limit(&repo);
        (self.poster.ports().raise)(
            notice(id, title, t::bots::work_status_limit_detail(), now),
            None,
        );
    }

    fn tell_missing(&self, target: &Target, now: i64) {
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:permission", repo.to_ascii_lowercase());
        let title = t::bots::verify_missing_permission(&repo);
        (self.poster.ports().raise)(notice(id, title, t::bots::verify_check_app(), now), None);
    }

    fn tell_no_app(&self, target: &Target, now: i64) {
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:no-app", repo.to_ascii_lowercase());
        let title = t::bots::work_status_no_app(&repo);
        (self.poster.ports().raise)(
            notice(id, title, t::bots::work_status_no_app_detail(), now),
            None,
        );
    }

    fn tell_credentials(&self, target: &Target, now: i64) {
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:credentials", repo.to_ascii_lowercase());
        let title = t::bots::work_status_credentials(&repo);
        (self.poster.ports().raise)(
            notice(id, title, t::bots::work_status_credentials_detail(), now),
            None,
        );
    }

    fn tell_token(&self, target: &Target, now: i64) {
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:token", repo.to_ascii_lowercase());
        let title = t::bots::work_status_token(&repo);
        (self.poster.ports().raise)(
            notice(id, title, t::bots::work_status_token_detail(), now),
            None,
        );
    }

    fn tell_unreadable(&self, target: &Target, now: i64) {
        let repo = target.repo.full();
        let id = format!("{NOTICE_PREFIX}{}:unreadable", repo.to_ascii_lowercase());
        let title = t::bots::work_status_unreadable(&repo);
        (self.poster.ports().raise)(
            notice(id, title, t::bots::work_status_unreadable_detail(), now),
            None,
        );
    }

    fn tell_failed(&self, target: &Target, rule: Rule, number: u64, now: i64) {
        let repo = target.repo.full();
        let id = format!(
            "{NOTICE_PREFIX}{}:failed:{number}:{}",
            repo.to_ascii_lowercase(),
            rule.target().replace(' ', "-").to_ascii_lowercase()
        );
        let title = t::bots::work_status_failed(&number.to_string(), &repo);
        (self.poster.ports().raise)(
            notice(id, title, t::bots::work_status_failed_detail(), now),
            None,
        );
    }

    fn digest(&self, target: &Target, now: i64) {
        let day = now / DAY_MS;
        let rows = self
            .store
            .work_moves(&target.project, day * DAY_MS, DIGEST_ROWS)
            .unwrap_or_default();
        let lines: Vec<String> = rows
            .iter()
            .filter_map(|r| {
                Some(t::bots::work_status_digest_line(
                    &r.number?.to_string(),
                    &r.target,
                ))
            })
            .collect();
        if lines.is_empty() {
            return;
        }
        let repo = target.repo.full();
        let id = format!("{DIGEST_PREFIX}{}:{day}", repo.to_ascii_lowercase());
        let title = t::bots::work_status_digest(&repo);
        (self.poster.ports().raise)(notice(id, title, &lines.join("\n"), now), None);
    }
}

impl Sweep for WorkStatus {
    fn sweep(&self, _now_ms: i64) {
        self.tick(self.now());
    }

    fn every_ms(&self) -> i64 {
        TICK_MS
    }
}

#[cfg(test)]
#[path = "bots_work_status_tests.rs"]
mod tests;
