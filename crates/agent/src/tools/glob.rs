use super::walk::{files, relative, MAX_RESULTS};
use super::{text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use globset::{Glob as Pattern, GlobBuilder};
use serde_json::{json, Value};

pub struct Glob;

pub fn matcher(pattern: &str) -> Result<globset::GlobMatcher, String> {
    let full = if pattern.contains('/') {
        pattern.trim_start_matches("./").to_string()
    } else {
        format!("**/{pattern}")
    };
    GlobBuilder::new(&full)
        .literal_separator(true)
        .build()
        .map(|g: Pattern| g.compile_matcher())
        .map_err(|e| format!("That pattern isn't valid: {e}."))
}

impl Tool for Glob {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Glob".into(),
            description: "Finds files by name pattern such as **/*.rs, skipping what .gitignore hides. At most 100 paths.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string"},
                    "path": {"type": ["string", "null"], "description": "Folder to search; the working folder by default."}
                },
                "required": ["pattern", "path"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Read
    }

    fn read_only(&self) -> bool {
        true
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let Some(pattern) = text_of(input, "pattern") else {
            return ToolOutput::error("Glob needs a pattern.");
        };
        let root = match ctx.resolve(text_of(input, "path").unwrap_or(".")) {
            Ok(p) => p,
            Err(e) => return ToolOutput::error(&e),
        };
        let m = match matcher(pattern) {
            Ok(m) => m,
            Err(e) => return ToolOutput::error(&e),
        };
        let (walked, left_out) = files(&root, ctx);
        let mut found: Vec<String> = walked
            .iter()
            .map(|p| relative(&root, p))
            .filter(|r| m.is_match(r))
            .collect();
        if found.is_empty() {
            return ToolOutput::ok(&left_out.said("[no files match]".into()));
        }
        let extra = found.len().saturating_sub(MAX_RESULTS);
        found.truncate(MAX_RESULTS);
        let mut out = found.join("\n");
        if extra > 0 {
            out.push_str(&format!("\n[{extra} more not shown: narrow the pattern]"));
        }
        ToolOutput::ok(&left_out.said(out))
    }
}
