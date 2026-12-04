use super::host::Slot;
use super::names::tool_name;
use super::schema;
use crate::provider::ToolSpec;
use crate::tools::{Class, Tool, ToolContext, ToolOutput};
use serde_json::Value;
use std::sync::Arc;

pub struct McpTool {
    pub slot: Arc<Slot>,
    pub tool: String,
    pub full: String,
    pub description: String,
    pub parameters: Value,
    pub read_only: bool,
}

impl McpTool {
    pub fn new(slot: &Arc<Slot>, def: &super::client::ToolDef) -> McpTool {
        let server = &slot.server.name;
        let full = tool_name(server, &def.name);
        let mut description = format!("(MCP server {server}) {}", def.description);
        if description.len() > 2000 {
            let mut end = 2000;
            while !description.is_char_boundary(end) {
                end -= 1;
            }
            description.truncate(end);
        }
        McpTool {
            slot: Arc::clone(slot),
            tool: def.name.clone(),
            full,
            description,
            parameters: schema::parameters(&def.schema),
            read_only: def.read_only,
        }
    }
}

impl Tool for McpTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.full.clone(),
            description: self.description.clone(),
            parameters: self.parameters.clone(),
        }
    }

    fn class(&self) -> Class {
        if self.read_only {
            Class::McpRead
        } else {
            Class::Mcp
        }
    }

    fn detail(&self, input: &Value) -> String {
        let mut args = input.to_string();
        if args.len() > 160 {
            let mut end = 160;
            while !args.is_char_boundary(end) {
                end -= 1;
            }
            args.truncate(end);
            args.push_str("...");
        }
        format!("{} {} {args}", self.slot.server.name, self.tool)
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        self.slot.call(&self.tool, input, ctx)
    }
}
