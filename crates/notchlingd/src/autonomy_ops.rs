use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::delivery_ops::{project_arg, DeliveryOps};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, forbidden, shown};
use notchling_engine::consent::{Consent, AUTONOMY};
use notchling_engine::delivery::autonomy::{
    self, direction, Conditions, Direction, Level, SetError,
};
use notchling_engine::delivery::config;
use notchling_engine::delivery::evidence::{repo_blockers, Blocker};
use notchling_engine::github::Repo;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Weak};

pub const USAGE: &str = "projects.autonomy.request_set takes {\"level\": ask, tiered or full, \"project\"?: \"owner/repo\", \"dryRun\"?}";
const SET_USAGE: &str = "projects.autonomy.set takes {\"project\": \"owner/repo\", \"level\": ask, tiered or full, \"was\"?}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const NO_CHANGE: &str = "Autonomy is set that way already, so there is nothing to change.";
const STALE: &str = "Autonomy changed while this was asked. Read it again and retry.";
const NO_PROJECT: &str = "Say which project with --project owner/repo.";
const HISTORY: usize = 10;

const REVERT_USAGE: &str = "projects.autonomy.request_set takes {\"revert\": pull request number, \"project\"?: \"owner/repo\", \"dryRun\"?}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFile {
    pub state: Value,
    pub phase: u8,
    pub conditions: Conditions,
}

pub fn conditions_now() -> Conditions {
    Conditions::default()
}

pub fn why_values(blockers: &[Blocker]) -> Vec<Value> {
    blockers
        .iter()
        .map(|b| json!({"blocker": b.key(), "text": b.title()}))
        .collect()
}

fn repo_why(file: &RepoFile) -> Vec<Value> {
    let mut config = config::Config::defaults();
    config.phase = file.phase;
    why_values(&repo_blockers(&config, &file.conditions))
}

fn revert_of(args: &Value) -> Result<u64, ApiError> {
    args.get("revert")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .ok_or_else(|| bad(REVERT_USAGE).with_reason("bad_value"))
}

pub type RepoReader = Arc<dyn Fn(&Repo) -> Result<RepoFile, ApiError> + Send + Sync>;
pub type Projects = Arc<dyn Fn() -> Vec<(String, String)> + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

pub struct AutonomyOps {
    me: Weak<AutonomyOps>,
    consent: Arc<ConsentOps>,
    data_dir: PathBuf,
    repo: RepoReader,
    projects: Projects,
    now: Clock,
}

pub fn from_delivery(delivery: Arc<DeliveryOps>) -> RepoReader {
    Arc::new(move |repo| {
        let (_, text) = delivery.read_config(repo)?;
        let loaded = config::load(text.as_deref());
        Ok(RepoFile {
            state: serde_json::to_value(loaded.state).unwrap_or(Value::Null),
            phase: loaded.config.phase,
            conditions: conditions_now(),
        })
    })
}

pub fn cites(op: &str, args: &Value) -> bool {
    op == ops::PROJECTS_AUTONOMY_SET && args.get("consentId").is_some_and(|id| !id.is_null())
}

fn bad(text: &str) -> ApiError {
    ApiError::bad_request(text.to_string())
}

fn level_of(args: &Value, field: &str, usage: &str) -> Result<Option<Level>, ApiError> {
    match args.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Level::parse(text)
            .map(Some)
            .ok_or_else(|| bad(usage).with_reason("bad_value")),
        Some(_) => Err(bad(usage).with_reason("bad_value")),
    }
}

fn store_error(error: SetError) -> ApiError {
    match error {
        SetError::Stale(_) => bad(STALE).with_reason("stale"),
        SetError::Store(message) => ApiError::internal(message),
    }
}

impl AutonomyOps {
    pub fn new(
        consent: Arc<ConsentOps>,
        data_dir: PathBuf,
        repo: RepoReader,
        projects: Projects,
        now: Clock,
    ) -> Arc<AutonomyOps> {
        let made = Arc::new_cyclic(|me| AutonomyOps {
            me: me.clone(),
            consent: consent.clone(),
            data_dir,
            repo,
            projects,
            now,
        });
        consent.register(AUTONOMY, Arc::new(Apply(made.me.clone())));
        made
    }

    fn resolve(&self, args: &Value) -> Result<Repo, ApiError> {
        let known = (self.projects)();
        let Some(name) = project_arg(args)? else {
            let mut repos: Vec<Repo> = Vec::new();
            for repo in known.iter().filter_map(|(_, r)| Repo::parse(r).ok()) {
                if !repos.contains(&repo) {
                    repos.push(repo);
                }
            }
            return match repos.len() {
                1 => Ok(repos.remove(0)),
                _ => Err(bad(NO_PROJECT).with_reason("no_project")),
            };
        };
        if let Ok(repo) = Repo::parse(&name) {
            return Ok(repo);
        }
        known
            .into_iter()
            .find(|(project, _)| *project == name)
            .and_then(|(_, repo)| Repo::parse(&repo).ok())
            .ok_or_else(|| {
                bad(&format!(
                    "{name} is not a project Notchling knows. Use owner/repo."
                ))
                .with_reason("no_project")
            })
    }

    fn local(&self, repo: &Repo) -> Result<Level, ApiError> {
        autonomy::local_level(&self.data_dir, &repo.full()).map_err(ApiError::internal)
    }

    pub fn read(&self, args: &Value) -> Result<Value, ApiError> {
        let repo = self.resolve(args)?;
        let project = repo.full();
        let kept = autonomy::local(&self.data_dir, &project).map_err(ApiError::internal)?;
        let local = kept.as_ref().map(|e| e.level).unwrap_or_default();
        let (file, problem) = match (self.repo)(&repo) {
            Ok(file) => (Some(file), None),
            Err(error) => (None, Some(error.message)),
        };
        let stored = file
            .as_ref()
            .map(|f| autonomy::repo_level(f.phase, &f.conditions));
        let history: Vec<Value> = autonomy::history(&self.data_dir, Some(&project))
            .map_err(ApiError::internal)?
            .into_iter()
            .take(HISTORY)
            .map(|c| json!({"from": c.from, "to": c.to, "by": c.by, "at": c.at}))
            .collect();
        Ok(json!({
            "repoWhy": file.as_ref().map(repo_why),
            "conditions": file.as_ref().map(|f| f.conditions),
            "project": project,
            "level": autonomy::effective(stored, local),
            "local": local,
            "repo": stored,
            "phase": file.as_ref().map(|f| f.phase),
            "repoState": file.as_ref().map(|f| f.state.clone()),
            "repoProblem": problem,
            "changedAt": kept.as_ref().map(|e| e.at),
            "changedBy": kept.as_ref().map(|e| e.by.clone()),
            "levels": Level::ALL,
            "shadow": true,
            "history": history,
        }))
    }

    fn apply_level(
        &self,
        repo: &Repo,
        to: Level,
        was: Option<Level>,
        by: &str,
    ) -> Result<Value, ApiError> {
        let change = autonomy::set_local(&self.data_dir, &repo.full(), to, was, by, (self.now)())
            .map_err(store_error)?;
        let mut reply = self.read(&json!({"project": repo.full()}))?;
        reply["change"] = json!({"from": change.from, "to": change.to});
        Ok(reply)
    }

    fn in_effect(&self, repo: &Repo, local: Level) -> Level {
        match (self.repo)(repo) {
            Ok(file) => autonomy::effective(
                Some(autonomy::repo_level(file.phase, &file.conditions)),
                local,
            ),
            Err(_) => local,
        }
    }

    fn revert(&self, caller: &Caller, args: &Value, repo: &Repo) -> Result<Value, ApiError> {
        let pull = revert_of(args)?;
        let project = repo.full();
        let local = self.local(repo)?;
        let from = self.in_effect(repo, local);
        let to = autonomy::one_down(from).min(local);
        let row = json!({"project": project, "pr": pull, "from": from, "to": to});
        if dry_run(args) {
            return Ok(
                json!({"dryRun": true, "op": ops::PROJECTS_AUTONOMY_REQUEST_SET,
                "would": "apply", "change": row, "error": null}),
            );
        }
        let who = self
            .consent
            .who(caller)
            .session
            .unwrap_or_else(|| "agent".to_string());
        let by = format!("{who}, revert #{pull}");
        let reply = self.apply_level(repo, to, Some(local), &by)?;
        Ok(
            json!({"free": true, "state": "applied", "recorded": true, "change": row,
            "level": reply["level"]}),
        )
    }

    pub fn set(&self, args: &Value) -> Result<Value, ApiError> {
        let repo = self.resolve(args)?;
        let to = level_of(args, "level", SET_USAGE)?
            .ok_or_else(|| bad(SET_USAGE).with_reason("bad_value"))?;
        let was = level_of(args, "was", SET_USAGE)?;
        self.apply_level(&repo, to, was, "app")
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let repo = self.resolve(args)?;
        if args.get("revert").is_some_and(|v| !v.is_null()) {
            return self.revert(caller, args, &repo);
        }
        let project = repo.full();
        let to =
            level_of(args, "level", USAGE)?.ok_or_else(|| bad(USAGE).with_reason("bad_value"))?;
        let from = self.local(&repo)?;
        let who = self.consent.who(caller);
        let row = json!({"project": project, "from": from, "to": to});
        match direction(from, to) {
            Direction::Same => Err(bad(NO_CHANGE).with_reason("no_change")),
            Direction::Lower if dry_run(args) => Ok(json!({"dryRun": true,
                "op": ops::PROJECTS_AUTONOMY_REQUEST_SET, "would": "apply", "change": row,
                "error": null})),
            Direction::Lower => {
                let by = who.session.clone().unwrap_or_else(|| "agent".to_string());
                let reply = self.apply_level(&repo, to, Some(from), &by)?;
                Ok(json!({"free": true, "state": "applied", "change": row,
                    "level": reply["level"]}))
            }
            Direction::Raise => self.raise(caller, args, &project, from, to),
        }
    }

    fn raise(
        &self,
        caller: &Caller,
        args: &Value,
        project: &str,
        from: Level,
        to: Level,
    ) -> Result<Value, ApiError> {
        let request = json!({"op": ops::PROJECTS_AUTONOMY_REQUEST_SET, "project": project,
            "from": from, "to": to});
        let inner = json!({"project": project, "level": to, "was": from});
        let change = json!({
            "action": "raise",
            "project": project,
            "from": from,
            "to": to,
            "apply": {"op": ops::PROJECTS_AUTONOMY_SET, "args": inner},
        });
        let facts = json!([fact(
            "consent-autonomy-raise",
            json!({"project": project, "from": from, "level": to})
        )]);
        self.card(caller, args, project, request, change, facts)
    }

    fn card(
        &self,
        caller: &Caller,
        args: &Value,
        project: &str,
        request: Value,
        change: Value,
        facts: Value,
    ) -> Result<Value, ApiError> {
        crate::setup_cards::session_of(&self.consent.who(caller))?;
        let (reason, expires_in_ms, key) = options(args);
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, AUTONOMY, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: AUTONOMY,
            target: autonomy::key(project),
            request,
            change,
            facts,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::PROJECTS_AUTONOMY_REQUEST_SET,
                "would": "ask", "change": opening.change, "request": would, "error": null}),
            );
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn still_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        let repo = Repo::parse(project).map_err(|_| "that is not an Autonomy request")?;
        let now = self.local(&repo).map_err(|e| e.message)?;
        if json!(now) != row.change["from"] {
            return Err("Autonomy changed since the card was shown".to_string());
        }
        Ok(())
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(SET_USAGE))?;
        let mut given = args.clone();
        if let Some(map) = given.as_object_mut() {
            map.remove("consentId");
        }
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if stored.kind != AUTONOMY || stored.change["apply"] != json!({"op": op, "args": given}) {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self
            .consent
            .take_for_app(caller, id, AUTONOMY, Some(&stored.target))?;
        if let Err(why) = self.still_fits(&row) {
            self.consent.withdraw_use(&row);
            return Err(forbidden(&format!("It no longer fits: {why}."), "stale"));
        }
        match run(&given) {
            Ok(result) => {
                self.consent.finish_use(
                    &row,
                    Ok(
                        json!({"project": row.change["project"], "to": row.change["to"],
                        "done": true}),
                    ),
                );
                Ok(result)
            }
            Err(e) => {
                self.consent.finish_use(&row, Err(e.message.clone()));
                Err(e)
            }
        }
    }
}

struct Apply(Weak<AutonomyOps>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match self.0.upgrade() {
            Some(ops) => ops.still_fits(row),
            None => Err("stopping".to_string()),
        }
    }
}

impl OpGroup for AutonomyOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::PROJECTS_AUTONOMY => Some(OpSpec::AGENT_READ),
            ops::PROJECTS_AUTONOMY_REQUEST_SET => Some(OpSpec::AGENT_ACTS),
            ops::PROJECTS_AUTONOMY_SET => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::PROJECTS_AUTONOMY => self.read(args),
            ops::PROJECTS_AUTONOMY_REQUEST_SET => self.request(caller, args),
            ops::PROJECTS_AUTONOMY_SET if caller.tier == notchling_local_api::Tier::App => {
                self.set(args)
            }
            ops::PROJECTS_AUTONOMY_SET => {
                Err(forbidden("Only the Notchling app may do this.", "app_only"))
            }
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

impl Cited for AutonomyOps {
    fn claims(&self, op: &str, args: &Value) -> bool {
        cites(op, args)
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        AutonomyOps::apply(self, caller, op, args, run)
    }
}

#[cfg(test)]
#[path = "autonomy_ops_tests.rs"]
mod tests;
