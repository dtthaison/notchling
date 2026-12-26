use notchling_cluster::Qualified;
use notchling_engine::contract::Tool;
use notchling_engine::transcript::model::Conversation;
use notchling_local_api::ops;
use serde_json::{json, Value};

use super::acp_permission::{AcpPermission, AcpTool};
use crate::acting::Request;
use crate::chat::remote::SHELL_PREFIX;

pub const CODEX_PREFIX: &str = "codex:";
pub const AGY_PREFIX: &str = "agy:";
pub const CODEX_DRAFT_PREFIX: &str = "codex-new:";
pub const AGY_DRAFT_PREFIX: &str = "agy-new:";
pub const CLAUDE_DRAFT_PREFIX: &str = "claude-new:";
pub const NOTCHLING_PREFIX: &str = "notchling:";
pub const NOTCHLING_DRAFT_PREFIX: &str = "notchling-new:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTool {
    Claude,
    Codex,
    Agy,
    Notchling,
}

impl RowTool {
    const BY_TOOL: [RowTool; 4] = [
        RowTool::Claude,
        RowTool::Codex,
        RowTool::Agy,
        RowTool::Notchling,
    ];

    pub fn of(row_id: &str) -> Option<RowTool> {
        let bare = Qualified::parse(row_id).map(|q| q.id);
        let row_id = bare.as_deref().unwrap_or(row_id);
        if row_id.starts_with(notchling_engine::bots::personal::chat_view::ROW_PREFIX) {
            return Some(RowTool::Notchling);
        }
        if row_id.starts_with(SHELL_PREFIX) {
            return Some(RowTool::Claude);
        }
        Tool::of_session(row_id).map(|tool| RowTool::BY_TOOL[tool.index()])
    }

    pub fn name(self) -> &'static str {
        match self {
            RowTool::Claude => "Claude Code",
            RowTool::Codex => "Codex",
            RowTool::Agy => "Antigravity",
            RowTool::Notchling => "Notchling Agent",
        }
    }
}

pub fn is_draft(row_id: &str) -> bool {
    row_id.starts_with(CODEX_DRAFT_PREFIX)
        || row_id.starts_with(AGY_DRAFT_PREFIX)
        || row_id.starts_with(CLAUDE_DRAFT_PREFIX)
        || row_id.starts_with(NOTCHLING_DRAFT_PREFIX)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pick {
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn with_pick(mut args: Value, pick: &Pick) -> Value {
    if let Some(model) = &pick.model {
        args["model"] = json!(model);
    }
    if let Some(effort) = &pick.effort {
        args["effort"] = json!(effort);
    }
    args
}

pub fn codex_send(id: &str, text: &str, pick: &Pick) -> Request {
    Request {
        op: ops::CODEX_SEND,
        args: with_pick(json!({ "id": id, "text": text }), pick),
    }
}

pub fn codex_send_draft(draft: &str, folder: &str, text: &str, pick: &Pick) -> Request {
    Request {
        op: ops::CODEX_SEND,
        args: with_pick(
            json!({ "draft_folder": folder, "text": text, "draft": draft }),
            pick,
        ),
    }
}

pub fn codex_stop(id: &str) -> Request {
    Request {
        op: ops::CODEX_STOP,
        args: json!({ "id": id }),
    }
}

pub fn codex_delete(id: &str) -> Request {
    Request {
        op: ops::CODEX_DELETE,
        args: json!({ "id": id }),
    }
}

pub fn agy_open(id: &str) -> Request {
    Request {
        op: ops::AGY_OPEN,
        args: json!({ "id": id }),
    }
}

pub fn agy_send(id: &str, text: &str) -> Request {
    Request {
        op: ops::AGY_SEND,
        args: json!({ "id": id, "text": text }),
    }
}

pub fn agy_send_draft(draft: &str, folder: &str, text: &str) -> Request {
    Request {
        op: ops::AGY_SEND,
        args: json!({ "draft_folder": folder, "text": text, "draft": draft }),
    }
}

pub fn agy_cancel(id: &str) -> Request {
    Request {
        op: ops::AGY_CANCEL,
        args: json!({ "id": id }),
    }
}

pub fn agy_set_option(id: &str, option: &str, value: &str) -> Request {
    Request {
        op: ops::AGY_SET_OPTION,
        args: json!({ "id": id, "option": option, "value": value }),
    }
}

pub fn agent_state(id: &str) -> Request {
    Request {
        op: ops::AGENT_STATE,
        args: json!({ "id": id }),
    }
}

pub fn agent_set_option(id: &str, config: &str, value: &str) -> Request {
    Request {
        op: ops::AGENT_SET_OPTION,
        args: json!({ "id": id, "config": config, "value": value }),
    }
}

pub fn agy_permission(id: &str, rpc_id: &str, option_id: Option<&str>) -> Request {
    let mut args = json!({ "id": id, "rpc_id": rpc_id });
    if let Some(option) = option_id {
        args["option_id"] = json!(option);
    }
    Request {
        op: ops::AGY_PERMISSION,
        args,
    }
}

pub fn agent_permission(id: &str, rpc_id: &str, option_id: Option<&str>) -> Request {
    let mut args = json!({ "id": id, "rpcId": rpc_id });
    if let Some(option) = option_id {
        args["optionId"] = json!(option);
    }
    Request {
        op: ops::AGENT_PERMISSION,
        args,
    }
}

pub fn permission_answer(
    permission: &AcpPermission,
    session: &str,
    option_id: Option<&str>,
) -> Request {
    match permission.tool {
        AcpTool::Agy => agy_permission(session, &permission.rpc_id, option_id),
        AcpTool::Notchling => agent_permission(session, &permission.rpc_id, option_id),
    }
}

pub fn agy_conversation(id: &str, peek: bool) -> Request {
    Request {
        op: ops::AGY_CONVERSATION,
        args: json!({ "id": id, "peek": peek }),
    }
}

pub fn agy_state(id: &str) -> Request {
    Request {
        op: ops::AGY_STATE,
        args: json!({ "id": id }),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgyConversation {
    pub open: bool,
    pub loading: bool,
    pub working: bool,
    pub load_error: Option<String>,
    pub conversation: Conversation,
    pub truncated: bool,
    pub elsewhere: Option<String>,
}

impl AgyConversation {
    pub fn held_working(&self) -> bool {
        self.elsewhere.is_some() && self.working
    }
}

pub fn parse_conversation(reply: &Value) -> Option<AgyConversation> {
    let open = reply.get("open")?.as_bool()?;
    let conversation = match reply.get("conversation") {
        Some(Value::Null) | None => Conversation::default(),
        Some(value) => serde_json::from_value(value.clone()).ok()?,
    };
    Some(AgyConversation {
        open,
        loading: reply
            .get("loading")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        working: reply
            .get("working")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        load_error: reply
            .get("loadError")
            .and_then(Value::as_str)
            .map(str::to_owned),
        conversation,
        truncated: reply
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        elsewhere: reply
            .get("elsewhere")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

pub fn sent_row(reply: &Value) -> Option<String> {
    reply.get("id")?.as_str().map(str::to_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Started,
    Queued(usize),
    Starting,
}

pub fn sent_state(reply: &Value) -> Sent {
    match reply.get("state").and_then(Value::as_str) {
        Some("starting") => Sent::Starting,
        Some("queued") => Sent::Queued(
            reply
                .get("waiting")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize,
        ),
        _ => Sent::Started,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(tool: &str, session: &str) -> AcpPermission {
        AcpPermission::from_prompt(&json!({
            "id": "p1", "sessionId": session, "tool": tool, "rpcId": "9",
            "options": [{"id": "allow_once", "name": "Allow Once", "kind": "allow_once"}]
        }))
        .unwrap()
    }

    #[test]
    fn an_answer_goes_to_its_tools_op_and_carries_the_rpc_id() {
        let notchling = permission_answer(
            &held("notchling", "notchling:n1"),
            "notchling:n1",
            Some("allow_once"),
        );
        assert_eq!(notchling.op, "agent.permission");
        assert_eq!(
            notchling.args,
            json!({"id": "notchling:n1", "rpcId": "9", "optionId": "allow_once"})
        );
        let agy = permission_answer(&held("agy", "agy:s1"), "agy:s1", Some("allow_once"));
        assert_eq!(agy.op, "agy.permission");
        assert_eq!(
            agy.args,
            json!({"id": "agy:s1", "rpc_id": "9", "option_id": "allow_once"})
        );
    }

    #[test]
    fn tools_are_told_apart_by_the_row_id() {
        assert_eq!(RowTool::of("codex:abc"), Some(RowTool::Codex));
        assert_eq!(RowTool::of("codex-new:u1"), Some(RowTool::Codex));
        assert_eq!(RowTool::of("agy:abc"), Some(RowTool::Agy));
        assert_eq!(RowTool::of("agy-new:u1"), Some(RowTool::Agy));
        assert_eq!(RowTool::of("aa11bb22"), Some(RowTool::Claude));
        assert_eq!(
            RowTool::of("00000000000000a1/codex:abc"),
            Some(RowTool::Codex)
        );
        assert_eq!(
            RowTool::of("00000000000000a1/aa11bb22"),
            Some(RowTool::Claude)
        );
        assert!(is_draft("codex-new:u1") && is_draft("agy-new:u1"));
        assert!(!is_draft("codex:abc"));
        assert!(is_draft("notchling-new:77-1") && !is_draft("notchling:abc"));
        assert_eq!(RowTool::Agy.name(), "Antigravity");
        assert_eq!(RowTool::of("notchling:abc"), Some(RowTool::Notchling));
        assert_eq!(RowTool::of("notchling-new:u1"), Some(RowTool::Notchling));
        assert_eq!(
            RowTool::of("00000000000000a1/notchling:abc"),
            Some(RowTool::Notchling)
        );
        assert_eq!(RowTool::Notchling.name(), "Notchling Agent");
        assert_eq!(RowTool::of("claude-new:77"), Some(RowTool::Claude));
        assert_eq!(RowTool::of("shell:j-1"), Some(RowTool::Claude));
        assert_eq!(RowTool::of("bot:personal"), Some(RowTool::Notchling));
        for id in ["gemini:abc", "00000000000000a1/gemini:abc", ""] {
            assert_eq!(RowTool::of(id), None, "{id}");
        }
    }

    #[test]
    fn codex_requests_have_the_daemons_shapes() {
        let plain = codex_send("codex:s1", "fix it", &Pick::default());
        assert_eq!(plain.op, "codex.send");
        assert_eq!(plain.args, json!({"id": "codex:s1", "text": "fix it"}));
        let picked = Pick {
            model: Some("gpt-6.1-sol".into()),
            effort: Some("high".into()),
        };
        assert_eq!(
            codex_send_draft("codex-new:u1", "/w/api", "start", &picked).args,
            json!({"draft_folder": "/w/api", "text": "start", "draft": "codex-new:u1",
                   "model": "gpt-6.1-sol", "effort": "high"})
        );
        let model_only = Pick {
            model: Some("m".into()),
            effort: None,
        };
        assert_eq!(
            codex_send("codex:s1", "x", &model_only).args,
            json!({"id": "codex:s1", "text": "x", "model": "m"})
        );
        assert_eq!(
            sent_state(&json!({"state": "starting", "draft": "codex-new:u1"})),
            Sent::Starting
        );
        assert_eq!(sent_row(&json!({"state": "starting"})), None);
        assert_eq!(codex_stop("codex:s1").op, "codex.stop");
        assert_eq!(codex_delete("codex:s1").args, json!({"id": "codex:s1"}));
    }

    #[test]
    fn agy_requests_have_the_daemons_shapes() {
        assert_eq!(agy_open("agy:s1").op, "agy.open");
        assert_eq!(
            agy_send("agy:s1", "go").args,
            json!({"id": "agy:s1", "text": "go"})
        );
        assert_eq!(
            agy_send_draft("agy-new:1", "/w/api", "go").args,
            json!({"draft": "agy-new:1", "draft_folder": "/w/api", "text": "go"})
        );
        assert_eq!(agy_cancel("agy:s1").op, "agy.cancel");
        assert_eq!(
            agy_set_option("agy:s1", "model", "gemini-3").args,
            json!({"id": "agy:s1", "option": "model", "value": "gemini-3"})
        );
        assert_eq!(
            agy_permission("agy:s1", "7", Some("allow")).args,
            json!({"id": "agy:s1", "rpc_id": "7", "option_id": "allow"})
        );
        assert_eq!(
            agy_permission("agy:s1", "7", None).args,
            json!({"id": "agy:s1", "rpc_id": "7"})
        );
        assert_eq!(
            agent_permission("notchling:n1", "4", Some("allow_session")).args,
            json!({"id": "notchling:n1", "rpcId": "4", "optionId": "allow_session"})
        );
        assert_eq!(
            agent_permission("notchling:n1", "4", None).args,
            json!({"id": "notchling:n1", "rpcId": "4"})
        );
        assert_eq!(
            agent_permission("notchling:n1", "4", None).op,
            "agent.permission"
        );
        assert_eq!(
            agy_conversation("agy:s1", true).args,
            json!({"id": "agy:s1", "peek": true})
        );
        assert_eq!(agy_state("agy:s1").op, "agy.state");
    }

    #[test]
    fn only_a_held_session_with_a_turn_going_is_working_elsewhere() {
        let note = "A delegation is running this session. Read only here until it ends.";
        let held = |working: bool| {
            parse_conversation(&json!({"open": false, "working": working,
                "conversation": {"items": []}, "elsewhere": note}))
            .unwrap()
        };
        assert!(held(true).held_working());
        assert!(!held(false).held_working(), "the delegation answered");
        let own = parse_conversation(&json!({"open": true, "working": true,
            "conversation": {"items": []}}))
        .unwrap();
        assert!(!own.held_working());
    }

    #[test]
    fn replies_are_read() {
        let reply = json!({"id": "agy:s1", "open": true, "loading": false, "working": true,
            "loadError": null, "conversation": {"items": [], "activity": "Editing"}});
        let c = parse_conversation(&reply).unwrap();
        assert!(c.open && c.working && !c.loading);
        assert_eq!(c.conversation.activity.as_deref(), Some("Editing"));
        assert_eq!(c.elsewhere, None);
        let held = json!({"id": "agy:s1", "open": false, "working": true, "conversation": {"items": []},
            "elsewhere": "A delegation is running this session. Read only here until it ends."});
        assert_eq!(
            parse_conversation(&held).unwrap().elsewhere.as_deref(),
            Some("A delegation is running this session. Read only here until it ends.")
        );
        assert!(!c.truncated, "an older daemon never says");
        let cut = parse_conversation(&json!({"open": true, "truncated": true, "omitted": 40,
            "conversation": {"items": []}}))
        .unwrap();
        assert!(cut.truncated);
        let closed = parse_conversation(&json!({"open": false})).unwrap();
        assert_eq!(closed.conversation, Conversation::default());
        assert_eq!(parse_conversation(&json!({"items": []})), None);

        assert_eq!(
            sent_row(&json!({"id": "codex:new1", "state": "started"})).as_deref(),
            Some("codex:new1")
        );
        assert_eq!(sent_state(&json!({"state": "started"})), Sent::Started);
        assert_eq!(
            sent_state(&json!({"state": "queued", "waiting": 2})),
            Sent::Queued(2)
        );
        assert_eq!(sent_state(&json!({"state": "queued"})), Sent::Queued(1));
    }
}
