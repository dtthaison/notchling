use super::wire::kind_of;
use crate::permission::{Answer, Asking, Prompter};
use crate::secrets::Masker;
use crate::tools::Class;
use notchling_engine::tools::acp::{clip, Connection};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const WAIT: Duration = Duration::from_secs(600);
const POLL: Duration = Duration::from_millis(25);
const MAX_TEXT: usize = 128 * 1024;
const SETUP_CALL: &str = "setup";

pub(super) type Gone = Arc<dyn Fn() -> bool + Send + Sync>;

pub(super) struct AcpPrompter {
    conn: Connection,
    session: String,
    masker: Masker,
    gone: Gone,
    wait: Duration,
    call: Mutex<String>,
}

enum Reply {
    Answer(Value),
    Cancelled,
    TimedOut,
    Closed,
}

impl AcpPrompter {
    pub(super) fn new(
        conn: Connection,
        session: &str,
        masker: &Masker,
        gone: Gone,
        wait: Duration,
    ) -> AcpPrompter {
        AcpPrompter {
            conn,
            session: session.to_string(),
            masker: masker.clone(),
            gone,
            wait,
            call: Mutex::new(String::new()),
        }
    }

    fn call_id(&self) -> String {
        let call = self.call.lock().unwrap_or_else(|e| e.into_inner());
        if call.is_empty() {
            SETUP_CALL.to_string()
        } else {
            call.clone()
        }
    }

    fn exchange(&self, method: &str, params: Value) -> Reply {
        let (tx, rx) = channel();
        let sent = self.conn.request(
            method,
            params,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        if !sent {
            return Reply::Closed;
        }
        let until = Instant::now() + self.wait;
        loop {
            match rx.recv_timeout(POLL) {
                Ok(Ok(value)) => return Reply::Answer(value),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Reply::Closed,
                Err(RecvTimeoutError::Timeout) => {
                    if (self.gone)() {
                        return Reply::Cancelled;
                    }
                    if Instant::now() >= until {
                        return Reply::TimedOut;
                    }
                }
            }
        }
    }

    fn withdrawn(&self, kind: &str, call: &str, reply: &Reply) {
        let reason = match reply {
            Reply::Cancelled => "cancelled",
            Reply::TimedOut => "timeout",
            Reply::Closed => "closed",
            Reply::Answer(_) => return,
        };
        self.conn.notify(
            "_notchling/prompt_withdrawn",
            json!({"sessionId": self.session, "kind": kind, "toolCallId": call, "reason": reason}),
        );
    }

    fn content(&self, class: Class, tool: &str, detail: &str, input: &Value) -> Vec<Value> {
        let text = |key: &str| {
            input
                .get(key)
                .and_then(Value::as_str)
                .map(|t| self.masker.mask(&clip(t, MAX_TEXT)))
        };
        let path = input.get("file_path").and_then(Value::as_str);
        if class == Class::Edit {
            let change = match tool {
                "Edit" => text("old_string")
                    .zip(text("new_string"))
                    .map(|(o, n)| (Some(o), n)),
                "Write" => text("content").map(|n| (None, n)),
                _ => None,
            };
            if let (Some(path), Some((old, new))) = (path, change) {
                return vec![json!({
                    "type": "diff",
                    "path": self.masker.mask(path),
                    "oldText": old,
                    "newText": new,
                })];
            }
        }
        vec![json!({"type": "content", "content": {"type": "text", "text": detail}})]
    }

    fn request(
        &self,
        tool: &str,
        detail: &str,
        content: Vec<Value>,
        session: bool,
        always: bool,
    ) -> Answer {
        let call = self.call_id();
        let mut options =
            vec![json!({"optionId": "allow_once", "name": "Allow Once", "kind": "allow_once"})];
        if session {
            options.push(json!({"optionId": "allow_session", "name": "Allow for Session", "kind": "allow_always"}));
        }
        if always {
            options.push(
                json!({"optionId": "allow_always", "name": "Always Allow", "kind": "allow_always"}),
            );
        }
        options.push(json!({"optionId": "reject_once", "name": "Deny", "kind": "reject_once"}));
        let offered: Vec<String> = options
            .iter()
            .filter_map(|o| o["optionId"].as_str().map(str::to_string))
            .collect();
        let params = json!({
            "sessionId": self.session,
            "toolCall": {
                "toolCallId": call,
                "title": tool,
                "kind": kind_of(tool),
                "status": "pending",
                "content": content,
                "_meta": {"notchling": {"detail": detail}},
            },
            "options": options,
        });
        let reply = self.exchange("session/request_permission", params);
        self.withdrawn("permission", &call, &reply);
        let Reply::Answer(value) = reply else {
            return Answer::No;
        };
        let outcome = &value["outcome"];
        if outcome["outcome"] != "selected" {
            return Answer::No;
        }
        match outcome["optionId"]
            .as_str()
            .filter(|o| offered.iter().any(|x| x == o))
        {
            Some("allow_once") => Answer::Yes,
            Some("allow_session") => Answer::Session,
            Some("allow_always") => Answer::Always,
            _ => Answer::No,
        }
    }
}

impl Prompter for AcpPrompter {
    fn confirm(&self, tool: &str, detail: &str) -> Answer {
        self.confirm_with_always(tool, detail, false)
    }

    fn confirm_with_always(&self, tool: &str, detail: &str, always: bool) -> Answer {
        let detail = self.masker.mask(detail);
        let content = vec![json!({"type": "content", "content": {"type": "text", "text": detail}})];
        self.request(tool, &detail, content, true, always)
    }

    fn at_call(&self, call: &str) {
        *self.call.lock().unwrap_or_else(|e| e.into_inner()) = call.to_string();
    }

    fn confirm_call(&self, asking: &Asking) -> Answer {
        let detail = self.masker.mask(asking.detail);
        let content = self.content(asking.class, asking.tool, &detail, asking.input);
        self.request(asking.tool, &detail, content, asking.session, asking.always)
    }

    fn ask(&self, question: &str, options: &[String]) -> Option<String> {
        let call = self.call_id();
        let params = json!({
            "sessionId": self.session,
            "toolCallId": call,
            "question": self.masker.mask(question),
            "options": options.iter().map(|o| self.masker.mask(o)).collect::<Vec<_>>(),
        });
        let reply = self.exchange("_notchling/ask", params);
        self.withdrawn("ask", &call, &reply);
        let Reply::Answer(value) = reply else {
            return None;
        };
        value
            .get("answer")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(str::to_string)
    }
}
