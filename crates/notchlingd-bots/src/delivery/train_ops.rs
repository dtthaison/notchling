use crate::delivery_ops::{bad_value, no_project, project_arg};
use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use notchling_work::delivery::revert::{self, Revert};
use notchling_work::delivery::train::history;
use notchling_work::delivery::train::machine::{Phase, Probe, State};
use notchling_work::delivery::train::store;
use notchling_work::delivery::train::types::Member;
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::sync::Arc;

pub const REASON_CHARS: usize = 200;
pub const LOG_LIMIT: u64 = 20;
pub const LOG_MAX: u64 = 200;
const LANDINGS_MAX: usize = 10;
pub const LOG_HINT: &str = "Nothing is logged yet. The train logs a batch that landed, a pull request it sent back, and a hold or resume.";
pub const HINT: &str =
    "Nothing has run yet. Turn the train on with notchling delivery train run --project owner/repo.";

pub struct DeliveryTrainOps {
    train: Arc<Train>,
}

fn kept(error: String) -> ApiError {
    ApiError::internal(format!("the train state can't be kept: {error}"))
}

fn flag(args: &Value, name: &str) -> Result<bool, ApiError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(bad_value(format!("{name} is true or false"))),
    }
}

fn pr_arg(args: &Value) -> Result<Option<u64>, ApiError> {
    match args.get("pr") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|n| *n > 0)
            .map(Some)
            .ok_or_else(|| bad_value("pr is a pull request number".to_string())),
    }
}

fn reason_arg(args: &Value) -> Result<String, ApiError> {
    let text = args
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if text.is_empty() {
        return Err(bad_value("a hold needs a reason".to_string()));
    }
    if text.chars().count() > REASON_CHARS || text.chars().any(char::is_control) {
        return Err(bad_value(format!(
            "the reason is plain text of at most {REASON_CHARS} characters"
        )));
    }
    Ok(text.to_string())
}

fn limit_arg(args: &Value) -> Result<usize, ApiError> {
    match args.get("limit") {
        None | Some(Value::Null) => Ok(LOG_LIMIT as usize),
        Some(value) => value
            .as_u64()
            .filter(|n| (1..=LOG_MAX).contains(n))
            .map(|n| n as usize)
            .ok_or_else(|| bad_value(format!("limit is a whole number from 1 to {LOG_MAX}"))),
    }
}

fn numbers(members: &[Member]) -> Vec<u64> {
    members.iter().map(|m| m.number).collect()
}

fn run_of(phase: &Phase) -> Value {
    match phase {
        Phase::Idle => Value::Null,
        Phase::Building { n, base, members } => {
            json!({"n": n, "base": base, "pulls": numbers(members)})
        }
        Phase::Testing(run) | Phase::Diagnosing(run) => json!({
            "n": run.n, "base": run.base, "candidate": run.candidate,
            "pulls": numbers(&run.members), "pushedAt": run.pushed_at,
            "rerun": run.rerun, "retried": run.retried,
        }),
        Phase::Bisecting(bisect) => {
            let probe = match &bisect.probe {
                Probe::Building { len, .. } | Probe::Testing { len, .. } => *len,
            };
            json!({
                "base": bisect.base, "pulls": numbers(&bisect.members),
                "good": bisect.lo, "bad": bisect.hi, "probe": probe,
                "failed": bisect.failed,
            })
        }
        Phase::Landing(landing) => {
            let mut run = json!({
                "base": landing.base, "candidate": landing.sha, "pulls": numbers(&landing.members),
            });
            if landing.waited != 0 && landing.ground.is_none() {
                run["waitsSince"] = json!(landing.waited);
            }
            run
        }
    }
}

fn landing_row(record: &Revert) -> Value {
    let failed = match record.failed.is_empty() {
        true => &record.watch.once,
        false => &record.failed,
    };
    json!({
        "pulls": record.prs, "sha": record.sha, "at": record.at, "state": record.seen,
        "failed": failed, "revert": record.work.number, "why": record.work.blocked,
    })
}

fn row(project: &str, state: &State, landings: &[Value]) -> Value {
    let held: Vec<Value> = state
        .holds
        .prs
        .iter()
        .map(|(number, reason)| json!({"pr": number, "reason": reason}))
        .collect();
    let ejected: Vec<Value> = state
        .ejected
        .iter()
        .map(|(number, head)| json!({"pr": number, "head": head}))
        .collect();
    json!({
        "project": project,
        "position": state.position(),
        "size": state.sizing.size,
        "clean": state.sizing.clean,
        "next": state.next,
        "landed": state.landed,
        "held": {"project": state.holds.project, "prs": held},
        "ejected": ejected,
        "priority": state.priority.iter().collect::<Vec<_>>(),
        "flakesInRow": state.flakes_in_row,
        "failuresInRow": state.failures_in_row,
        "last": state.last,
        "run": run_of(&state.phase),
        "landings": landings,
    })
}

impl DeliveryTrainOps {
    pub fn new(train: Arc<Train>) -> Arc<DeliveryTrainOps> {
        Arc::new(DeliveryTrainOps { train })
    }

    pub(crate) fn resolve(&self, name: &str) -> Result<Repo, ApiError> {
        if let Ok(repo) = Repo::parse(name) {
            return Ok(repo);
        }
        self.train
            .projects()
            .into_iter()
            .find(|(project, _)| project == name)
            .and_then(|(_, repo)| Repo::parse(&repo).ok())
            .ok_or_else(|| {
                ApiError::bad_request(format!(
                    "{name} is not a project Notchling knows. Use owner/repo."
                ))
                .with_reason("no_project")
            })
    }

    fn one(&self, args: &Value) -> Result<Repo, ApiError> {
        match project_arg(args)? {
            Some(name) => self.resolve(&name),
            None => Err(no_project()),
        }
    }

    pub(crate) fn state_of(&self, repo: &Repo) -> Result<State, ApiError> {
        if let Some(state) = store::load(self.train.data_dir(), &repo.full()).map_err(kept)? {
            return Ok(state);
        }
        let cfg = self
            .train
            .config(repo)
            .map(|config| config.train)
            .unwrap_or_default();
        Ok(State::new(&cfg))
    }

    pub(crate) fn train(&self) -> &Arc<Train> {
        &self.train
    }

    pub fn log(&self, args: &Value) -> Result<Value, ApiError> {
        let limit = limit_arg(args)?;
        let project = match project_arg(args)? {
            Some(name) => Some(self.resolve(&name)?.full()),
            None => None,
        };
        let events = history::load(self.train.data_dir(), project.as_deref()).map_err(kept)?;
        let metrics = history::summary(&events, self.train.now());
        let shown: Vec<&history::Event> = events.iter().rev().take(limit).collect();
        let mut reply = json!({"events": shown, "metrics": metrics});
        if let Some(map) = reply.as_object_mut() {
            if let Some(project) = &project {
                map.insert("project".into(), json!(project));
            }
            if events.is_empty() {
                map.insert("hint".into(), json!(LOG_HINT));
            }
        }
        Ok(reply)
    }

    fn landings(&self, project: &str) -> Result<Vec<Value>, ApiError> {
        let now = self.train.now();
        let records = revert::ready(self.train.data_dir(), project).map_err(kept)?;
        let shown = records.iter().rev().filter(|record| record.shown(now));
        Ok(shown.take(LANDINGS_MAX).map(landing_row).collect())
    }

    pub fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let mut all = store::all(self.train.data_dir()).map_err(kept)?;
        if let Some(name) = project_arg(args)? {
            let project = self.resolve(&name)?.full();
            all.retain(|kept, _| *kept == project);
        }
        let rows = all
            .iter()
            .map(|(project, state)| Ok(row(project, state, &self.landings(project)?)))
            .collect::<Result<Vec<Value>, ApiError>>()?;
        let empty = rows.is_empty();
        let mut reply = json!({"on": self.train.switch().is_on(), "projects": rows});
        if empty {
            if let Some(map) = reply.as_object_mut() {
                map.insert("hint".into(), json!(HINT));
            }
        }
        Ok(reply)
    }

    pub fn run(&self, args: &Value) -> Result<Value, ApiError> {
        let off = flag(args, "off")?;
        if off {
            self.train.switch().set(false);
            return Ok(json!({"on": false, "projects": []}));
        }
        let repos = match project_arg(args)? {
            Some(name) => vec![self.resolve(&name)?],
            None => self.train.repos(),
        };
        if repos.is_empty() {
            return Err(no_project());
        }
        self.train.switch().set(true);
        let reports: Vec<Value> = repos
            .iter()
            .map(|repo| {
                serde_json::to_value(self.train.tick(repo))
                    .unwrap_or_else(|_| json!({"project": repo.full()}))
            })
            .collect();
        Ok(json!({"on": true, "projects": reports}))
    }

    pub fn hold(&self, args: &Value) -> Result<Value, ApiError> {
        let repo = self.one(args)?;
        let reason = reason_arg(args)?;
        let pr = pr_arg(args)?;
        let fresh = self.state_of(&repo)?;
        store::modify(self.train.data_dir(), &repo.full(), |kept| {
            let mut state = kept.unwrap_or(fresh);
            match pr {
                Some(number) => state.hold_pr(number, &reason),
                None => state.hold_project(&reason),
            }
            Ok(state)
        })
        .map_err(kept)?;
        let prs: Vec<u64> = pr.into_iter().collect();
        let _ = history::held(
            self.train.data_dir(),
            &repo.full(),
            self.train.now(),
            prs,
            &reason,
        );
        Ok(json!({"project": repo.full(), "pr": pr, "held": true, "reason": reason}))
    }

    pub fn resume(&self, args: &Value) -> Result<Value, ApiError> {
        let repo = self.one(args)?;
        let pr = pr_arg(args)?;
        let Some(first) = store::load(self.train.data_dir(), &repo.full()).map_err(kept)? else {
            return Err(ApiError::new(
                ErrorCode::Failed,
                "Nothing is held: the train has not run for this project.",
            )
            .with_reason("not_found"));
        };
        store::modify(self.train.data_dir(), &repo.full(), |kept| {
            let mut state = kept.unwrap_or(first);
            match pr {
                Some(number) => state.resume_pr(number),
                None => state.resume_project(),
            }
            Ok(state)
        })
        .map_err(kept)?;
        let prs: Vec<u64> = pr.into_iter().collect();
        let _ = history::resumed(self.train.data_dir(), &repo.full(), self.train.now(), prs);
        Ok(json!({"project": repo.full(), "pr": pr, "held": false}))
    }
}

impl OpGroup for DeliveryTrainOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_TRAIN_STATUS | ops::DELIVERY_TRAIN_LOG => Some(OpSpec::AGENT_READ),
            ops::DELIVERY_TRAIN_HOLD => Some(OpSpec::AGENT_ACTS),
            ops::DELIVERY_TRAIN_RUN | ops::DELIVERY_TRAIN_RESUME => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_TRAIN_STATUS => self.status(args),
            ops::DELIVERY_TRAIN_LOG => self.log(args),
            ops::DELIVERY_TRAIN_RUN => self.run(args),
            ops::DELIVERY_TRAIN_HOLD => self.hold(args),
            ops::DELIVERY_TRAIN_RESUME => self.resume(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "train_ops_tests.rs"]
mod tests;
