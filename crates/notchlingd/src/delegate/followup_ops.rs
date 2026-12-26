use crate::acting_ops::bad;
use crate::cluster_dispatch_delegate::{cut, DelegateRunner, RealDelegate};
use crate::delegate_agent_view::agent_asks;
use crate::layout::Layout;
use crate::op_group::OpGroup;
use notchling_engine::delegate::followup;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::switches;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const TEXT_MAX: usize = 64 * 1024;
const LOG_MAX: usize = 4 * 1024 * 1024;
const CLAUDE_RUN: &str =
    "A Claude follow-up runs through notchling delegate followup, which picks the account; ask with dryRun to resolve it";
const OWN_FLAGS: [&str; 3] = ["--file", "--tool", "--"];

pub type PublicNames = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct DelegateFollowup {
    settings: PathBuf,
    runner: Arc<dyn DelegateRunner>,
    names: Option<PublicNames>,
}

impl DelegateFollowup {
    pub fn new(settings: PathBuf, runner: Arc<dyn DelegateRunner>) -> DelegateFollowup {
        DelegateFollowup {
            settings,
            runner,
            names: None,
        }
    }

    pub fn with_names(mut self, names: PublicNames) -> DelegateFollowup {
        self.names = Some(names);
        self
    }

    fn masked(&self, args: &Value, mut resolved: Vec<String>) -> Result<Vec<String>, ApiError> {
        if Self::flags(args)?.iter().any(|f| f == "--account") {
            return Ok(resolved);
        }
        let mut head = resolved.iter().take_while(|a| *a != "--");
        let Some(at) = head.position(|a| a == "--account") else {
            return Ok(resolved);
        };
        let public = self
            .names
            .as_ref()
            .and_then(|names| names(&resolved[at + 1]));
        resolved[at + 1] =
            public.ok_or_else(|| bad(notchling_locale::delegate::FOLLOWUP_ACCOUNT_GONE.get()))?;
        Ok(resolved)
    }

    pub fn for_daemon(layout: &Layout) -> DelegateFollowup {
        DelegateFollowup::new(
            layout.data_dir.join("settings.json"),
            Arc::new(RealDelegate::new(layout)),
        )
    }

    fn text<'a>(args: &'a Value, key: &str, max: usize) -> Result<Option<&'a str>, ApiError> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.len() <= max && !s.contains('\0') => Ok(Some(s.as_str())),
            Some(Value::String(_)) => Err(bad(format!("{key} is too long or has a NUL byte"))),
            Some(_) => Err(bad(format!("{key} is text"))),
        }
    }

    fn flags(args: &Value) -> Result<Vec<String>, ApiError> {
        let Some(list) = args.get("flags").filter(|f| !f.is_null()) else {
            return Ok(Vec::new());
        };
        let list = list
            .as_array()
            .and_then(|list| {
                list.iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>()
            })
            .ok_or_else(|| bad("flags is a list of strings"))?;
        match list.iter().find(|f| OWN_FLAGS.contains(&f.as_str())) {
            Some(flag) => Err(bad(format!("{flag} isn't a flag of delegate.followup"))),
            None => Ok(list),
        }
    }

    pub fn resolve(&self, args: &Value) -> Result<Vec<String>, ApiError> {
        let job = Self::text(args, "job", 256)?
            .filter(|j| !j.trim().is_empty() && !j.starts_with("--"))
            .ok_or_else(|| bad("delegate.followup takes a job: the session id of the job"))?;
        let text = Self::text(args, "text", TEXT_MAX)?
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| bad("delegate.followup takes the text to send"))?;
        let mut list = vec!["followup".to_string(), job.to_string()];
        if let Some(tool) = Self::text(args, "tool", 32)?.filter(|t| !t.is_empty()) {
            list.extend(["--tool".to_string(), tool.to_string()]);
        }
        list.extend(Self::flags(args)?);
        let prompt = match Self::text(args, "log", LOG_MAX)? {
            Some(log) => followup::with_log(text.to_string(), log),
            None => text.to_string(),
        };
        list.push("--".to_string());
        list.push(prompt);
        followup::rewrite(&list, &self.runner.records(), &|_| None).map_err(bad)
    }

    fn follow(&self, args: &Value, agent: bool) -> Result<Value, ApiError> {
        let mut resolved = self.resolve(args)?;
        if agent {
            resolved = self.masked(args, resolved)?;
        }
        if args.get("dryRun").and_then(Value::as_bool) == Some(true) {
            return Ok(json!({
                "dryRun": true,
                "op": ops::DELEGATE_FOLLOWUP,
                "would": "run",
                "args": resolved,
            }));
        }
        if resolved.first().and_then(|t| Tool::from_name(t)) == Some(Tool::Claude) {
            return Err(bad(CLAUDE_RUN));
        }
        let head: Vec<&str> = resolved
            .iter()
            .map(String::as_str)
            .take_while(|a| *a != "--")
            .collect();
        if !head.contains(&"--folder") {
            return Err(bad("--folder is needed: the job record has none"));
        }
        if let Some(tool) = resolved.first().and_then(|a| Tool::from_name(a)) {
            if switches::is_off(Some(&self.settings), tool) {
                return Err(ApiError::new(ErrorCode::Forbidden, switches::refusal(tool)));
            }
        }
        let (exit, out, err) = self.runner.run(&resolved);
        Ok(json!({
            "exit": exit,
            "out": cut(out),
            "err": cut(err),
            "args": resolved,
        }))
    }
}

impl OpGroup for DelegateFollowup {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::DELEGATE_FOLLOWUP).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELEGATE_FOLLOWUP => self.follow(args, agent_asks(caller, args)),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "followup_ops_tests.rs"]
mod tests;
