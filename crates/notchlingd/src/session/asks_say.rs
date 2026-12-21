use super::{Action, SessionAsks, Target};
use crate::acting_ops::bad;
use notchling_engine::control::slash;
use notchling_local_api::ApiError;
use serde_json::{json, Value};

impl SessionAsks {
    pub(super) fn carry_said(change: &mut Value, args: &Value) {
        for key in ["delivery", "by"] {
            if let Some(value) = args.get(key).filter(|v| v.is_string()) {
                change[key] = value.clone();
            }
        }
    }

    pub(super) fn slash_checked(
        &self,
        args: &Value,
        target: &Target,
        text: String,
    ) -> Result<String, ApiError> {
        let Some(word) = slash::word_of(&text) else {
            return Ok(text);
        };
        if args.get("asText").and_then(Value::as_bool) == Some(true) {
            return Ok(slash::as_plain_text(&text));
        }
        let Some(commands) = self.dir.slash_commands(target) else {
            return Ok(text);
        };
        if slash::unknown_word(&text, &commands).is_none() {
            return Ok(text);
        }
        let title = notchling_engine::contract::Tool::parse(target.tool)
            .map_or(target.tool, |tool| tool.title());
        Err(bad(format!(
            "/{word} is not a command of {title}. Send it as plain text with --as-text."
        ))
        .with_reason("unknown_command"))
    }

    pub(super) fn say_args_of(
        args: &Value,
        target: &Target,
        action: Action,
        by: Option<&str>,
    ) -> Result<Value, ApiError> {
        let mut clean = args.clone();
        let object = clean.as_object_mut();
        let Some(object) = object else {
            return Ok(clean);
        };
        object.remove("by");
        match object.get("delivery") {
            None | Some(Value::Null) => {
                object.remove("delivery");
            }
            Some(Value::String(word)) if word == "queue" || word == "steer" => {}
            Some(_) => return Err(bad("delivery is queue or steer")),
        }
        if target.tool != "notchling" || action != Action::Say {
            object.remove("delivery");
            return Ok(clean);
        }
        if let Some(by) = by {
            object.insert("by".to_string(), json!(by));
        }
        Ok(clean)
    }
}
