use crate::acting_events::who;
use crate::acting_ops::{answer_of, bad, now_ms, text_arg, ActingOps};
use crate::agent_runner::AgentHosts;
use notchling_engine::bridge::foreign::{AcpPermission, AGENT_PROMPT_PREFIX};
use notchling_engine::tools::acp::Permission;
use notchling_engine::tools::notchling_agent::list::{self as agent_list, ROW_PREFIX};
use notchling_engine::tools::notchling_agent::RunError;
use notchling_engine::transcript::agent as agent_transcript;
use notchling_events::kinds::agents::{AnswerKind, PromptKind};
use notchling_events::{Ref, Session};
use notchling_local_api::{ApiError, Caller, ErrorCode};
use serde_json::{json, Value};
use std::sync::Arc;

pub const PROMPT_PREFIX: &str = AGENT_PROMPT_PREFIX;
pub const ALREADY: &str = "Already answered";
const REASON_CHARS: usize = 500;

pub struct AskView {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
}

pub trait AskDesk: Send + Sync {
    fn raise(&self, session: &str, rpc: &str, question: &str, options: &[String], folder: &str);
    fn withdraw(&self, session: &str, rpc: &str);
    fn open_ask(&self, session: &str) -> Option<AskView>;
    fn answer_row(&self, id: &str, text: Option<&str>, choice: Option<u8>) -> Result<bool, String>;
}

pub type Folders = Arc<dyn Fn(&str) -> String + Send + Sync>;

pub fn row_id(session: &str) -> String {
    format!("{ROW_PREFIX}{session}")
}

pub fn prompt_id(session: &str, rpc: &str) -> String {
    format!("{PROMPT_PREFIX}{}:{rpc}", row_id(session))
}

pub fn parse_prompt(id: &str) -> Option<(String, String)> {
    let rest = id.strip_prefix(PROMPT_PREFIX)?;
    let rest = rest.strip_prefix(ROW_PREFIX)?;
    let (session, rpc) = rest.split_once(':')?;
    (!session.is_empty() && !rpc.is_empty()).then(|| (session.to_string(), rpc.to_string()))
}

pub fn prompt_json(session: &str, folder: &str, p: &Permission) -> Value {
    let card = p.to_json();
    let summary = match card["title"].as_str() {
        Some(title) if !title.is_empty() => card["title"].clone(),
        _ => card["toolName"].clone(),
    };
    let mut data = json!({
        "id": prompt_id(session, &p.rpc_text()),
        "sessionId": row_id(session),
        "tool": "notchling",
        "kind": "permission",
        "toolName": card["toolName"],
        "summary": summary,
        "title": card["title"],
        "detail": card["input"],
        "input": card["input"],
        "canAlwaysAllow": p.options.iter().any(|o| o.kind == "allow_always"),
        "question": null,
        "cwd": folder,
        "transcriptPath": "",
        "createdMs": now_ms(),
    });
    for key in ["rpcId", "options", "diff"] {
        data[key] = card[key].clone();
    }
    data
}

pub fn resolved_json(session: &str, rpc: &str, outcome: &str) -> Value {
    let by = match outcome {
        "timeout" => "timeout",
        "cancelled" => "stopped",
        _ => "app",
    };
    json!({"id": prompt_id(session, rpc), "sessionId": row_id(session), "tool": "notchling",
           "outcome": outcome, "by": by})
}

fn answer_kind(kind: &str) -> AnswerKind {
    match kind {
        "allow_always" => AnswerKind::AllowAlways,
        k if k.starts_with("allow") => AnswerKind::AllowOnce,
        _ => AnswerKind::Deny,
    }
}

pub(crate) fn already() -> ApiError {
    bad(ALREADY).with_reason("already_answered")
}

fn no_prompt_id() -> ApiError {
    bad("Allowing needs the prompt's id. Read it with prompts.list and send it: the prompt's id as id, or its rpcId with the row's id.")
        .with_reason("no_prompt_id")
}

fn no_ask_id() -> ApiError {
    bad("Answering needs the question's id. Read it with session.question and send its askId.")
        .with_reason("no_prompt_id")
}

fn failed(e: RunError) -> ApiError {
    ApiError::new(ErrorCode::Failed, e.to_string())
}

impl AgentHosts {
    pub fn folder_of(&self, id: &str) -> String {
        agent_list::find(&self.setup.home, id)
            .and_then(|path| agent_transcript::meta(&path.to_string_lossy()))
            .map(|meta| meta.cwd)
            .unwrap_or_default()
    }

    pub fn attach_asks(self: &Arc<Self>, desk: Arc<dyn AskDesk>) {
        let hosts = Arc::downgrade(self);
        let folders: Folders =
            Arc::new(move |id| hosts.upgrade().map(|h| h.folder_of(id)).unwrap_or_default());
        self.sink.attach(desk, folders);
    }

    pub fn prompts(&self) -> Vec<Value> {
        self.runner
            .hosts()
            .iter()
            .filter_map(|id| {
                let waiting = self.runner.permission(id)?;
                Some(prompt_json(id, &self.folder_of(id), &waiting))
            })
            .collect()
    }

    pub fn permission_answer(
        &self,
        id: &str,
        rpc: Option<&str>,
        option: Option<&str>,
    ) -> Result<Value, ApiError> {
        let epoch = self.admit()?;
        let session = crate::agent_runner::bare(id);
        let waiting = self.runner.permission(session).ok_or_else(already)?;
        let unnamed = rpc.is_none();
        let rpc = rpc.map_or_else(|| waiting.rpc_text(), String::from);
        if waiting.rpc_text() != rpc {
            return Err(already());
        }
        let kind = option
            .and_then(|o| waiting.option(o))
            .map(|o| o.kind.clone());
        if option.is_some() && kind.is_none() {
            return Err(bad("That isn't one of the prompt's choices."));
        }
        if unnamed && kind.as_deref().is_some_and(|k| !k.starts_with("reject")) {
            return Err(no_prompt_id());
        }
        let made = self.runner.answer_permission(session, &rpc, option);
        self.settled(epoch, Ok(()))?;
        match made {
            Ok(outcome) => Ok(
                json!({"outcome": outcome, "promptId": prompt_id(session, &rpc),
                "kind": kind, "tool": waiting.call.name}),
            ),
            Err(RunError::Refused(why)) if why.starts_with("no permission") => Err(already()),
            Err(other) => Err(failed(other)),
        }
    }

    pub fn ask_items(&self, id: &str) -> Option<Value> {
        let view = self
            .sink
            .desk()?
            .open_ask(&row_id(crate::agent_runner::bare(id)))?;
        Some(json!({"items": [{"header": "", "question": view.question,
            "options": view.options, "details": [], "multiSelect": false}], "askId": view.id}))
    }

    pub fn ask_answer(&self, id: &str, answers: &Value, ask: &str) -> Result<Value, ApiError> {
        let desk = self.sink.desk().ok_or_else(already)?;
        let view = desk
            .open_ask(&row_id(crate::agent_runner::bare(id)))
            .filter(|view| ask == view.id)
            .ok_or_else(already)?;
        let (text, choice) = match answers.as_array().and_then(|a| a.first()) {
            Some(Value::String(text)) => (Some(text.as_str()), None),
            Some(Value::Array(numbers)) if numbers.len() == 1 => {
                let n = numbers[0]
                    .as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| bad("answers is an option number or text"))?;
                (None, Some(n))
            }
            _ => return Err(bad("answers is [[option number]] or [text]")),
        };
        match desk.answer_row(&view.id, text, choice) {
            Ok(true) => Ok(json!({"answered": "ask", "askId": view.id})),
            Ok(false) => Err(already()),
            Err(why) => Err(ApiError::new(ErrorCode::Failed, why)),
        }
    }
}

fn reason_arg(args: &Value) -> Result<(), ApiError> {
    match args.get("reason") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(r)) if r.chars().count() <= REASON_CHARS => Ok(()),
        _ => Err(bad("reason is text of at most 500 characters")),
    }
}

pub(crate) fn is_agent_prompt(id: &str) -> bool {
    id.starts_with(PROMPT_PREFIX) || crate::outbox_ops::is_notchling_row(id)
}

pub(crate) fn pick(
    waiting: &Permission,
    rpc: Option<&str>,
    decision: &str,
) -> Result<(String, Option<String>), ApiError> {
    let wanted: &[&str] = match decision {
        "allow" => &["allow_once", "allow_session"],
        "always" => &["allow_always"],
        "deny" => &["reject_once"],
        _ => return Err(bad("decision is allow, deny or always")),
    };
    if rpc.is_none() && decision != "deny" {
        return Err(no_prompt_id());
    }
    let current = waiting.rpc_text();
    if rpc.is_some_and(|rpc| rpc != current) {
        return Err(already());
    }
    let named = (decision == "always")
        .then(|| waiting.option("allow_always"))
        .flatten()
        .filter(|o| o.kind == "allow_always");
    let option = named
        .or_else(|| {
            wanted
                .iter()
                .find_map(|kind| waiting.options.iter().find(|o| o.kind == *kind))
        })
        .map(|o| o.id.clone());
    if option.is_none() && decision != "deny" {
        return Err(bad("That prompt has no such choice."));
    }
    Ok((current, option))
}

impl ActingOps {
    pub fn agent_compacting(&self, row: &str) -> bool {
        crate::outbox_ops::is_hosted_row(row)
            && self.hosts().is_ok_and(|hosts| hosts.compacting(row))
    }

    pub fn agent_waiting(&self, row: &str) -> Option<AcpPermission> {
        if !crate::outbox_ops::is_hosted_row(row) {
            return None;
        }
        let hosts = self.hosts().ok()?;
        let waiting = hosts.runner.permission(crate::agent_runner::bare(row))?;
        Some(AcpPermission {
            rpc_id: waiting.rpc_text(),
            call: waiting.call,
            options: waiting.options,
        })
    }

    pub(crate) fn agent_permission(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        reason_arg(args)?;
        let id = text_arg(args, "id")?;
        if !crate::outbox_ops::is_notchling_row(id) {
            return Err(bad(
                "agent.permission takes {\"id\": \"notchling:<id>\", \"rpcId\"?: text, \"optionId\": text}",
            ));
        }
        let rpc = args.get("rpcId").and_then(Value::as_str);
        let option = match args.get("optionId") {
            None | Some(Value::Null) => None,
            Some(Value::String(o)) => Some(o.as_str()),
            Some(_) => return Err(bad("optionId is text")),
        };
        let out = self.hosts()?.permission_answer(id, rpc, option)?;
        self.note_agent_prompt(id, &out, &who(caller, args));
        Ok(out)
    }

    pub(crate) fn agent_decision(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        reason_arg(args)?;
        let decision = text_arg(args, "decision")?;
        let id = text_arg(args, "id")?;
        let (row, rpc) = match parse_prompt(id) {
            Some((session, rpc)) => (row_id(&session), Some(rpc)),
            None => (
                id.to_string(),
                args.get("rpc_id")
                    .or_else(|| args.get("rpcId"))
                    .and_then(Value::as_str)
                    .map(String::from),
            ),
        };
        let hosts = self.hosts()?;
        let waiting = hosts
            .runner
            .permission(crate::agent_runner::bare(&row))
            .ok_or_else(already)?;
        let (rpc, option) = pick(&waiting, rpc.as_deref(), decision)?;
        let out = hosts.permission_answer(&row, Some(&rpc), option.as_deref())?;
        self.note_agent_prompt(&row, &out, &who(caller, args));
        Ok(out)
    }

    pub(crate) fn agent_question(&self, id: &str) -> Result<Value, ApiError> {
        self.hosts()?
            .ask_items(id)
            .ok_or_else(|| bad("No question is open in that session.").with_reason("no_question"))
    }

    pub(crate) fn agent_answer(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?;
        let answers = args
            .get("answers")
            .ok_or_else(|| bad("answers is needed"))?;
        let ask = match args.get("askId") {
            None | Some(Value::Null) => return Err(no_ask_id()),
            Some(Value::String(ask)) => ask.as_str(),
            Some(_) => return Err(bad("askId is text")),
        };
        let out = self.hosts()?.ask_answer(id, answers, ask)?;
        self.note_answered(
            Ref::<Session>::new(id),
            PromptKind::Question,
            None,
            crate::acting_ops::typed_or_picked(answers),
            &who(caller, args),
            None,
        );
        Ok(out)
    }

    fn note_agent_prompt(&self, row: &str, out: &Value, who: &crate::acting_events::Who) {
        let kind = out["kind"].as_str().unwrap_or("reject_once");
        let decision = match answer_kind(kind) {
            AnswerKind::AllowAlways => "always",
            AnswerKind::AllowOnce => "allow",
            _ => "deny",
        };
        self.note_answered(
            Ref::<Session>::new(row),
            PromptKind::Permission,
            out["tool"].as_str(),
            answer_of(decision),
            who,
            None,
        );
    }
}

#[cfg(test)]
#[path = "cards_tests.rs"]
pub(crate) mod tests;
