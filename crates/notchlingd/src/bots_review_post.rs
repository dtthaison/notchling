use crate::bots_publish::Keys;
use crate::bots_review::BOT;
use crate::bots_secret_notices::leak_item;
use crate::inbox_ops::Responder;
use notchling_engine::bots::publish::Failure;
use notchling_engine::bots::review::Findings;
use notchling_engine::bots::review_post::{
    diff_map, memo, plan, PlanMeta, PostRecord, ReviewPlan, ReviewPublisher,
};
use notchling_engine::bots::BotStore;
use notchling_engine::github::write::AppClient;
use notchling_engine::github::Repo;
use notchling_engine::inbox::Item;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const POSTED: &str = "posted";
pub const OFF: &str = "off";
pub const HELD: &str = "held";
pub const FAILED: &str = "failed";
const CONNECTOR: &str = "github";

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
}

pub trait AfterReview: Send + Sync {
    fn reviewed(&self, done: &Done<'_>) -> PostRecord;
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
            },
            done.findings,
            &map,
            before.as_ref(),
        );
        if before.as_ref().is_none_or(|b| b.sha != done.head_sha) {
            let _ = self.store.put_review_memo(
                done.project,
                &repo_text,
                done.number,
                &memo(done.head_sha, done.findings, &map),
            );
        }
        let mut out = if !settings.post {
            record(OFF, None, now)
        } else {
            self.send(done, &planned, login.as_deref(), now)
        };
        out.fixed = planned.fixed;
        out.fixed_since = planned.fixed_since.clone();
        let _ =
            self.store
                .put_review_post(done.project, &repo_text, done.number, done.head_sha, &out);
        out
    }
}

impl ReviewPoster {
    fn send(
        &self,
        done: &Done<'_>,
        planned: &ReviewPlan,
        login: Option<&str>,
        now: i64,
    ) -> PostRecord {
        let Some(login) = login else {
            return record(HELD, Some("no_app"), now);
        };
        let Some(leaks) = self.leaks.get() else {
            return record(HELD, Some("no_leak_check"), now);
        };
        let mut all = planned.body.clone();
        for comment in &planned.comments {
            all.push('\n');
            all.push_str(&comment.body);
        }
        let found = leaks(done.organization, &all);
        if !found.is_empty() {
            for entry in found {
                (self.ports.raise)(leak_item(BOT, &entry, CONNECTOR, now), None);
            }
            return record(HELD, Some("secret_in_body"), now);
        }
        match self.post(done, planned, login) {
            Ok(url) => PostRecord {
                state: POSTED.into(),
                review_url: url,
                changed_ms: now,
                ..Default::default()
            },
            Err(failure) => record(FAILED, Some(failure.reason()), now),
        }
    }
}

#[cfg(test)]
#[path = "bots_review_post_tests.rs"]
mod tests;
