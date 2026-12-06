use super::{Action, SessionAsks, Target};
use crate::acting_ops::bad;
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
        if target.tool != "notchling" || action != Action::Say {
            object.remove("delivery");
            return Ok(clean);
        }
        match object.get("delivery") {
            None | Some(Value::Null) => {
                object.remove("delivery");
            }
            Some(Value::String(word)) if word == "queue" || word == "steer" => {}
            Some(_) => return Err(bad("delivery is queue or steer")),
        }
        if let Some(by) = by {
            object.insert("by".to_string(), json!(by));
        }
        Ok(clean)
    }
}
