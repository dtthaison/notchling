use std::collections::HashMap;
use std::path::Path;

use notchling_engine::sessions::Agent;
use notchling_engine::transcript::snapshot::{question, PendingQuestion, QuestionItem};
use serde_json::{Map, Value};

use crate::tools::acp_permission::AcpPermission;

pub const STALE_SECS: f64 = 300.0;

#[derive(Clone, Debug, PartialEq)]
pub enum RequestKind {
    Question(PendingQuestion),
    Permission,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HookRequest {
    pub id: String,
    pub session_id: String,
    pub created: f64,
    pub kind: RequestKind,
    pub tool_name: String,
    pub summary: String,
    pub description: String,
    pub can_always_allow: bool,
    pub agy: Option<AcpPermission>,
}

impl HookRequest {
    pub fn parse(obj: &Value) -> Option<HookRequest> {
        let id = obj.get("id")?.as_str()?;
        let session = obj.get("session_id")?.as_str()?;
        obj.get("pid")?.as_i64()?;
        let event = obj.get("hook_event_name")?.as_str()?;
        let tool_name = obj.get("tool_name").and_then(Value::as_str).unwrap_or("");
        let empty = Map::new();
        let input = obj
            .get("tool_input")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let can_always_allow = obj
            .get("permission_suggestions")
            .and_then(Value::as_array)
            .is_some_and(|s| {
                s.iter()
                    .any(|r| r.get("type").and_then(Value::as_str) != Some("setMode"))
            });
        let (kind, summary) = if event == "PreToolUse" || tool_name == "AskUserQuestion" {
            let q = question(&format!("hook:{id}"), input)?;
            let first = q
                .items
                .first()
                .map(|i| i.question.clone())
                .unwrap_or_default();
            (RequestKind::Question(q), first)
        } else {
            (RequestKind::Permission, describe(input))
        };
        let description = input
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        Some(HookRequest {
            id: id.to_owned(),
            session_id: session.to_owned(),
            created: obj.get("created").and_then(Value::as_f64).unwrap_or(0.0),
            kind,
            tool_name: tool_name.to_owned(),
            summary,
            description,
            can_always_allow,
            agy: None,
        })
    }
}

pub fn question_items(value: &Value) -> Vec<QuestionItem> {
    let strings = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    let text = |i: &Value, key: &str| i.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    value
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|i| QuestionItem {
                    header: text(i, "header"),
                    question: text(i, "question"),
                    options: strings(i.get("options")),
                    details: strings(i.get("details")),
                    multi_select: i
                        .get("multiSelect")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

impl HookRequest {
    pub fn from_prompt(p: &Value) -> Option<HookRequest> {
        let text = |key: &str| p.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        let id = p.get("id")?.as_str()?.to_owned();
        let session_id = p.get("sessionId")?.as_str()?.to_owned();
        let kind = match p.get("kind").and_then(Value::as_str) {
            Some("question") => {
                let items = question_items(p.get("question")?);
                if items.is_empty() {
                    return None;
                }
                RequestKind::Question(PendingQuestion {
                    tool_use_id: format!("hook:{id}"),
                    items,
                })
            }
            _ => RequestKind::Permission,
        };
        let acp = AcpPermission::from_prompt(p);
        let acp_tool = matches!(
            p.get("tool").and_then(Value::as_str),
            Some("agy" | "notchling")
        );
        if acp.is_none() && acp_tool && kind == RequestKind::Permission {
            return None;
        }
        Some(HookRequest {
            created: p.get("createdMs").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0,
            tool_name: text("toolName"),
            summary: text("summary"),
            description: p
                .get("input")
                .and_then(|input| input.get("description"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            can_always_allow: p
                .get("canAlwaysAllow")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            agy: acp,
            id,
            session_id,
            kind,
        })
    }

    pub fn question(&self) -> Option<&PendingQuestion> {
        match &self.kind {
            RequestKind::Question(q) => Some(q),
            RequestKind::Permission => None,
        }
    }
}

pub fn describe(input: &Map<String, Value>) -> String {
    for key in [
        "command",
        "code",
        "file_path",
        "notebook_path",
        "url",
        "pattern",
        "description",
    ] {
        if let Some(text) = input.get(key).and_then(Value::as_str) {
            return text.to_owned();
        }
    }
    let mut keys: Vec<&String> = input.keys().collect();
    keys.sort();
    keys.into_iter()
        .map(|key| match &input[key] {
            Value::String(text) => format!("{key}: {text}"),
            other => format!("{key}: {other}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn from_daemon(prompts: &[Value], agents: &[Agent]) -> HashMap<String, HookRequest> {
    let mut found: HashMap<String, HookRequest> = HashMap::new();
    for request in prompts.iter().filter_map(HookRequest::from_prompt) {
        let key = agents
            .iter()
            .find(|a| {
                a.id == request.session_id
                    || a.session_id().as_deref() == Some(request.session_id.as_str())
            })
            .map_or_else(|| request.session_id.clone(), |a| a.id.clone());
        let older = found
            .get(&key)
            .is_none_or(|held| request.created < held.created);
        if older {
            found.insert(key, request);
        }
    }
    found
}

pub fn read_dir(dir: &Path, now_secs: f64) -> HashMap<String, HookRequest> {
    let mut found: HashMap<String, HookRequest> = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let hidden = name.to_string_lossy().starts_with('.');
        if hidden || path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(request) = std::fs::read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .as_ref()
            .and_then(HookRequest::parse)
        else {
            continue;
        };
        if now_secs - request.created > STALE_SECS {
            continue;
        }
        let newer = found
            .get(&request.session_id)
            .is_none_or(|old| old.created <= request.created);
        if newer {
            found.insert(request.session_id.clone(), request);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn permission(id: &str, created: f64) -> Value {
        json!({
            "id": id, "session_id": "s1", "pid": 42, "created": created,
            "hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": "rm -rf build", "description": "clean"},
            "permission_suggestions": [{"type": "addRules"}]
        })
    }

    #[test]
    fn an_acp_permission_that_cannot_be_read_is_no_request_at_all() {
        for tool in ["notchling", "agy"] {
            let whole = json!({
                "id": "p1", "sessionId": "notchling:n1", "tool": tool, "kind": "permission",
                "rpcId": "4", "toolName": "edit_file",
                "options": [{"id": "allow_once", "name": "Allow Once", "kind": "allow_once"}]
            });
            assert!(HookRequest::from_prompt(&whole).unwrap().agy.is_some());
            let mut no_rpc = whole.clone();
            no_rpc.as_object_mut().unwrap().remove("rpcId");
            assert_eq!(HookRequest::from_prompt(&no_rpc), None);
            let mut no_options = whole.clone();
            no_options["options"] = json!([]);
            assert_eq!(HookRequest::from_prompt(&no_options), None);
        }
        let claude = json!({"id": "c1", "sessionId": "s1", "tool": "claude", "kind": "permission"});
        assert!(HookRequest::from_prompt(&claude).is_some());
    }

    #[test]
    fn a_permission_names_its_tool_and_command() {
        let r = HookRequest::parse(&permission("r1", 10.0)).unwrap();
        assert_eq!(r.kind, RequestKind::Permission);
        assert_eq!(
            (r.tool_name.as_str(), r.summary.as_str()),
            ("Bash", "rm -rf build")
        );
        assert!(r.can_always_allow);
        assert_eq!(r.question(), None);
    }

    #[test]
    fn set_mode_alone_is_no_always_rule() {
        let mut v = permission("r1", 10.0);
        v["permission_suggestions"] = json!([{"type": "setMode"}]);
        assert!(!HookRequest::parse(&v).unwrap().can_always_allow);
        v.as_object_mut().unwrap().remove("permission_suggestions");
        assert!(!HookRequest::parse(&v).unwrap().can_always_allow);
    }

    #[test]
    fn a_question_comes_from_pre_tool_use_or_ask_user_question() {
        let v = json!({
            "id": "q1", "session_id": "s2", "pid": 7, "hook_event_name": "PreToolUse",
            "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [{"question": "Which db?", "header": "DB",
                "options": [{"label": "Postgres"}, {"label": "SQLite"}]}]}
        });
        let r = HookRequest::parse(&v).unwrap();
        let q = r.question().unwrap();
        assert_eq!(q.tool_use_id, "hook:q1");
        assert_eq!(q.items[0].options, vec!["Postgres", "SQLite"]);
        assert_eq!(r.summary, "Which db?");
    }

    #[test]
    fn missing_fields_are_refused() {
        for key in ["id", "session_id", "pid", "hook_event_name"] {
            let mut v = permission("r1", 1.0);
            v.as_object_mut().unwrap().remove(key);
            assert_eq!(HookRequest::parse(&v), None, "{key}");
        }
    }

    #[test]
    fn describe_falls_back_to_sorted_key_lines() {
        let input = json!({"b": 2, "a": "x", "c": {"d": true}});
        assert_eq!(
            describe(input.as_object().unwrap()),
            "a: x\nb: 2\nc: {\"d\":true}"
        );
        let path = json!({"file_path": "/w/a.rs", "content": "…"});
        assert_eq!(describe(path.as_object().unwrap()), "/w/a.rs");
    }

    #[test]
    fn reads_fresh_requests_newest_per_session_and_skips_the_rest() {
        let dir = std::env::temp_dir().join(format!("notchling-requests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, v: &Value| std::fs::write(dir.join(name), v.to_string()).unwrap();
        write("old.json", &permission("old", 1_000.0));
        write("new.json", &permission("new", 1_100.0));
        write("stale.json", &{
            let mut v = permission("stale", 1.0);
            v["session_id"] = json!("s9");
            v
        });
        write(".half.json.tmp", &permission("half", 1_200.0));
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        let found = read_dir(&dir, 1_200.0);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(found.len(), 1);
        assert_eq!(found["s1"].id, "new");
        assert!(read_dir(Path::new("/nonexistent/notchling"), 0.0).is_empty());
    }

    #[test]
    fn a_repl_permission_shows_its_code_and_keeps_its_description() {
        let v = json!({
            "id": "r9", "session_id": "s1", "pid": 42, "created": 10.0,
            "hook_event_name": "PermissionRequest", "tool_name": "REPL",
            "tool_input": {"code": "await $`ls`.text()", "description": "List the folder"},
            "permission_suggestions": [{"type": "addRules"}]
        });
        let r = HookRequest::parse(&v).unwrap();
        assert_eq!(r.kind, RequestKind::Permission);
        assert_eq!(
            (
                r.tool_name.as_str(),
                r.summary.as_str(),
                r.description.as_str()
            ),
            ("REPL", "await $`ls`.text()", "List the folder")
        );
    }
}
