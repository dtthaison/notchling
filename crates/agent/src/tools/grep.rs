use super::glob::matcher;
use super::walk::{files, relative, MAX_RESULTS};
use super::{flag_of, text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use regex::RegexBuilder;
use serde_json::{json, Value};

const FILE_MAX: u64 = 4 * 1024 * 1024;
const NAMED_FILE_MAX: u64 = 64 * 1024 * 1024;
const LINE_MAX: usize = 400;
const TOO_LARGE: &str =
    "That file is larger than 64 MB, so Grep didn't search it. Read it with an offset.";
const NOT_TEXT: &str = "That file isn't text, so Grep didn't search it.";

pub struct Grep;

impl Tool for Grep {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Grep".into(),
            description: "Searches file contents with a regular expression, skipping what .gitignore hides. output_mode is files_with_matches (default), content or count. At most 100 results.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string"},
                    "path": {"type": ["string", "null"]},
                    "glob": {"type": ["string", "null"], "description": "Only files whose name matches, such as *.rs."},
                    "output_mode": {"type": ["string", "null"], "enum": ["files_with_matches", "content", "count", null]},
                    "case_insensitive": {"type": ["boolean", "null"]}
                },
                "required": ["pattern", "path", "glob", "output_mode", "case_insensitive"],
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
            return ToolOutput::error("Grep needs a pattern.");
        };
        let root = match ctx.resolve(text_of(input, "path").unwrap_or(".")) {
            Ok(p) => p,
            Err(e) => return ToolOutput::error(&e),
        };
        let re = match RegexBuilder::new(pattern)
            .case_insensitive(flag_of(input, "case_insensitive"))
            .build()
        {
            Ok(r) => r,
            Err(e) => return ToolOutput::error(&format!("That pattern isn't valid: {e}")),
        };
        let filter = match text_of(input, "glob")
            .filter(|g| !g.is_empty())
            .map(matcher)
        {
            Some(Ok(m)) => Some(m),
            Some(Err(e)) => return ToolOutput::error(&e),
            None => None,
        };
        let mode = text_of(input, "output_mode").unwrap_or("files_with_matches");
        if !["files_with_matches", "content", "count"].contains(&mode) {
            return ToolOutput::error("output_mode takes files_with_matches, content or count.");
        }
        let mut results: Vec<String> = Vec::new();
        let mut total = 0usize;
        let single = root.is_file();
        let (candidates, left_out) = if single {
            (vec![root.clone()], Default::default())
        } else {
            files(&root, ctx)
        };
        let base = if single {
            root.parent().map(|p| p.to_path_buf()).unwrap_or_default()
        } else {
            root.clone()
        };
        for path in candidates {
            if ctx.cancel.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            if path.is_symlink() || !ctx.searchable(&path) {
                continue;
            }
            let rel = relative(&base, &path);
            if let Some(m) = &filter {
                if !m.is_match(&rel) {
                    continue;
                }
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if single && meta.len() > NAMED_FILE_MAX {
                return ToolOutput::error(TOO_LARGE);
            }
            if !single && meta.len() > FILE_MAX {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if bytes.iter().take(8000).any(|b| *b == 0) {
                if single {
                    return ToolOutput::error(NOT_TEXT);
                }
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let mut count = 0usize;
            for (i, line) in text.lines().enumerate() {
                if !re.is_match(line) {
                    continue;
                }
                count += 1;
                if mode == "content" {
                    total += 1;
                    if results.len() < MAX_RESULTS {
                        let shown: String = line.chars().take(LINE_MAX).collect();
                        results.push(format!("{rel}:{}:{shown}", i + 1));
                    }
                }
            }
            if count > 0 && mode != "content" {
                total += 1;
                if results.len() < MAX_RESULTS {
                    results.push(if mode == "count" {
                        format!("{rel}:{count}")
                    } else {
                        rel.clone()
                    });
                }
            }
        }
        if results.is_empty() {
            return ToolOutput::ok(&left_out.said("[no matches]".into()));
        }
        let mut out = results.join("\n");
        if total > results.len() {
            out.push_str(&format!(
                "\n[{} more not shown: narrow the pattern or the path]",
                total - results.len()
            ));
        }
        ToolOutput::ok(&left_out.said(out))
    }
}
