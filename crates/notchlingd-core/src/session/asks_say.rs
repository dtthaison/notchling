use super::{Action, SessionAsks, Target};
use crate::acting_ops::bad;
use crate::command_routes;
use notchling_engine::contract::commands::{split, unknown_among, SlashRoute};
use notchling_engine::contract::ToolCommands;
use notchling_engine::control::slash;
use notchling_local_api::ApiError;
use notchling_locale as t;
use serde_json::{json, Value};

impl SessionAsks {
    pub(super) fn carry_said(change: &mut Value, args: &Value) {
        for key in ["delivery", "by"] {
            if let Some(value) = args.get(key).filter(|v| v.is_string()) {
                change[key] = value.clone();
            }
        }
    }

    pub(super) fn carry_unknown(change: &mut Value, args: &Value) {
        if args.get("unknownCommand") == Some(&json!(true)) {
            change["unknownCommand"] = json!(true);
        }
    }

    pub(super) fn slash_checked(
        &self,
        args: &Value,
        target: &Target,
        text: String,
    ) -> Result<(String, bool), ApiError> {
        let Some(word) = slash::word_of(&text) else {
            return Ok((text, false));
        };
        let flag = |key: &str| args.get(key).and_then(Value::as_bool) == Some(true);
        if flag("asText") && flag("asCommand") {
            return Err(bad(t::chat::slash_flags_conflict(
                "--as-text",
                "--as-command",
            )));
        }
        if flag("asText") {
            let plain = slash::as_plain_text(&text, t::chat::slash_text_lead());
            return Ok((plain, false));
        }
        let tool = Self::tool_of_target(target)?;
        let Some(Ok(commands)) = self.listed(target) else {
            return Ok((text, false));
        };
        if unknown_among(&text, &commands).is_some() {
            if flag("asCommand") || !self.dir.judges_unknown(target) {
                return Ok((text, true));
            }
            return Err(bad(format!(
                "{} {}",
                t::chat::slash_unknown(word, tool.title()),
                t::chat::slash_unknown_agent()
            ))
            .with_reason("unknown_command"));
        }
        let (name, rest) = split(&text);
        match tool.slash_route(name, rest) {
            SlashRoute::Message => Ok((text, false)),
            route => Err(command_routes::for_the_app(tool, name, route)
                .unwrap_or_else(|| command_routes::use_command(name, route))),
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
        object.remove("unknownCommand");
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
