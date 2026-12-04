use super::{text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use serde_json::{json, Value};

pub struct Ask;

impl Tool for Ask {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Ask".into(),
            description: "Asks the user a question and waits for the answer. Use it only when you can't decide or find out yourself.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": {"type": "string"},
                    "options": {"type": ["array", "null"], "items": {"type": "string"}}
                },
                "required": ["question", "options"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Question
    }

    fn detail(&self, input: &Value) -> String {
        text_of(input, "question").unwrap_or_default().to_string()
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let Some(question) = text_of(input, "question").filter(|q| !q.trim().is_empty()) else {
            return ToolOutput::error("Ask needs a question.");
        };
        let options: Vec<String> = input
            .get("options")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let Some(prompter) = &ctx.prompter else {
            return ToolOutput::error("No one is here to answer. Decide yourself.");
        };
        match prompter.ask(question, &options) {
            Some(answer) => ToolOutput::ok(&format!("The user answered: {answer}")),
            None => ToolOutput::error("The user gave no answer. Decide yourself."),
        }
    }
}
