use serde_json::{json, Value};

pub use crate::tools::acp::permission::{
    clip, rpc_text, MAX_DIFF_BYTES, MAX_DIFF_LINES, MAX_DIFF_LINE_CHARS, MAX_TEXT_CHARS,
};
pub use crate::tools::acp::{ConfigOption, ConfigValue, Permission};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyCommand {
    pub name: String,
    pub description: String,
    pub argument_hint: Option<String>,
}

impl AgyCommand {
    pub fn parse(list: Option<&Value>) -> Vec<AgyCommand> {
        let Some(list) = list.and_then(Value::as_array) else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|c| {
                Some(AgyCommand {
                    name: c.get("name")?.as_str()?.to_string(),
                    description: c
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                    argument_hint: c
                        .get("input")
                        .and_then(|i| i.get("hint"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            })
            .collect()
    }

    pub fn to_json(&self) -> Value {
        json!({"name": self.name, "description": self.description, "argumentHint": self.argument_hint})
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
