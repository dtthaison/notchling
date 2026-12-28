use super::{bad, text_of, tool_word, Action, SessionAsks, Target};
use crate::command_routes;
use notchling_engine::contract::commands::{Command, NotLoaded, SlashRoute};
use notchling_engine::contract::{Tool, ToolCommands};
use notchling_local_api::{ApiError, Caller, ClientKind, Tier};
use serde_json::{json, Value};

const COMMANDS_USAGE: &str =
    "session.commands takes {\"id\": text} or {\"tool\": text, \"folder\": \"/absolute/path\"}";

impl SessionAsks {
    pub(super) fn tool_of_target(target: &Target) -> Result<Tool, ApiError> {
        Tool::parse(target.tool).ok_or_else(|| {
            ApiError::bad_request("That can't be done to this kind of session.")
                .with_reason("not_yet")
        })
    }

    pub(super) fn listed(&self, target: &Target) -> Option<Result<Vec<Command>, NotLoaded>> {
        let state = Tool::parse(target.tool)?
            .command_state_op()
            .and_then(|op| (self.run)(op, &json!({"id": target.id})).ok());
        self.dir.commands(target, state.as_ref())
    }

    fn command_rows(tool: Tool, commands: &[Command]) -> Vec<Value> {
        commands
            .iter()
            .map(|c| {
                let mut row = c.to_json(tool.slash_route(&c.name, ""));
                if let Some(route) = tool.slash_route_with_value(&c.name) {
                    row["routeWithValue"] = json!(SlashRoute::kind(route));
                }
                row
            })
            .collect()
    }

    fn session_commands_at(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let tool = text_of(args, "tool", COMMANDS_USAGE)
            .ok()
            .and_then(tool_word)
            .and_then(Tool::parse)
            .ok_or_else(|| bad(COMMANDS_USAGE))?;
        let folder = text_of(args, "folder", COMMANDS_USAGE)?;
        if !folder.starts_with('/') || folder.contains('\0') {
            return Err(bad(COMMANDS_USAGE));
        }
        let real = self.dir.real_folder(folder);
        let folder = real.as_deref().unwrap_or(folder);
        let who = self.consent.who(caller);
        self.check_org(&who, folder)?;
        if real.is_none() {
            return Err(bad("That folder doesn't exist.").with_reason("bad_value"));
        }
        let from_app = caller.tier == Tier::App && caller.client == ClientKind::App;
        if !from_app && !who.verified {
            return Ok(json!({"id": Value::Null, "tool": tool.name(),
                "reason": "no_session", "commands": []}));
        }
        if args.get("account").is_some_and(|v| !v.is_null()) {
            return Err(bad(COMMANDS_USAGE));
        }
        let commands = self
            .dir
            .commands_in(tool, folder)
            .ok_or_else(command_routes::not_here)?
            .map_err(|why| command_routes::not_loaded(why, tool))?;
        Ok(json!({
            "id": Value::Null,
            "tool": tool.name(),
            "commands": Self::command_rows(tool, &commands),
        }))
    }

    pub fn commands_for_phone(&self, id: &str) -> Result<(Vec<Value>, bool), ApiError> {
        let target = self.target_of(id, Some(Action::Run))?;
        let tool = Self::tool_of_target(&target)?;
        let commands = self
            .listed(&target)
            .ok_or_else(command_routes::not_here)?
            .map_err(|why| command_routes::not_loaded(why, tool))?;
        Ok((
            Self::command_rows(tool, &commands),
            tool.lists_every_command(),
        ))
    }

    pub(super) fn session_commands(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        if !args.get("id").is_some_and(|v| !v.is_null()) {
            return self.session_commands_at(caller, args);
        }
        let id = text_of(args, "id", COMMANDS_USAGE)?;
        let target = self.target_of(id, Some(Action::Run))?;
        let who = self.consent.who(caller);
        self.check_org(&who, &target.folder)?;
        let tool = Self::tool_of_target(&target)?;
        let from_app = caller.tier == Tier::App && caller.client == ClientKind::App;
        if !from_app && !who.verified {
            return Ok(json!({"id": target.id, "tool": target.tool,
                "reason": "no_session", "commands": []}));
        }
        let commands = self
            .listed(&target)
            .ok_or_else(command_routes::not_here)?
            .map_err(|why| command_routes::not_loaded(why, tool))?;
        Ok(json!({
            "id": target.id,
            "tool": target.tool,
            "commands": Self::command_rows(tool, &commands),
        }))
    }
}

#[cfg(test)]
#[path = "asks_commands_tests.rs"]
mod tests;
