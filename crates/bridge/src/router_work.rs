use super::connection::Connection;
use super::router::Router;
use super::wire::BridgeFailure;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Body = Map<String, Value>;

const STEER_CHARS: usize = 2000;
const KEY_CHARS: usize = 128;
const ID_CHARS: usize = 128;
const ITEM_CHARS: usize = 320;
const EDIT_CHARS: usize = 8_000;
const STATES_MAX: usize = 12;
const ACTIONS: [&str; 4] = ["approve", "reject", "park", "retry"];

fn text<'a>(body: &'a Body, key: &str) -> Option<&'a str> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn named(body: &Body, key: &str) -> Result<Option<String>, BridgeFailure> {
    match text(body, key) {
        Some(value) if value.chars().count() > ID_CHARS => {
            Err(BridgeFailure::invalid(format!("\"{key}\" is too long.")))
        }
        Some(value) => Ok(Some(value.to_string())),
        None => Ok(None),
    }
}

fn needed(body: &Body, key: &str) -> Result<String, BridgeFailure> {
    named(body, key)?.ok_or_else(|| BridgeFailure::invalid(format!("Missing \"{key}\".")))
}

fn put(args: &mut Body, key: &str, value: Option<String>) {
    if let Some(value) = value {
        args.insert(key.to_string(), Value::from(value));
    }
}

fn number(body: &Body, key: &str) -> Option<Value> {
    body.get(key).and_then(Value::as_i64).map(Value::from)
}

impl Router {
    pub(crate) fn bots_read(&self, op: &str, body: &Body) -> Result<Value, BridgeFailure> {
        let mut args = Body::new();
        args.insert("bot".into(), needed(body, "bot")?.into());
        put(&mut args, "organization", named(body, "organization")?);
        match op {
            "bots.journal" => put(&mut args, "day", named(body, "day")?),
            "media.list" => put(&mut args, "kind", named(body, "kind")?),
            "media.thumb" | "media.get" => {
                args.insert("mediaId".into(), needed(body, "mediaId")?.into());
                for key in ["size", "offset", "length"] {
                    if let Some(n) = number(body, key) {
                        args.insert(key.into(), n);
                    }
                }
            }
            _ => {}
        }
        self.backend.work(op, Value::Object(args))
    }

    pub(crate) fn bots_revoke(
        &self,
        op: &str,
        body: &Body,
        connection: &Arc<Connection>,
    ) -> Result<Value, BridgeFailure> {
        let mut args = Body::new();
        let done = needed(body, "bot").and_then(|bot| {
            args.insert("bot".into(), bot.into());
            put(&mut args, "entry", named(body, "entry")?);
            put(&mut args, "organization", named(body, "organization")?);
            put(&mut args, "key", named(body, "key")?);
            self.backend.work(op, Value::Object(args))
        });
        let line = match &done {
            Ok(_) => op.to_string(),
            Err(_) => format!("{op}:refused"),
        };
        self.audit(connection, &line, None, None);
        done
    }

    pub(crate) fn fill_media(&self, data: &mut Value) {
        let Some(messages) = data.get_mut("messages").and_then(Value::as_array_mut) else {
            return;
        };
        let mut shelves: std::collections::HashMap<String, Option<Vec<Value>>> =
            std::collections::HashMap::new();
        for message in messages.iter_mut() {
            let named = message
                .get("text")
                .and_then(Value::as_str)
                .map(notchling_engine::bots::personal::media_text::markers)
                .unwrap_or_default();
            if named.is_empty() {
                continue;
            }
            let mut refs = Vec::new();
            for (bot, id) in named {
                let shelf = shelves.entry(bot.clone()).or_insert_with(|| {
                    self.backend
                        .work("media.list", serde_json::json!({"bot": bot}))
                        .ok()
                        .and_then(|v| v.get("items").and_then(Value::as_array).cloned())
                });
                let found = shelf.as_ref().and_then(|items| {
                    items
                        .iter()
                        .find(|i| i.get("id").and_then(Value::as_str) == Some(id.as_str()))
                });
                if let Some(item) = found {
                    let mut item = item.clone();
                    item["bot"] = Value::from(bot.clone());
                    refs.push(item);
                }
            }
            if !refs.is_empty() {
                message["media"] = Value::Array(refs);
            }
        }
    }

    pub(crate) fn bots_action_decide(
        &self,
        op: &str,
        body: &Body,
        connection: &Arc<Connection>,
    ) -> Result<Value, BridgeFailure> {
        let done = (|| {
            let mut args = Body::new();
            args.insert("bot".into(), needed(body, "bot")?.into());
            put(&mut args, "organization", named(body, "organization")?);
            args.insert("actionId".into(), needed(body, "actionId")?.into());
            let answer = needed(body, "answer")?;
            if !matches!(answer.as_str(), "allow_once" | "edit" | "deny") {
                return Err(BridgeFailure::invalid(
                    "answer is allow_once, edit or deny.",
                ));
            }
            args.insert("answer".into(), answer.into());
            if let Some(p) = body.get("payload").filter(|v| v.is_object()) {
                args.insert("payload".into(), p.clone());
            }
            if let Some(sha) = body.get("expectedSha256").filter(|v| v.is_string()) {
                args.insert("expectedSha256".into(), sha.clone());
            }
            self.backend.work(op, Value::Object(args))
        })();
        let line = match &done {
            Ok(_) => op.to_string(),
            Err(_) => format!("{op}:refused"),
        };
        self.audit(connection, &line, None, None);
        done
    }

    pub(crate) fn bots_verdict_edit(
        &self,
        op: &str,
        body: &Body,
        connection: &Arc<Connection>,
    ) -> Result<Value, BridgeFailure> {
        let done = (|| {
            if !self.backend.acting_on() {
                return Err(BridgeFailure::invalid(super::live::ACTING_OFF));
            }
            let mut args = Body::new();
            let item = text(body, "itemId")
                .filter(|v| v.chars().count() <= ITEM_CHARS)
                .ok_or_else(|| BridgeFailure::invalid("Missing \"itemId\"."))?;
            args.insert("itemId".into(), item.into());
            let words = body
                .get("text")
                .and_then(Value::as_str)
                .filter(|t| !t.trim().is_empty() && t.chars().count() <= EDIT_CHARS)
                .ok_or_else(|| BridgeFailure::invalid("\"text\" is empty or too long."))?;
            args.insert("text".into(), words.into());
            self.backend.work(op, Value::Object(args))
        })();
        let line = match &done {
            Ok(_) => op.to_string(),
            Err(_) => format!("{op}:refused"),
        };
        self.audit(connection, &line, None, None);
        done
    }

    pub(crate) fn bots_stop_all(
        &self,
        op: &str,
        body: &Body,
        connection: &Arc<Connection>,
    ) -> Result<Value, BridgeFailure> {
        let mut args = Body::new();
        let done = named(body, "key").and_then(|key| {
            put(&mut args, "key", key);
            self.backend.work(op, Value::Object(args))
        });
        let line = match &done {
            Ok(_) => op.to_string(),
            Err(_) => format!("{op}:refused"),
        };
        self.audit(connection, &line, None, None);
        done
    }

    pub(crate) fn work_read(&self, op: &str, body: &Body) -> Result<Value, BridgeFailure> {
        let mut args = Body::new();
        match op {
            "work.list" => {
                put(&mut args, "project", named(body, "project")?);
                if let Some(states) = body.get("states").and_then(Value::as_array) {
                    let states: Vec<Value> = states
                        .iter()
                        .filter_map(Value::as_str)
                        .take(STATES_MAX)
                        .map(Value::from)
                        .collect();
                    args.insert("states".into(), Value::Array(states));
                }
                put(&mut args, "before", named(body, "before")?);
                if let Some(limit) = number(body, "limit") {
                    args.insert("limit".into(), limit);
                }
            }
            "work.proof" => {
                args.insert("itemId".into(), needed(body, "itemId")?.into());
            }
            "work.get" => {
                args.insert("itemId".into(), needed(body, "itemId")?.into());
                for key in ["after", "limit"] {
                    if let Some(value) = number(body, key) {
                        args.insert(key.into(), value);
                    }
                }
            }
            "work.outputs" => {
                for key in ["itemId", "bot", "project", "before"] {
                    put(&mut args, key, named(body, key)?);
                }
            }
            _ => {
                args.insert("outputId".into(), needed(body, "outputId")?.into());
            }
        }
        self.backend.work(op, Value::Object(args))
    }

    pub(crate) fn work_act(
        &self,
        op: &str,
        body: &Body,
        connection: &Arc<Connection>,
    ) -> Result<Value, BridgeFailure> {
        let decided = self.work_decide(op, body, connection);
        let line = match &decided {
            Ok((line, _)) => line.clone(),
            Err((line, _)) => format!("{line}:refused"),
        };
        self.audit(connection, &line, None, None);
        decided.map(|(_, reply)| reply).map_err(|(_, e)| e)
    }

    fn work_decide(
        &self,
        op: &str,
        body: &Body,
        connection: &Connection,
    ) -> Result<(String, Value), (String, BridgeFailure)> {
        let fail = |line: &str, e: BridgeFailure| (line.to_string(), e);
        if op != "work.stop" && !self.backend.acting_on() {
            return Err(fail(op, BridgeFailure::invalid(super::live::ACTING_OFF)));
        }
        let mut args = Body::new();
        let mut line = op.to_string();
        let key = named(body, "key").map_err(|e| fail(op, e))?;
        if key
            .as_deref()
            .is_some_and(|k| k.chars().count() > KEY_CHARS)
        {
            return Err(fail(op, BridgeFailure::invalid("\"key\" is too long.")));
        }
        put(&mut args, "key", key);
        match op {
            "work.steer" => {
                args.insert(
                    "itemId".into(),
                    needed(body, "itemId").map_err(|e| fail(op, e))?.into(),
                );
                let said = text(body, "text")
                    .ok_or_else(|| fail(op, BridgeFailure::invalid("Missing \"text\".")))?;
                if said.chars().count() > STEER_CHARS {
                    return Err(fail(op, BridgeFailure::invalid("That note is too long.")));
                }
                args.insert("text".into(), said.into());
                put(
                    &mut args,
                    "forBot",
                    named(body, "forBot").map_err(|e| fail(op, e))?,
                );
            }
            "work.decide" => {
                args.insert(
                    "itemId".into(),
                    needed(body, "itemId").map_err(|e| fail(op, e))?.into(),
                );
                let action = needed(body, "action").map_err(|e| fail(op, e))?;
                if !ACTIONS.contains(&action.as_str()) {
                    return Err(fail(op, BridgeFailure::invalid("The action is not valid.")));
                }
                if action == "reject" {
                    args.insert("device".into(), connection.device_id().into());
                }
                line = format!("{op}:{action}");
                args.insert("action".into(), action.into());
            }
            _ => {
                put(
                    &mut args,
                    "itemId",
                    named(body, "itemId").map_err(|e| fail(op, e))?,
                );
                put(
                    &mut args,
                    "project",
                    named(body, "project").map_err(|e| fail(op, e))?,
                );
                if body.get("all").and_then(Value::as_bool) == Some(true) {
                    args.insert("all".into(), json!(true));
                }
                if !["itemId", "project", "all"]
                    .iter()
                    .any(|k| args.contains_key(*k))
                {
                    return Err(fail(
                        op,
                        BridgeFailure::invalid("Name an item, a project or all."),
                    ));
                }
            }
        }
        match self.backend.work(op, Value::Object(args)) {
            Ok(reply) => Ok((line, reply)),
            Err(e) => Err((line, e)),
        }
    }
}
