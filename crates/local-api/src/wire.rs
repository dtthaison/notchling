use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fmt;

pub const API_VERSION: u32 = 1;

pub mod ops;

pub mod topics;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    App,
    Cli,
    Hook,
    Node,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    App,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    UnknownOp,
    Forbidden,
    NeedsApproval,
    Internal,
    Unimplemented,
    Unavailable,
    Failed,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "bad_request",
            ErrorCode::UnknownOp => "unknown_op",
            ErrorCode::Forbidden => "forbidden",
            ErrorCode::NeedsApproval => "needs_approval",
            ErrorCode::Internal => "internal",
            ErrorCode::Unimplemented => "unimplemented",
            ErrorCode::Unavailable => "unavailable",
            ErrorCode::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ApiError {
        ApiError {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> ApiError {
        self.data = Some(data);
        self
    }

    pub fn with_reason(mut self, reason: &str) -> ApiError {
        let mut data = match self.data.take() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        data.insert("reason".into(), Value::String(reason.to_string()));
        self.data = Some(Value::Object(data));
        self
    }

    pub fn with_field(mut self, name: &str, value: Value) -> ApiError {
        let mut data = match self.data.take() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        data.insert(name.into(), value);
        self.data = Some(Value::Object(data));
        self
    }

    pub fn bad_request(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorCode::BadRequest, message)
    }

    pub fn internal(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorCode::Internal, message)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for ApiError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub op: String,
    #[serde(default)]
    pub args: Value,
}

impl Request {
    pub fn parse(line: &[u8]) -> Result<Request, (u64, ApiError)> {
        let value: Value = serde_json::from_slice(line)
            .map_err(|e| (0, ApiError::bad_request(format!("not JSON: {e}"))))?;
        let id = value.get("id").and_then(Value::as_u64).unwrap_or(0);
        serde_json::from_value(value)
            .map_err(|e| (id, ApiError::bad_request(format!("not a request: {e}"))))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub client: ClientKind,
    pub version: String,
    pub api: u32,
    #[serde(default, rename = "maxLine", skip_serializing_if = "Option::is_none")]
    pub max_line: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloReply {
    pub api: u32,
    pub daemon: String,
    pub tier: Tier,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCounts {
    pub app: u32,
    pub cli: u32,
    pub hook: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatus {
    pub version: String,
    pub pid: u32,
    pub uptime_secs: u64,
    pub clients: ClientCounts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<OpenFiles>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections: Option<OpenConnections>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenConnections {
    pub open: u64,
    pub limit: u64,
    #[serde(default)]
    pub unserved: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenFiles {
    pub open: u64,
    pub limit: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscribe {
    pub topics: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub event: String,
    #[serde(default)]
    pub data: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Reply {
        id: u64,
        result: Result<Value, ApiError>,
    },
    Event(Event),
}

impl Incoming {
    pub fn parse(line: &[u8]) -> Result<Incoming, String> {
        Incoming::parse_with_extras(line).map(|(incoming, _)| incoming)
    }

    pub fn parse_with_extras(line: &[u8]) -> Result<(Incoming, Map<String, Value>), String> {
        let value: Value = serde_json::from_slice(line).map_err(|e| format!("not JSON: {e}"))?;
        let Value::Object(mut map) = value else {
            return Err("not an object".into());
        };
        if let Some(name) = map.get("event").and_then(Value::as_str) {
            let event = name.to_string();
            let data = map.remove("data").unwrap_or(Value::Null);
            map.remove("event");
            return Ok((Incoming::Event(Event { event, data }), map));
        }
        let id = map
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("a reply without an id")?;
        map.remove("id");
        let result = match (map.remove("err"), map.remove("ok")) {
            (Some(err), _) => {
                Err(serde_json::from_value(err).map_err(|e| format!("a bad error: {e}"))?)
            }
            (None, Some(ok)) => Ok(ok),
            (None, None) => return Err("a reply with neither ok nor err".into()),
        };
        Ok((Incoming::Reply { id, result }, map))
    }
}

pub fn ok_reply(id: u64, result: Value) -> Value {
    json!({ "id": id, "ok": result })
}

pub fn err_reply(id: u64, error: &ApiError) -> Value {
    let mut err = json!({ "code": error.code.as_str(), "message": error.message });
    if let (Some(data), Some(map)) = (&error.data, err.as_object_mut()) {
        map.insert("data".to_owned(), data.clone());
    }
    json!({ "id": id, "err": err })
}

pub fn event_line(event: &str, data: &Value) -> Value {
    json!({ "event": event, "data": data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outbox_names_are_on_the_wire() {
        assert_eq!(ops::SESSION_SEND, "session.send");
        assert_eq!(ops::OUTBOX_LIST, "outbox.list");
        assert_eq!(ops::OUTBOX_EDIT, "outbox.edit");
        assert_eq!(ops::OUTBOX_REMOVE, "outbox.remove");
        assert_eq!(ops::OUTBOX_RESEND, "outbox.resend");
        assert_eq!(ops::OUTBOX_DISCARD, "outbox.discard");
        assert_eq!(ops::OUTBOX_HOLD, "outbox.hold");
        assert_eq!(topics::OUTBOX, "outbox");
        assert_eq!(topics::OUTBOX_CHANGED, "outbox.changed");
        assert_eq!(topics::OUTBOX_REMOVED, "outbox.removed");
    }

    #[test]
    fn the_ask_names_are_on_the_wire() {
        assert_eq!(ops::ASK_OPEN, "ask.open");
        assert_eq!(ops::ASK_WAIT, "ask.wait");
        assert_eq!(ops::ASK_MINE, "ask.mine");
        assert_eq!(ops::ASK_ANSWER, "ask.answer");
        assert_eq!(ops::ASK_DISMISS, "ask.dismiss");
        assert_eq!(ops::ASK_LIST, "ask.list");
        assert_eq!(ops::ASK_WITHDRAW, "ask.withdraw");
        assert_eq!(topics::ASKS, "asks");
        assert_eq!(topics::ASK_CHANGED, "ask.changed");
        assert_eq!(topics::ASK_REMOVED, "ask.removed");
    }

    #[test]
    fn a_request_reads_with_default_args() {
        let r = Request::parse(br#"{"id":7,"op":"sessions.list"}"#).unwrap();
        assert_eq!(r.id, 7);
        assert_eq!(r.op, "sessions.list");
        assert_eq!(r.args, Value::Null);
    }

    #[test]
    fn a_bad_request_keeps_its_id_when_it_has_one() {
        let (id, e) = Request::parse(br#"{"id":9,"op":5}"#).unwrap_err();
        assert_eq!(id, 9);
        assert_eq!(e.code, ErrorCode::BadRequest);
        let (id, _) = Request::parse(b"\xff\xfe garbage").unwrap_err();
        assert_eq!(id, 0);
    }

    #[test]
    fn replies_and_events_round_trip() {
        let ok = serde_json::to_vec(&ok_reply(3, json!(null))).unwrap();
        assert_eq!(
            Incoming::parse(&ok).unwrap(),
            Incoming::Reply {
                id: 3,
                result: Ok(Value::Null)
            }
        );
        let e = ApiError::new(ErrorCode::NeedsApproval, "no app attached");
        let err = serde_json::to_vec(&err_reply(4, &e)).unwrap();
        assert_eq!(
            Incoming::parse(&err).unwrap(),
            Incoming::Reply {
                id: 4,
                result: Err(e)
            }
        );
        let ev = serde_json::to_vec(&event_line("sessions.changed", &json!([1]))).unwrap();
        assert_eq!(
            Incoming::parse(&ev).unwrap(),
            Incoming::Event(Event {
                event: "sessions.changed".into(),
                data: json!([1])
            })
        );
    }

    #[test]
    fn an_error_may_carry_data_and_one_without_still_reads_the_old_way() {
        let plain = ApiError::new(ErrorCode::Failed, "no");
        assert_eq!(
            err_reply(2, &plain),
            json!({"id": 2, "err": {"code": "failed", "message": "no"}}),
            "nothing is added when there is no data"
        );
        let held = ApiError::new(ErrorCode::Failed, "no").with_data(json!({"box": "a draft"}));
        let line = serde_json::to_vec(&err_reply(5, &held)).unwrap();
        assert_eq!(
            Incoming::parse(&line).unwrap(),
            Incoming::Reply {
                id: 5,
                result: Err(held)
            }
        );
        let old = br#"{"id":6,"err":{"code":"failed","message":"no"}}"#;
        assert_eq!(
            Incoming::parse(old).unwrap(),
            Incoming::Reply {
                id: 6,
                result: Err(plain)
            }
        );
    }

    #[test]
    fn error_codes_are_the_wire_names() {
        let text = serde_json::to_string(&ErrorCode::NeedsApproval).unwrap();
        assert_eq!(text, "\"needs_approval\"");
        for code in [
            ErrorCode::BadRequest,
            ErrorCode::UnknownOp,
            ErrorCode::Forbidden,
            ErrorCode::NeedsApproval,
            ErrorCode::Internal,
        ] {
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                Value::String(code.as_str().into())
            );
        }
    }

    #[test]
    fn the_m3_codes_are_wire_names_too() {
        for (code, name) in [
            (ErrorCode::Unimplemented, "unimplemented"),
            (ErrorCode::Unavailable, "unavailable"),
            (ErrorCode::Failed, "failed"),
        ] {
            assert_eq!(code.as_str(), name);
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                Value::String(name.into())
            );
        }
        assert_eq!(ops::SETTINGS_SET_ACTING, "settings.set_acting");
        assert_eq!(ops::HOOK_REQUEST, "hook.request");
        assert_eq!(ops::INSTALL_PLAN, "install.plan");
        assert_eq!(ops::INSTALL_APPLY, "install.apply");
        assert_eq!(ops::INSTALL_REMOVE, "install.remove");
        assert_eq!(topics::PROMPT_PENDING, "prompt.pending");
        assert_eq!(topics::PROMPT_RESOLVED, "prompt.resolved");
    }

    #[test]
    fn the_phase_8_ops_and_topics_keep_their_names() {
        for (have, want) in [
            (ops::MACHINES_LIST, "machines.list"),
            (ops::MACHINES_CHECK, "machines.check"),
            (ops::MACHINES_PLAN, "machines.plan"),
            (ops::MACHINES_PEERS, "machines.peers"),
            (ops::MACHINES_REMOTE, "machines.remote"),
            (ops::MACHINES_REQUEST, "machines.request"),
            (ops::MACHINES_UPDATE, "machines.update"),
            (ops::MACHINES_UPDATE_STATUS, "machines.update.status"),
            (ops::CLUSTER_ADD, "cluster.add"),
            (ops::CLUSTER_ADD_STATUS, "cluster.add.status"),
            (ops::MACHINES_APPLY, "machines.apply"),
            (ops::NETWORK_LIST, "network.list"),
            (ops::INSTALL_REQUEST, "install.request"),
            (ops::COST_REQUEST, "cost.request"),
            (ops::VERSIONS_REQUEST, "versions.request"),
            (ops::EMBED_REQUEST, "embed.request"),
            (ops::AGENT_STATE, "agent.state"),
            (ops::AGENT_TRUST, "agent.trust"),
            (ops::AGENT_PERMISSION, "agent.permission"),
            (ops::AGENT_REVIEWED, "agent.reviewed"),
            (ops::AGENT_SET_OPTION, "agent.set_option"),
            (ops::AGENT_ENDPOINTS, "agent.endpoints"),
            (ops::AGENT_ENDPOINT_TEST, "agent.endpoint.test"),
            (ops::AGENT_ENDPOINT_REQUEST, "agent.endpoint.request"),
            (ops::AGENT_ENDPOINT_SAVE, "agent.endpoint.save"),
            (ops::AGENT_ENDPOINT_REMOVE, "agent.endpoint.remove"),
            (ops::AGENT_MCP_LIST, "agent.mcp.list"),
            (ops::AGENT_MCP_SET, "agent.mcp.set"),
            (ops::AGENT_MCP_REMOVE, "agent.mcp.remove"),
            (ops::AGENT_MCP_REQUEST, "agent.mcp.request"),
            (ops::CLAUDE_MCP_LIST, "claude.mcp.list"),
            (ops::CLAUDE_MCP_REQUEST, "claude.mcp.request"),
            (ops::CLAUDE_MCP_ADD, "claude.mcp.add"),
            (ops::CLAUDE_MCP_REMOVE, "claude.mcp.remove"),
            (ops::CLAUDE_MCP_LOGIN, "claude.mcp.login"),
            (topics::MACHINES, "machines"),
            (topics::MACHINES_CHANGED, "machines.changed"),
        ] {
            assert_eq!(have, want);
        }
    }

    #[test]
    fn hello_reads_the_plan_shape() {
        let h: Hello =
            serde_json::from_str(r#"{"client":"cli","version":"0.1.0","api":1}"#).unwrap();
        assert_eq!(h.client, ClientKind::Cli);
        let r = HelloReply {
            api: 1,
            daemon: "0.1.0".into(),
            tier: Tier::Agent,
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"api":1,"daemon":"0.1.0","tier":"agent"})
        );
    }
}
