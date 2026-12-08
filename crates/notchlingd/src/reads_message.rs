use super::*;
use crate::search_redact::mask;
use notchling_engine::markdown::html::to_html;
use notchling_engine::transcript::conversation;
use notchling_engine::transcript::model::ItemKind;
use notchling_engine::transcript::pastes::full_text;

fn bad(message: &str, reason: &str) -> ApiError {
    ApiError::bad_request(message).with_reason(reason)
}

fn field(args: &Value, key: &str) -> Result<String, ApiError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            bad(
                "sessions.message takes {id, message, format?: \"markdown\" | \"html\"}",
                "usage",
            )
        })
}

fn format_of(args: &Value) -> Result<&'static str, ApiError> {
    match args.get("format") {
        None | Some(Value::Null) => Ok("markdown"),
        Some(Value::String(s)) if s == "markdown" => Ok("markdown"),
        Some(Value::String(s)) if s == "html" => Ok("html"),
        Some(_) => Err(bad("format is markdown or html", "usage")),
    }
}

struct Found {
    id: String,
    role: &'static str,
    number: usize,
    date: Option<f64>,
    text: String,
}

fn messages(path: &str) -> Vec<Found> {
    let conversation = conversation::read_shared(path);
    let mut out = Vec::new();
    for item in &conversation.items {
        let (role, text) = match &item.kind {
            ItemKind::User { text, pastes, .. } => ("user", full_text(text, pastes).into_owned()),
            ItemKind::Assistant { text } => ("assistant", text.clone()),
            _ => continue,
        };
        out.push(Found {
            id: item.id.clone(),
            role,
            number: out.len() + 1,
            date: item.date,
            text,
        });
    }
    out
}

fn pick(all: Vec<Found>, wanted: &str) -> Option<Found> {
    if let Some(at) = all.iter().position(|m| m.id == wanted) {
        return all.into_iter().nth(at);
    }
    match wanted {
        "last" => all.into_iter().rev().find(|m| m.role == "assistant"),
        "last-user" => all.into_iter().rev().find(|m| m.role == "user"),
        number => {
            let n: usize = number.parse().ok()?;
            all.into_iter().find(|m| m.number == n)
        }
    }
}

fn names(row: &Value, id: &str) -> bool {
    ["id", "resumeSessionId"]
        .iter()
        .any(|key| row.get(*key).and_then(Value::as_str) == Some(id))
}

impl ReadsOps {
    fn row_named(&self, id: &str) -> Option<Value> {
        let list = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        list.as_array()?.iter().find(|row| names(row, id)).cloned()
    }

    pub(super) fn message(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = field(args, "id")?;
        let wanted = field(args, "message")?;
        let format = format_of(args)?;
        let Some((org, own)) = self.mine(caller) else {
            return Ok(no_session(json!({})));
        };
        let missing = || {
            bad(
                "That session isn't in your organization.",
                "no_session_found",
            )
        };
        let row = self.row_named(&id).ok_or_else(missing)?;
        let cwd = row.get("cwd").and_then(Value::as_str).unwrap_or_default();
        if cwd.is_empty() || self.org_of_folder(cwd) != org {
            return Err(missing());
        }
        let path = row
            .get("transcriptPath")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .ok_or_else(|| {
                bad(
                    "That session has no transcript Notchling can read.",
                    "no_transcript",
                )
            })?;
        let found = pick(messages(path), &wanted)
            .ok_or_else(|| bad("No such message in that session.", "no_message"))?;
        let mine = own.as_deref().is_some_and(|me| names(&row, me));
        let markdown = if mine { found.text } else { mask(&found.text) };
        let text = if format == "html" {
            to_html(&markdown)
        } else {
            markdown
        };
        Ok(json!({
            "session": id,
            "organization": org,
            "message": {
                "id": found.id,
                "role": found.role,
                "number": found.number,
                "at": found.date,
            },
            "format": format,
            "text": text,
            "masked": !mine,
        }))
    }
}
