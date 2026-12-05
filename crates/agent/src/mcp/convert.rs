use super::client::CallResult;
use crate::pictures::Picture;
use crate::tools::ToolOutput;
use notchling_engine::bridge::net::crypto::base64_decode;
use serde_json::Value;

const MAX_TEXT: usize = 4 * 1024 * 1024;

fn text_of(block: &Value) -> Option<&str> {
    block.get("text").and_then(Value::as_str)
}

fn summary(kind: &str, block: &Value) -> String {
    let mime = block.get("mimeType").and_then(Value::as_str).unwrap_or("");
    let uri = block
        .pointer("/resource/uri")
        .or_else(|| block.get("uri"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut parts = vec![kind.to_string()];
    if !mime.is_empty() {
        parts.push(mime.to_string());
    }
    if !uri.is_empty() {
        parts.push(uri.to_string());
    }
    format!("[{}]", parts.join(" "))
}

pub fn render(server: &str, result: &CallResult, images: bool) -> ToolOutput {
    let mut lines: Vec<String> = Vec::new();
    let mut picture: Option<Picture> = None;
    for block in &result.content {
        match block.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                if let Some(text) = text_of(block) {
                    lines.push(text.to_string());
                }
            }
            "image" => {
                let bytes = block
                    .get("data")
                    .and_then(Value::as_str)
                    .and_then(base64_decode);
                match (
                    images,
                    picture.is_none(),
                    bytes.and_then(Picture::from_bytes),
                ) {
                    (true, true, Some(found)) => {
                        picture = Some(found);
                        lines.push("[image attached]".into());
                    }
                    (false, _, _) => lines.push(format!(
                        "{} (this model can't see images)",
                        summary("image omitted", block)
                    )),
                    _ => lines.push(summary("image omitted", block)),
                }
            }
            "resource" => match block.get("resource") {
                Some(inner) if text_of(inner).is_some() => {
                    lines.push(text_of(inner).unwrap_or("").to_string())
                }
                _ => lines.push(summary("resource", block)),
            },
            "resource_link" => lines.push(summary("resource link", block)),
            "audio" => lines.push(summary("audio omitted", block)),
            other => lines.push(format!("[{} content omitted]", other)),
        }
    }
    if lines.is_empty() {
        if let Some(structured) = &result.structured {
            lines.push(serde_json::to_string_pretty(structured).unwrap_or_default());
        }
    }
    let mut body = lines.join("\n");
    if body.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        body.truncate(end);
        body.push_str("\n[cut: the server's answer was larger than 4 MiB]");
    }
    if body.trim().is_empty() {
        body = "(no output)".into();
    }
    let text = format!("[from MCP server {server}]\n{body}");
    let mut out = if result.is_error {
        ToolOutput::error(&text)
    } else {
        ToolOutput::ok(&text)
    };
    out.picture = picture;
    out
}
