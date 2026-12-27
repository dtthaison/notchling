use super::{
    bad, check_model, message_of, text_of, tool_word, word_ok, Action, Runner, SessionAsks,
    START_USAGE,
};
use crate::agent_launch::check_pick;
use crate::session_children::Child;
use notchling_agent::defaults::Defaults;
use notchling_engine::consent::Consent;
use notchling_engine::contract::session_start::{
    self, FolderTrust, Models, Part, Start, StartError, StartHost,
};
use notchling_engine::contract::Tool;
use notchling_local_api::{ApiError, Caller, ErrorCode};
use serde_json::{json, Value};

pub const DEFAULT_TOOL: &str = "claude";
const NOT_STARTED: &str = "the session didn't start";

struct Hands<'a>(&'a Runner);

impl StartHost for Hands<'_> {
    fn run(&self, op: &str, args: &Value) -> Result<Value, StartError> {
        (self.0)(op, args)
            .map_err(|e| StartError::Host(serde_json::to_value(e).unwrap_or(Value::Null)))
    }
}

fn not_started() -> ApiError {
    ApiError::new(ErrorCode::Failed, NOT_STARTED)
}

fn refused(e: StartError) -> ApiError {
    match e {
        StartError::Usage(why) => bad(why).with_reason("usage"),
        StartError::Host(said) => serde_json::from_value(said).unwrap_or_else(|_| not_started()),
        StartError::NoSession => not_started(),
    }
}

fn tool_of(change: &Value) -> Option<Tool> {
    change["tool"].as_str().and_then(Tool::parse)
}

fn asked(args: &Value, folder: &str, models: Models) -> Result<Start, ApiError> {
    let word = |part: Part| match args.get(part.key()) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if models == Models::OfEndpoint || word_ok(s) => Ok(Some(s.clone())),
        _ => Err(bad(START_USAGE)),
    };
    let message = match args.get(Part::Message.key()) {
        None | Some(Value::Null) => None,
        Some(_) => Some(message_of(args, Part::Message.key(), START_USAGE)?),
    };
    let terminal = match args.get(Part::Terminal.key()) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(on)) => *on,
        _ => return Err(bad(START_USAGE)),
    };
    Ok(Start {
        folder: folder.to_string(),
        message,
        model: word(Part::Model)?,
        effort: word(Part::Effort)?,
        mode: word(Part::Mode)?,
        endpoint: word(Part::Endpoint)?,
        terminal,
        trusts: false,
    })
}

impl SessionAsks {
    pub(super) fn start(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate(args)?;
        let folder = text_of(args, "folder", START_USAGE)?;
        if !folder.starts_with('/') || folder.contains('\0') {
            return Err(bad(START_USAGE));
        }
        let word = args.get("tool").and_then(Value::as_str);
        let tool = tool_word(word.unwrap_or(DEFAULT_TOOL))
            .and_then(Tool::parse)
            .ok_or_else(|| bad(START_USAGE))?;
        let starter = session_start::of(tool);
        let start = asked(args, folder, starter.models())?;
        if let Some(why) = session_start::misfit(starter, &start) {
            return Err(bad(why).with_reason("usage"));
        }
        let pick = if starter.models() == Models::OfEndpoint {
            let named = |name: &str| self.dir.endpoint(name);
            Some(check_pick(args, false, &self.dir.agent_defaults(), named)?)
        } else {
            check_model(self.dir.as_ref(), tool, start.model.as_deref())?;
            None
        };
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, folder)?;
        if !self.dir.folder_exists(folder) {
            return Err(bad("That folder doesn't exist.").with_reason("bad_value"));
        }
        let trust = starter.folder_trust();
        let untrusted = trust != FolderTrust::NotAsked && !self.dir.trusted(tool.name(), folder);
        let trusts = untrusted && trust == FolderTrust::GivenOnYes;
        let mut change = json!({
            "action": Action::Start.word(), "tool": tool.name(), "folder": folder, "name": folder,
            "model": start.model, "message": start.message, "organization": organization,
            "trusts": trusts,
        });
        if let Some(effort) = &start.effort {
            change["effort"] = json!(effort);
        }
        if let Some(pick) = &pick {
            if let (Some(map), Some(extra)) = (change.as_object_mut(), pick.change().as_object()) {
                map.extend(extra.clone());
            }
            change["host"] = json!(self.host_of(&pick.endpoint));
        }
        if start.terminal {
            change["terminal"] = json!(true);
        }
        if trust == FolderTrust::Told {
            change["untrusted"] = json!(untrusted);
        }
        starter
            .check(&Start::of(&change), &Hands(&self.run))
            .map_err(refused)?;
        self.open(caller, args, Action::Start, folder, change, trusts)
    }

    fn host_of(&self, endpoint: &str) -> String {
        self.dir
            .endpoint(endpoint)
            .map(|e| e.host)
            .unwrap_or_default()
    }

    pub(super) fn run_start(&self, row: &Consent) -> Result<Value, ApiError> {
        let tool = tool_of(&row.change).ok_or_else(not_started)?;
        let start = Start::of(&row.change);
        let started = session_start::of(tool)
            .start(&start, &Hands(&self.run))
            .map_err(refused)?;
        let parent = row.session.clone().filter(|_| row.verified);
        if let (Some(parent), Some(id)) = (parent, &started.session) {
            self.children.record(
                id,
                Child {
                    started_by: parent,
                    tool: tool.name().to_string(),
                    folder: start.folder,
                    started_ms: (self.clock)(),
                    stopped_ms: None,
                },
            );
        }
        Ok(
            json!({"session": started.session, "tool": tool.name(), "started": true,
            "messageQueued": started.message_queued}),
        )
    }

    pub(super) fn start_is_slow(change: &Value) -> bool {
        change["action"] == json!(Action::Start.word())
            && tool_of(change).is_some_and(|tool| session_start::of(tool).starts_slowly())
    }

    pub(super) fn start_still_fits(&self, change: &Value) -> Result<(), String> {
        let folder = change["folder"].as_str().unwrap_or_default();
        if !self.dir.folder_exists(folder) {
            return Err("the folder is gone".to_string());
        }
        let tool = tool_of(change).ok_or_else(|| "no such tool".to_string())?;
        if session_start::of(tool).models() != Models::OfEndpoint {
            return Ok(());
        }
        let pick = check_pick(change, true, &Defaults::default(), |name| {
            self.dir.endpoint(name)
        })
        .map_err(|e| e.message)?;
        if self.host_of(&pick.endpoint) == change["host"].as_str().unwrap_or_default() {
            return Ok(());
        }
        Err(format!(
            "the endpoint {} changed its address",
            pick.endpoint
        ))
    }
}
