use super::{Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use serde_json::{json, Value};

pub struct Echo;

impl Tool for Echo {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Echo".into(),
            description: "Returns its text.".into(),
            parameters: json!({
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
                "additionalProperties": false
            }),
        }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn run(&self, input: &Value, _ctx: &ToolContext) -> ToolOutput {
        match input.get("text").and_then(Value::as_str) {
            Some(text) => ToolOutput::ok(text),
            None => ToolOutput::error("Echo needs a text."),
        }
    }
}
