use super::{number_of, text_of, Class, Tool, ToolContext, ToolOutput};
use crate::pictures::{Format, Picture, NO_IMAGES};
use crate::provider::ToolSpec;
use crate::transcript::ReadReceipt;
use notchling_engine::bridge::net::crypto::hex;
use serde_json::{json, Value};

pub const PAGE_LINES: usize = 2000;
pub const PAGE_BYTES: usize = 50 * 1024;
pub const LINE_CHARS: usize = 2000;
pub const FILE_MAX: u64 = 256 * 1024 * 1024;
const LISTING_MAX: usize = 500;

pub struct Read;

pub fn numbered(n: usize, line: &str) -> String {
    let mut shown: String = line.chars().take(LINE_CHARS).collect();
    if line.chars().count() > LINE_CHARS {
        shown.push_str(" [line cut]");
    }
    format!("{n:>6}\t{shown}")
}

impl Tool for Read {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Read".into(),
            description: "Reads a file with line numbers, or lists a folder. Pages of 2000 lines or 50 KiB: pass offset (first line, from 1) and limit (lines) for the next page. Read a file before you Edit or Write it.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_path": {"type": "string", "description": "Path in the folder."},
                    "offset": {"type": ["integer", "null"], "description": "First line to show, from 1."},
                    "limit": {"type": ["integer", "null"], "description": "Number of lines to show."}
                },
                "required": ["file_path", "offset", "limit"],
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
        let Some(path) = text_of(input, "file_path") else {
            return ToolOutput::error("Read needs a file_path.");
        };
        let format = Format::of(std::path::Path::new(path));
        let path = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutput::error(&e),
        };
        if path.is_dir() {
            return listing(&path, ctx);
        }
        if let Some(format) = format.or_else(|| Format::of(&path)) {
            if !ctx.images {
                return ToolOutput::error(NO_IMAGES);
            }
            return match Picture::read(&path, format) {
                Ok(picture) => ToolOutput {
                    picture: Some(picture),
                    ..ToolOutput::ok(&format!("Image: {}", path.display()))
                },
                Err(e) => ToolOutput::error(&e),
            };
        }
        match std::fs::metadata(&path) {
            Ok(m) if !m.is_file() => {
                return ToolOutput::error(&format!("{} is not a regular file.", path.display()))
            }
            Ok(m) if m.len() > FILE_MAX => {
                return ToolOutput::error(&format!(
                    "{} is larger than 256 MiB; read part of it with Bash (head, sed).",
                    path.display()
                ))
            }
            Err(e) => return ToolOutput::error(&format!("Couldn't read {}: {e}.", path.display())),
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&path).and_then(|f| {
            std::io::Read::read_to_end(&mut std::io::Read::take(f, FILE_MAX + 1), &mut bytes)
        });
        if let Err(e) = read {
            return ToolOutput::error(&format!("Couldn't read {}: {e}.", path.display()));
        }
        if bytes.len() as u64 > FILE_MAX {
            return ToolOutput::error(&format!("{} is larger than 256 MiB.", path.display()));
        }
        if bytes.iter().take(8000).any(|b| *b == 0) {
            return ToolOutput::error(&format!("{} is a binary file.", path.display()));
        }
        let hash = ctx.files.record(&path, &bytes);
        let read = |content| ToolOutput {
            read: path.to_str().map(|path| ReadReceipt {
                path: path.into(),
                hash: hex(&hash),
            }),
            ..ToolOutput::ok(content)
        };
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        if total == 0 {
            return read("[the file is empty]");
        }
        let first = number_of(input, "offset").unwrap_or(1).max(1) as usize;
        if first > total {
            return ToolOutput::error(&format!(
                "The file has {total} lines; offset {first} is past the end."
            ));
        }
        let wanted =
            number_of(input, "limit").map_or(PAGE_LINES, |l| (l as usize).clamp(1, PAGE_LINES));
        let mut out = String::new();
        let mut last = first - 1;
        for (i, line) in lines.iter().enumerate().skip(first - 1).take(wanted) {
            let row = numbered(i + 1, line);
            if out.len() + row.len() + 1 > PAGE_BYTES && last >= first {
                break;
            }
            out.push_str(&row);
            out.push('\n');
            last = i + 1;
        }
        if last < total {
            out.push_str(&format!(
                "[lines {first}-{last} of {total}; read on with offset {}]",
                last + 1
            ));
        }
        read(out.trim_end_matches('\n'))
    }
}

fn listing(path: &std::path::Path, ctx: &ToolContext) -> ToolOutput {
    let Ok(entries) = std::fs::read_dir(path) else {
        return ToolOutput::error(&format!("Couldn't list {}.", path.display()));
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| ctx.searchable(&e.path()))
        .map(|e| {
            let mut name = e.file_name().to_string_lossy().to_string();
            if e.path().is_dir() {
                name.push('/');
            }
            name
        })
        .collect();
    names.sort();
    let extra = names.len().saturating_sub(LISTING_MAX);
    names.truncate(LISTING_MAX);
    let mut out = names.join("\n");
    if extra > 0 {
        out.push_str(&format!("\n[{extra} more entries]"));
    }
    if out.is_empty() {
        out = "[the folder is empty]".into();
    }
    ToolOutput::ok(&out)
}
