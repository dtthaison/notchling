use crate::bots_ops::{bad, refuse, store_error, text_of, BotsOps};
use crate::bots_reviews::shown;
use crate::bots_verify::post::Poster;
use crate::bots_verify::{Refusal, Verifier};
use crate::github_watch::GithubWatch;
use crate::op_group::OpGroup;
use notchling_engine::bots::verdict_state::VerdictRow;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

const VERIFY_USAGE: &str = "bots.verify takes {\"number\": number, \"project\": text?}";
const VERDICTS_USAGE: &str = "bots.verdicts takes {\"project\": text?, \"limit\": number?}";
const LIMIT_DEFAULT: u64 = 10;
const POLL_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);
const LIMIT_MAX: u64 = 50;
const DETAIL_SHOWN: usize = 300;
const MISSING_SHOWN: usize = 60;
const TEST_SHOWN: usize = 120;

pub struct VerifyOps {
    verifier: Arc<Verifier>,
    bots: Arc<BotsOps>,
    poster: OnceLock<Arc<Poster>>,
    watch: OnceLock<Arc<GithubWatch>>,
    app: OnceLock<Arc<crate::github_app_ops::GithubAppOps>>,
    enable_lock: std::sync::Mutex<()>,
}

impl VerifyOps {
    pub fn new(verifier: Arc<Verifier>, bots: Arc<BotsOps>) -> Arc<VerifyOps> {
        Arc::new(VerifyOps {
            verifier,
            bots,
            poster: OnceLock::new(),
            watch: OnceLock::new(),
            app: OnceLock::new(),
            enable_lock: std::sync::Mutex::new(()),
        })
    }

    pub fn bind_poster(&self, poster: Arc<Poster>) {
        let _ = self.poster.set(poster);
    }

    pub fn bind_watch(&self, watch: Arc<GithubWatch>) {
        let _ = self.watch.set(watch);
    }

    fn poll_now(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.bots.visible(caller, project)?;
            self.verifier.pick(Some(project)).map_err(refusal)?;
        }
        let watch = self
            .watch
            .get()
            .ok_or_else(|| refuse("The GitHub poll is not running.", "no_poll"))?;
        let projects: BTreeSet<String> = self
            .verifier
            .targets()
            .into_iter()
            .map(|t| t.project)
            .filter(|p| project.is_none_or(|want| want == p))
            .filter(|p| self.bots.visible(caller, p).is_ok())
            .collect();
        let deadline = std::time::Instant::now() + POLL_DEADLINE;
        let mut waiting = Vec::new();
        let mut asked = 0;
        let mut not_modified = 0;
        let mut events = Vec::new();
        let mut started = Vec::new();
        for project in &projects {
            let tick = watch.poll_now(Some(project), &crate::acting_ops::now_ms, deadline);
            waiting.extend(tick.waiting);
            asked += tick.asked;
            not_modified += tick.not_modified;
            events.extend(tick.events);
            started.extend(
                tick.started
                    .into_iter()
                    .map(|(p, n)| json!({"project": p, "number": n})),
            );
        }
        Ok(json!({
            "projects": projects,
            "asked": asked,
            "notModified": not_modified,
            "events": events,
            "started": started,
            "waiting": waiting,
        }))
    }

    fn verify(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let number = args
            .get("number")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .ok_or_else(|| bad(VERIFY_USAGE))?;
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.bots.visible(caller, project)?;
        }
        let target = self.verifier.pick(project).map_err(refusal)?;
        self.bots.visible(caller, &target.project)?;
        self.verifier.start(&target, number).map_err(refusal)?;
        Ok(json!({"project": target.project, "number": number, "state": "working"}))
    }

    fn settings(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let target = self
            .verifier
            .pick(text_of(args, "project"))
            .map_err(refusal)?;
        self.bots.visible(caller, &target.project)?;
        let settings = self
            .bots
            .store
            .verify_settings(&target.project)
            .map_err(store_error)?;
        Ok(json!({
            "project": target.project,
            "repo": target.repo.full(),
            "post": settings.post.as_str(),
            "reproduceOn": settings.reproduce_on,
            "autoQueue": settings.auto_queue,
            "caps": settings.all_caps(),
            "trusted": settings.trusted,
        }))
    }

    fn verdicts(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let limit = match args.get("limit") {
            None | Some(Value::Null) => LIMIT_DEFAULT,
            Some(found) => found
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| bad(VERDICTS_USAGE))?
                .min(LIMIT_MAX),
        };
        let limit = u32::try_from(limit).unwrap_or(LIMIT_MAX as u32);
        let project = text_of(args, "project");
        let store = &self.bots.store;
        let rows = match project {
            Some(project) => {
                self.bots.visible(caller, project)?;
                store.latest_verdicts(project, limit).map_err(store_error)?
            }
            None => {
                let names: BTreeSet<String> = store
                    .list_instances(None, None)
                    .map_err(store_error)?
                    .into_iter()
                    .map(|instance| instance.project)
                    .collect();
                let mut all = Vec::new();
                for name in names {
                    if self.bots.sees(caller, &name)? {
                        all.extend(store.latest_verdicts(&name, limit).map_err(store_error)?);
                    }
                }
                all.sort_by(|a, b| {
                    b.created_ms
                        .cmp(&a.created_ms)
                        .then(b.number.cmp(&a.number))
                });
                all.truncate(limit as usize);
                all
            }
        };
        Ok(json!({
            "project": project,
            "verdicts": rows.iter().map(row_json).collect::<Vec<_>>(),
        }))
    }
}

fn row_json(row: &VerdictRow) -> Value {
    json!({
        "project": row.project,
        "repo": row.repo,
        "number": row.number,
        "class": row.class,
        "outcome": row.outcome,
        "detail": shown(&row.detail, DETAIL_SHOWN),
        "duplicateOf": row.duplicate_of,
        "missing": row
            .missing
            .iter()
            .map(|item| shown(item, MISSING_SHOWN))
            .collect::<Vec<_>>(),
        "test": row.test.as_deref().map(|test| shown(test, TEST_SHOWN)),
        "createdMs": row.created_ms,
        "trust": "model",
        "reporter": row.trust,
        "confidence": row.confidence,
        "ranOn": row.ran_on,
        "post": (!row.posting.state.is_empty()).then_some(&row.posting.state),
        "postReason": row.posting.reason,
        "commentUrl": row.posting.comment_url,
        "status": row.posting.status,
    })
}

pub(crate) fn refusal(why: Refusal) -> ApiError {
    match why {
        Refusal::NoProject => bad("There is no such project, or no repository is set up for it.")
            .with_reason("no_project"),
        Refusal::WhichProject => {
            bad("Say which project: more than one is set up.").with_reason("which_project")
        }
        Refusal::NotOpen => refuse("That issue is not open.", "not_open"),
        Refusal::Busy => refuse("That issue is being checked now.", "busy"),
        Refusal::Github => refuse("GitHub did not answer.", "github"),
    }
}

impl OpGroup for VerifyOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::BOTS_VERIFY | ops::GITHUB_POLL_NOW => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_VERDICTS => Some(OpSpec::AGENT_READ),
            ops::BOTS_VERIFY_SETTINGS_GET => Some(OpSpec::AGENT_READ),
            ops::BOTS_VERIFY_SETTINGS_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_VERIFY_SETTINGS_APPLY => Some(OpSpec::APP),
            ops::BOTS_WORK_STATUS_SET => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_WORK_STATUS_APPLY => Some(OpSpec::APP),
            ops::GITHUB_ENABLE => Some(OpSpec::AGENT_ACTS),
            ops::GITHUB_ENABLE_APPLY => Some(OpSpec::APP),
            ops::BOTS_POSTS | ops::BOTS_ISSUE_STATUS_GET => Some(OpSpec::AGENT_READ),
            ops::BOTS_VERDICT_SEND_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_VERDICT_EDIT => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_VERIFY => self.verify(caller, args),
            ops::GITHUB_POLL_NOW => self.poll_now(caller, args),
            ops::BOTS_VERDICTS => self.verdicts(caller, args),
            ops::BOTS_VERIFY_SETTINGS_GET => self.settings(caller, args),
            ops::BOTS_VERIFY_SETTINGS_REQUEST => self.settings_request(caller, args),
            ops::BOTS_VERIFY_SETTINGS_APPLY => self.settings_apply(caller, args),
            ops::BOTS_WORK_STATUS_SET => self.work_status_set(caller, args),
            ops::BOTS_WORK_STATUS_APPLY => self.work_status_apply(caller, args),
            ops::GITHUB_ENABLE => self.github_enable(caller, args),
            ops::GITHUB_ENABLE_APPLY => self.github_enable_apply(caller, args),
            ops::BOTS_POSTS => self.posts(caller, args),
            ops::BOTS_ISSUE_STATUS_GET => self.issue_status(caller, args),
            ops::BOTS_VERDICT_SEND_REQUEST => self.send_request(caller, args),
            ops::BOTS_VERDICT_EDIT => self.edit(caller, args),
            _ => Err(ApiError::bad_request("Unknown op.")),
        }
    }
}

#[path = "bots_verify_settings_ops.rs"]
mod settings_change;

#[path = "bots_verify_posts_ops.rs"]
pub(crate) mod posts;

#[path = "bots_work_status_ops.rs"]
mod work_status_ops;

#[path = "github_enable_ops.rs"]
mod enable_ops;

#[cfg(test)]
#[path = "bots_verify_ops_tests.rs"]
mod tests;
