use crate::acting_ops::{bad, text_arg, ActingOps, NoLog};
use crate::command_routes;
use crate::outbox_ops::NO_SESSION;
use notchling_engine::contract::commands::{
    split, unknown_among, AppAction, Ground, SendBy, SlashRoute,
};
use notchling_engine::contract::{Tool, ToolCommands};
use notchling_engine::reply::plan as keys_plan;
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Value};

impl ActingOps {
    pub(super) fn command(&self, args: &Value) -> Result<Value, ApiError> {
        let command = text_arg(args, "command")?.trim();
        if !command.starts_with('/') || command.len() < 2 {
            return Err(bad("a command starts with /"));
        }
        let id = text_arg(args, "id")?;
        let tool = Tool::of_session(id).ok_or_else(|| bad(NO_SESSION).with_reason("no_session"))?;
        let (name, rest) = split(command);
        let route = tool.slash_route(name, rest);
        if route != SlashRoute::App(AppAction::Chrome) {
            self.check_listed(args, tool, id, command)?;
        }
        match route {
            SlashRoute::Message => self.command_as_message(args, tool, id, command),
            SlashRoute::App(AppAction::Chrome) => self.command_for_chrome(args, command),
            route @ SlashRoute::Option(option) => {
                if rest.is_empty() {
                    return Err(command_routes::needs_value(name, route));
                }
                let set = json!({"id": id, "config": option, "value": rest});
                let mut done = self.agent_set_option(&set)?;
                done["sent"] = json!(false);
                Ok(done)
            }
            SlashRoute::Compact => {
                self.hosts()?.compact(id, rest)?;
                Ok(json!({"sent": true}))
            }
            route => Err(command_routes::for_the_app(tool, name, route)
                .unwrap_or_else(|| command_routes::use_command(name, route))),
        }
    }

    fn command_for_chrome(&self, args: &Value, command: &str) -> Result<Value, ApiError> {
        let which = notchling_engine::chrome::command::parse(command)
            .ok_or_else(|| bad("a command starts with /"))?;
        let agent = self.agent(args)?;
        let chrome = self
            .chrome()
            .ok_or_else(|| bad("Chrome can't be turned on here"))?;
        if !crate::chrome_ops::offers(&agent) {
            return Err(bad(
                "Chrome can only be changed for sessions Notchling can restart",
            ));
        }
        self.not_being_resumed(&agent)?;
        let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
        let on = which == notchling_engine::chrome::command::Command::On;
        Ok(json!({"sent": false, "chrome": chrome.start(&agent, on, force)}))
    }

    fn command_as_message(
        &self,
        args: &Value,
        tool: Tool,
        id: &str,
        command: &str,
    ) -> Result<Value, ApiError> {
        match tool.command_send_by() {
            SendBy::Terminal => {
                let agent = self.agent(args)?;
                self.not_being_resumed(&agent)?;
                self.play(&agent, &keys_plan::reply(command), &mut NoLog)?;
                Ok(json!({"sent": true}))
            }
            SendBy::Op(op) => self.tool_op(op, &json!({"id": id, "text": command})),
            SendBy::Never => Err(command_routes::unknown(split(command).0, tool)),
        }
    }

    fn check_listed(
        &self,
        args: &Value,
        tool: Tool,
        id: &str,
        command: &str,
    ) -> Result<(), ApiError> {
        let agent = self.agent(args).ok();
        if agent
            .as_ref()
            .is_some_and(|a| a.node.is_some() || a.config_dir.is_some())
        {
            return Ok(());
        }
        let Some(home) = self.roots.main_dir.parent() else {
            return Ok(());
        };
        let state = tool
            .command_state_op()
            .and_then(|op| self.tool_op(op, &json!({"id": id})).ok());
        let folder = agent.map(|a| a.cwd).unwrap_or_default();
        let ground = Ground {
            state: state.as_ref(),
            codex_home: self.codex().ok().map(|codex| codex.codex_home()),
            ..Ground::at(home, &folder)
        };
        let listed = tool
            .commands(&ground)
            .map_err(|why| command_routes::not_loaded(why, tool))?;
        if tool.lists_every_command() && unknown_among(command, &listed).is_some() {
            return Err(command_routes::unknown(split(command).0, tool));
        }
        Ok(())
    }

    fn tool_op(&self, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::AGY_STATE | ops::AGY_SEND => self.agy()?.call(op, args),
            ops::AGENT_STATE => self.agent_state(args),
            _ => Err(ApiError::internal(format!("{op} sends no command"))),
        }
    }
}
