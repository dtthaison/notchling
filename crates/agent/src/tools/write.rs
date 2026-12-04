use super::{text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use serde_json::{json, Value};

pub struct Write;

impl Tool for Write {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Write".into(),
            description: "Writes a whole file, creating folders as needed. An existing file must have been Read in this session and not changed since.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_path": {"type": "string"},
                    "content": {"type": "string"}
                },
                "required": ["file_path", "content"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Edit
    }

    fn grant(&self, input: &Value) -> String {
        super::edit_grant("Write", text_of(input, "file_path").unwrap_or_default())
    }

    fn detail(&self, input: &Value) -> String {
        format!(
            "{} ({})",
            text_of(input, "file_path").unwrap_or_default(),
            crate::display::size(text_of(input, "content").unwrap_or_default())
        )
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let (Some(path), Some(content)) = (text_of(input, "file_path"), text_of(input, "content"))
        else {
            return ToolOutput::error("Write needs a file_path and content.");
        };
        let path = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutput::error(&e),
        };
        if path.is_dir() {
            return ToolOutput::error(&format!("{} is a folder.", path.display()));
        }
        let existed = path.exists();
        if existed {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    if let Err(e) = ctx.files.check(&path, &bytes) {
                        return ToolOutput::error(&e);
                    }
                }
                Err(e) => {
                    return ToolOutput::error(&format!("Couldn't read {}: {e}.", path.display()))
                }
            }
        }
        if let Some(parent) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                return ToolOutput::error(&format!("Couldn't make {}: {e}.", parent.display()));
            }
        }
        if let Err(e) = std::fs::write(&path, content) {
            return ToolOutput::error(&format!("Couldn't write {}: {e}.", path.display()));
        }
        ctx.files.record(&path, content.as_bytes());
        let lines = content.lines().count();
        let verb = if existed { "Updated" } else { "Created" };
        ToolOutput::ok(&format!("{verb} {} ({lines} lines).", path.display()))
    }
}
