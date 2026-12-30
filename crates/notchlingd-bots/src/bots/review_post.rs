use crate::bots_publish::Keys;
use crate::bots_review::BOT;
use crate::bots_secret_notices::{leak_item, notice};
use crate::inbox_ops::Responder;
use notchling_engine::inbox::Item;
use notchling_locale as t;
use notchling_work::bots::publish::Failure;
use notchling_work::bots::review::Findings;
use notchling_work::bots::review_post::{
    diff_map, memo, plan, PlanMeta, PostRecord, ReviewPlan, ReviewPublisher,
};
use notchling_work::bots::BotStore;
use notchling_work::github::write::AppClient;
use notchling_work::github::Repo;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const POSTED: &str = "posted";
pub const OFF: &str = "off";
pub const HELD: &str = "held";
pub const FAILED: &str = "failed";
pub const PENDING: &str = "pending";
pub const RETRY_FIRST_MS: i64 = 5 * 60_000;
pub const RETRY_MAX: u32 = 5;
pub const FAILED_PREFIX: &str = "bot-review-post-failed:";
const CONNECTOR: &str = "github";
const DAY_MS: i64 = 86_400_000;
const CAPPED: &str = "review_cap";
const PAUSED: &str = "paused";
const SECRET: &str = "secret_in_body";
const WAITING: [&str; 4] = [CAPPED, PAUSED, "switch_off", "vault_off"];

pub struct Done<'a> {
    pub project: &'a str,
    pub organization: &'a str,
    pub root: &'a str,
    pub repo: &'a Repo,
    pub number: u64,
    pub head_sha: &'a str,
    pub diff: &'a str,
    pub findings: &'a Findings,
    pub model: &'a str,
    pub rules_missing: Option<&'a str>,
    pub rules_unreadable: Option<&'a str>,
    pub left_out: &'a [String],
    pub cut: bool,
    pub unread: bool,
}

pub trait AfterReview: Send + Sync {
    fn reviewed(&self, done: &Done<'_>) -> PostRecord;
    fn gave_up(&self, _repo: &Repo, _number: u64, _head_sha: &str, _out: &PostRecord) {}
}

pub type Gate = Arc<dyn Fn() -> Result<(), Failure> + Send + Sync>;
pub type Leaks = Arc<dyn Fn(&str, &str) -> Vec<String> + Send + Sync>;
pub type Raise = Arc<dyn Fn(Item, Option<Arc<dyn Responder>>) + Send + Sync>;
pub type Login = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
pub type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct ReviewPorts {
    pub app: AppClient,
    pub keys: Arc<dyn Keys>,
    pub gate: Gate,
    pub login: Login,
    pub raise: Raise,
    pub now: Now,
}

pub struct ReviewPoster {
    store: Arc<BotStore>,
    ports: ReviewPorts,
    leaks: OnceLock<Leaks>,
    busy: Mutex<()>,
}

fn record(state: &str, reason: Option<&str>, now: i64) -> PostRecord {
    PostRecord {
        state: state.into(),
        reason: reason.map(str::to_string),
        changed_ms: now,
        ..Default::default()
    }
}

impl ReviewPoster {
    pub fn new(store: Arc<BotStore>, ports: ReviewPorts) -> Arc<ReviewPoster> {
        Arc::new(ReviewPoster {
            store,
            ports,
            leaks: OnceLock::new(),
            busy: Mutex::new(()),
        })
    }

    pub fn bind_leaks(&self, leaks: Leaks) {
        let _ = self.leaks.set(leaks);
    }

    fn post(
        &self,
        done: &Done<'_>,
        plan: &ReviewPlan,
        login: &str,
    ) -> Result<Option<String>, Failure> {
        let now = (self.ports.now)();
        let repo_text = done.repo.full();
        let item = format!("{}#{}", repo_text.to_ascii_lowercase(), done.number);
        let gate = || (self.ports.gate)();
        let token = self.ports.app.token_for::<Failure>(
            done.organization,
            done.repo,
            Duration::ZERO,
            || {
                self.ports
                    .keys
                    .jwt(done.project, &item, &repo_text, "write")
            },
            gate,
        )?;
        let row = ReviewPublisher {
            store: &self.store,
            app: &self.ports.app,
            token: &token,
            organization: done.organization,
            project: done.project,
            login,
            repo: done.repo,
            number: done.number,
            head_sha: done.head_sha,
            now,
            gate: &gate,
        }
        .post(plan)?;
        Ok(row.url)
    }
}

impl AfterReview for ReviewPoster {
    fn reviewed(&self, done: &Done<'_>) -> PostRecord {
        let _busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let now = (self.ports.now)();
        let repo_text = done.repo.full();
        let prior = self
            .store
            .review_post(done.project, &repo_text, done.number, done.head_sha)
            .ok()
            .flatten();
        if let Some(prior) = prior.as_ref().filter(|p| !p.open()) {
            return prior.clone();
        }
        let settings = self.store.review_settings(done.project).unwrap_or_default();
        let before = self
            .store
            .review_memo(done.project, &repo_text, done.number)
            .ok()
            .flatten();
        let map = diff_map(done.diff);
        let login = (self.ports.login)(done.root);
        let shown_login = login.clone().unwrap_or_else(|| BOT.to_string());
        let planned = plan(
            &PlanMeta {
                number: done.number,
                head_sha: done.head_sha,
                model: done.model,
                login: &shown_login,
                rules_missing: done.rules_missing,
                rules_unreadable: done.rules_unreadable,
                left_out: done.left_out,
                cut: done.cut,
                unread: done.unread,
            },
            done.findings,
            &map,
            before.as_ref(),
        );
        let out = if !settings.post {
            record(OFF, None, now)
        } else {
            self.send(done, &planned, login.as_deref(), now)
        };
        let out = if out.posted() {
            if before.as_ref().is_none_or(|b| b.sha != done.head_sha) {
                let _ = self.store.put_review_memo(
                    done.project,
                    &repo_text,
                    done.number,
                    &memo(done.head_sha, done.findings, &map),
                );
            }
            PostRecord {
                fixed: planned.fixed,
                fixed_since: planned.fixed_since.clone(),
                ..out
            }
        } else if out.state == OFF {
            out
        } else {
            self.again(done, out, prior.as_ref(), now)
        };
        let _ =
            self.store
                .put_review_post(done.project, &repo_text, done.number, done.head_sha, &out);
        out
    }

    fn gave_up(&self, repo: &Repo, number: u64, head_sha: &str, out: &PostRecord) {
        let now = (self.ports.now)();
        (self.ports.raise)(failed_item(repo, number, head_sha, out, now), None);
    }
}

pub fn backoff_ms(tries: u32) -> i64 {
    RETRY_FIRST_MS << tries.saturating_sub(1).min(16)
}

pub fn failed_item(repo: &Repo, number: u64, head_sha: &str, out: &PostRecord, now: i64) -> Item {
    let pull = format!("{}#{}", repo.full(), number);
    notice(
        format!("{FAILED_PREFIX}{pull}:{head_sha}"),
        t::bots::review_post_failed_title(&pull),
        t::bots::review_post_failed_detail(
            &out.tries.to_string(),
            out.reason.as_deref().unwrap_or(FAILED),
        ),
        now,
    )
}

impl ReviewPoster {
    fn again(
        &self,
        done: &Done<'_>,
        out: PostRecord,
        prior: Option<&PostRecord>,
        now: i64,
    ) -> PostRecord {
        let tries = prior.map_or(0, |p| p.tries);
        let was_settled = prior.is_some_and(|p| p.settled);
        let reason = out.reason.as_deref().unwrap_or_default();
        if WAITING.contains(&reason) {
            let next_ms = if reason == CAPPED {
                (now.div_euclid(DAY_MS) + 1) * DAY_MS
            } else {
                now + RETRY_FIRST_MS
            };
            return PostRecord {
                tries,
                next_ms,
                settled: was_settled,
                ..out
            };
        }
        let tries = tries + 1;
        if reason == SECRET {
            return PostRecord {
                tries,
                settled: true,
                ..out
            };
        }
        if tries < RETRY_MAX {
            return PostRecord {
                tries,
                next_ms: now + backoff_ms(tries),
                ..out
            };
        }
        let out = PostRecord {
            state: FAILED.into(),
            tries,
            settled: true,
            ..out
        };
        if !was_settled {
            (self.ports.raise)(
                failed_item(done.repo, done.number, done.head_sha, &out, now),
                None,
            );
        }
        out
    }

    fn send(
        &self,
        done: &Done<'_>,
        planned: &ReviewPlan,
        login: Option<&str>,
        now: i64,
    ) -> PostRecord {
        if self.store.paused(BOT, done.project).unwrap_or(true) {
            return record(HELD, Some(PAUSED), now);
        }
        let Some(login) = login else {
            return record(HELD, Some("no_app"), now);
        };
        let Some(leaks) = self.leaks.get() else {
            return record(HELD, Some("no_leak_check"), now);
        };
        let mut all = planned.body.clone();
        all.push('\n');
        all.push_str(&planned.flat);
        for comment in &planned.comments {
            all.push('\n');
            all.push_str(&comment.body);
        }
        let found = leaks(done.organization, &all);
        if !found.is_empty() {
            for entry in found {
                (self.ports.raise)(leak_item(BOT, &entry, CONNECTOR, now), None);
            }
            return record(HELD, Some(SECRET), now);
        }
        match self.post(done, planned, login) {
            Ok(url) => PostRecord {
                state: POSTED.into(),
                review_url: url,
                changed_ms: now,
                ..Default::default()
            },
            Err(Failure::Refused(CAPPED)) => record(HELD, Some(CAPPED), now),
            Err(failure) => record(FAILED, Some(failure.reason()), now),
        }
    }
}

#[cfg(test)]
#[path = "review_post_tests.rs"]
mod tests;
