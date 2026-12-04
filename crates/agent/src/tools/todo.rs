use super::{Class, Todo, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use serde_json::{json, Value};

pub struct TodoWrite;

const STATES: [&str; 3] = ["pending", "in_progress", "completed"];

impl Tool for TodoWrite {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "TodoWrite".into(),
            description: "Keeps the plan for this task: the whole list each time, one item in_progress at most.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "content": {"type": "string"},
                                "status": {"type": "string", "enum": STATES}
                            },
                            "required": ["content", "status"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["todos"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Free
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let Some(items) = input.get("todos").and_then(Value::as_array) else {
            return ToolOutput::error("TodoWrite needs a todos list.");
        };
        let mut list = Vec::new();
        for item in items {
            let content = item.get("content").and_then(Value::as_str).unwrap_or("");
            let status = item.get("status").and_then(Value::as_str).unwrap_or("");
            if content.trim().is_empty() || !STATES.contains(&status) {
                return ToolOutput::error(
                    "Each todo needs a content and a status: pending, in_progress or completed.",
                );
            }
            list.push(Todo {
                content: content.to_string(),
                status: status.to_string(),
            });
        }
        if list.iter().filter(|t| t.status == "in_progress").count() > 1 {
            return ToolOutput::error("Only one todo can be in_progress at a time.");
        }
        let done = list.iter().filter(|t| t.status == "completed").count();
        let total = list.len();
        if let Ok(mut todos) = ctx.todos.lock() {
            *todos = list;
        }
        ToolOutput::ok(&format!("Todos updated: {done} of {total} done."))
    }
}
