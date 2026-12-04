use super::edit_match::{apply, closest, Found};
use super::{flag_of, text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use serde_json::{json, Value};

pub struct Edit;

impl Tool for Edit {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Edit".into(),
            description: "Replaces old_string with new_string in a file you have Read. old_string must match exactly one place unless replace_all is true. Small differences in quotes, dashes, spaces and indentation are forgiven.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_path": {"type": "string"},
                    "old_string": {"type": "string"},
                    "new_string": {"type": "string"},
                    "replace_all": {"type": ["boolean", "null"]}
                },
                "required": ["file_path", "old_string", "new_string", "replace_all"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Edit
    }

    fn grant(&self, input: &Value) -> String {
        super::edit_grant("Edit", text_of(input, "file_path").unwrap_or_default())
    }

    fn detail(&self, input: &Value) -> String {
        format!(
            "{} (replaces {} with {})",
            text_of(input, "file_path").unwrap_or_default(),
            crate::display::size(text_of(input, "old_string").unwrap_or_default()),
            crate::display::size(text_of(input, "new_string").unwrap_or_default())
        )
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let (Some(path), Some(old), Some(new)) = (
            text_of(input, "file_path"),
            text_of(input, "old_string"),
            text_of(input, "new_string"),
        ) else {
            return ToolOutput::error("Edit needs file_path, old_string and new_string.");
        };
        let all = flag_of(input, "replace_all");
        if old.is_empty() {
            return ToolOutput::error(
                "old_string is empty. To make or replace a whole file use Write.",
            );
        }
        if old == new {
            return ToolOutput::error("old_string and new_string are the same.");
        }
        let path = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutput::error(&e),
        };
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => return ToolOutput::error(&format!("Couldn't read {}: {e}.", path.display())),
        };
        if let Err(e) = ctx.files.check(&path, &bytes) {
            return ToolOutput::error(&e);
        }
        let Ok(raw) = String::from_utf8(bytes) else {
            return ToolOutput::error(&format!("{} isn't UTF-8 text.", path.display()));
        };
        let crlf = raw.contains("\r\n") && raw.matches('\n').count() == raw.matches("\r\n").count();
        let view = if crlf { raw.replace("\r\n", "\n") } else { raw };
        let (old, new) = if crlf {
            (old.replace("\r\n", "\n"), new.replace("\r\n", "\n"))
        } else {
            (old.to_string(), new.to_string())
        };
        match apply(&view, &old, &new, all) {
            Found::Replaced { text, count, tier } => {
                let out = if crlf { text.replace('\n', "\r\n") } else { text };
                if let Err(e) = std::fs::write(&path, &out) {
                    return ToolOutput::error(&format!("Couldn't write {}: {e}.", path.display()));
                }
                ctx.files.record(&path, out.as_bytes());
                let mut msg = format!(
                    "Edited {}: {count} place{} changed.",
                    path.display(),
                    if count == 1 { "" } else { "s" }
                );
                if tier != "exact" {
                    msg.push_str(&format!(" Matched with {tier}."));
                }
                ToolOutput::ok(&msg)
            }
            Found::Many(n) => ToolOutput::error(&format!(
                "old_string matches {n} places. Add lines around it to make it unique, or set replace_all."
            )),
            Found::Miss => {
                let mut msg = String::from("old_string wasn't found in the file.");
                if !new.is_empty() && view.contains(new.as_str()) {
                    msg.push_str(" new_string is already there: this edit may already be applied.");
                }
                match closest(&view, &old) {
                    Some(lines) => {
                        msg.push_str(&format!("\nThe closest lines are:\n{lines}"));
                    }
                    None => msg.push_str(" Read the file again and copy the lines exactly."),
                }
                ToolOutput::error(&msg)
            }
        }
    }
}
