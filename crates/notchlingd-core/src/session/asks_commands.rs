use super::{text_of, Action, SessionAsks, Target};
use crate::command_routes;
use notchling_engine::contract::commands::{Command, NotLoaded};
use notchling_engine::contract::{Tool, ToolCommands};
use notchling_local_api::{ApiError, Caller};
use serde_json::{json, Value};

const COMMANDS_USAGE: &str = "session.commands takes {\"id\": text}";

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

    pub(super) fn session_commands(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let id = text_of(args, "id", COMMANDS_USAGE)?;
        let target = self.target_of(id, Some(Action::Run))?;
        let who = self.consent.who(caller);
        self.check_org(&who, &target.folder)?;
        let tool = Self::tool_of_target(&target)?;
        let commands = self
            .listed(&target)
            .ok_or_else(command_routes::not_here)?
            .map_err(|NotLoaded| command_routes::not_loaded())?;
        let rows: Vec<Value> = commands
            .iter()
            .map(|c| c.to_json(tool.slash_route(&c.name, "")))
            .collect();
        Ok(json!({"id": target.id, "tool": target.tool, "commands": rows}))
    }
}

#[cfg(test)]
#[path = "asks_commands_tests.rs"]
mod tests;
