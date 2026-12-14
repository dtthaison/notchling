use crate::bots_loop::Sweep;
use crate::bots_verify::post::Poster;
use crate::bots_verify::{Target, Verifier};
use crate::bots_verify_repro::remote::project_organization;
use notchling_engine::bots::publish::Failure;
use notchling_engine::bots::publish_verdict::MISSING;
use notchling_engine::bots::work_status::{
    closing_in_body, issue_of_branch, plan, Plan, Rule, StatusMove, WorkWatch, BRANCH_PREFIX, CAP,
    EVERY_MS, PER_TICK, QUOTA, SOON_MS,
};
use notchling_engine::bots::BotStore;
use notchling_engine::github::{Error, GitHub, Page};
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    pub asked: usize,
    pub moved: Vec<(String, u64, &'static str)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Settled,
    Retry,
    Halt,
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
    !matches!(error, Error::Unreadable(_) | Error::NotFound)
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

    fn tick_repo(&self, target: &Target, now: i64, tick: &mut Tick) {
        let repo = target.repo.full();
        let Ok(previous) = self.store.work_watch(&repo) else {
            return;
        };
        let mut watch = previous
            .as_deref()
            .map(WorkWatch::from_json)
            .unwrap_or_default();
        if !watch.due(now) {
            return;
        }
        watch.next_ms = now + EVERY_MS;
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
        let step = if step == Step::Settled {
            self.pulls(target, &mut watch, now, tick)
        } else {
            step
        };
        if step == Step::Retry {
            watch.next_ms = now + SOON_MS;
        }
        self.save(&repo, &watch);
        if tick.moved.len() > moved_before {
            self.digest(target, now);
        }
    }

    fn save(&self, repo: &str, watch: &WorkWatch) {
        let _ = self.store.put_work_watch(repo, &watch.to_json());
    }

    fn branches(&self, target: &Target, watch: &mut WorkWatch, now: i64, tick: &mut Tick) -> Step {
        let page = self
            .reads()
            .branches_matching(&target.repo, BRANCH_PREFIX, None);
        let current: BTreeSet<String> = match page {
            Ok(Page::Fresh { value, .. }) => value.into_iter().map(|b| b.name).collect(),
            Ok(Page::NotModified { .. }) => return Step::Settled,
            Err(_) => return Step::Retry,
        };
        watch.branches.retain(|name| current.contains(name));
        let fresh: Vec<(String, u64)> = current
            .into_iter()
            .filter(|name| !watch.branches.contains(name))
            .filter_map(|name| issue_of_branch(&name).map(|n| (name, n)))
            .collect();
        let more = fresh.len() > PER_TICK;
        for (name, number) in fresh.into_iter().take(PER_TICK) {
            match self.decide(target, Rule::Branch, number, now, tick) {
                Step::Settled => {
                    watch.branches.insert(name);
                }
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
            Err(_) => return Step::Retry,
        };
        let open: BTreeSet<u64> = pulls.iter().map(|p| p.number).collect();
        watch.pulls.retain(|number, _| open.contains(number));
        let changed: Vec<_> = pulls
            .iter()
            .filter(|p| watch.pulls.get(&p.number) != Some(&p.updated_at))
            .collect();
        let more = changed.len() > PER_TICK;
        for pull in changed.into_iter().take(PER_TICK) {
            let mut numbers = closing_in_body(pull.body.expose());
            match self.reads().pull_closing(&target.repo, pull.number) {
                Ok(found) => {
                    for n in found {
                        if !numbers.contains(&n) {
                            numbers.push(n);
                        }
                    }
                }
                Err(error) if transient(&error) => return Step::Retry,
                Err(_) => {}
            }
            numbers.sort_unstable();
            for number in numbers {
                match self.decide(target, Rule::Pull, number, now, tick) {
                    Step::Settled => {}
                    other => return other,
                }
            }
            watch.pulls.insert(pull.number, pull.updated_at.clone());
        }
        if more {
            Step::Retry
        } else {
            Step::Settled
        }
    }

    fn decide(&self, target: &Target, rule: Rule, number: u64, now: i64, tick: &mut Tick) -> Step {
        let status = match self.reads().issue_status(&target.repo, number, true) {
            Ok(status) => status,
            Err(error) if transient(&error) => return Step::Retry,
            Err(_) => return Step::Settled,
        };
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
        let token = ports.app.token_for::<Failure>(
            &organization,
            repo,
            Duration::ZERO,
            || ports.keys.jwt(&target.project, &item, &repo_text, "write"),
            gate,
        );
        let token = match token {
            Ok(token) => token,
            Err(failure) => return self.failed(target, failure, now),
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
                if moved.fresh {
                    tick.moved.push((repo_text, number, rule.target()));
                }
                Step::Settled
            }
            Err(failure) => self.failed(target, failure, now),
        }
    }

    fn failed(&self, target: &Target, failure: Failure, now: i64) -> Step {
        if failure == MISSING {
            self.tell_missing(target, now);
            return Step::Halt;
        }
        match failure.reason() {
            QUOTA => {
                self.tell_limit(target, now);
                Step::Halt
            }
            "switch_off" | "vault_off" => Step::Halt,
            _ => Step::Retry,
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
