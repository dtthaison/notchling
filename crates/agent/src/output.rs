use crate::ask_card::{waiting_line, CARD_NOTE};
use crate::auto_review::Tally;
use crate::provider::Usage;
use crate::run::{Event, Outcome};
use serde_json::{json, Value};
use std::io::Write;

fn note_line(kind: &str, text: &str) -> String {
    if kind == CARD_NOTE {
        waiting_line(text)
    } else {
        text.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
    StreamJson,
}

impl Format {
    pub fn parse(text: &str) -> Option<Format> {
        match text {
            "text" => Some(Format::Text),
            "json" => Some(Format::Json),
            "stream-json" => Some(Format::StreamJson),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub input_per_million: f64,
    pub output_per_million: f64,
}

pub fn cost_value(usage: &Usage, price: Option<Price>, local: bool) -> Value {
    if let Some(cost) = usage.cost {
        return json!(cost);
    }
    if let Some(p) = price {
        let cost = usage.input as f64 * p.input_per_million / 1e6
            + usage.output as f64 * p.output_per_million / 1e6;
        return json!(cost);
    }
    json!(if local { "self-hosted" } else { "no price" })
}

pub fn usage_value(usage: &Usage) -> Value {
    json!({
        "input": usage.input,
        "cached": usage.cached,
        "output": usage.output,
        "reasoning": usage.reasoning,
    })
}

pub fn result_value(session: &str, outcome: &Outcome, cost: Value) -> Value {
    let mut v = json!({
        "session": session,
        "text": outcome.text,
        "turns": outcome.steps,
        "usage": usage_value(&outcome.usage),
        "context": {"used": outcome.context.used, "window": outcome.context.window},
        "cost": cost,
        "stop": outcome.stop.name(),
        "toolsOff": outcome.tools_off,
        "denied": outcome.denied,
        "denials": outcome.denials,
    });
    if let Some(e) = &outcome.error {
        v["error"] = json!(e);
    }
    v
}

pub fn agent_value(mode: &str, tally: Tally, reviewer: Option<&str>) -> Value {
    let mut v = json!({"mode": mode});
    if mode == "auto" {
        v["auto"] = json!({
            "allowed": tally.allowed,
            "asked": tally.asked,
            "denied": tally.denied,
            "reviewer": reviewer,
        });
    }
    v
}

pub struct Printer<'a> {
    format: Format,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    wrote_text: bool,
    last_newline: bool,
}

impl<'a> Printer<'a> {
    pub fn new(format: Format, out: &'a mut dyn Write, err: &'a mut dyn Write) -> Printer<'a> {
        Printer {
            format,
            out,
            err,
            wrote_text: false,
            last_newline: true,
        }
    }

    pub fn init(&mut self, session: &str, model: &str) {
        if self.format == Format::StreamJson {
            self.line(
                json!({"type": "system", "subtype": "init", "session": session, "model": model}),
            );
        }
    }

    pub fn event(&mut self, event: &Event) {
        match self.format {
            Format::Text => self.text_event(event),
            Format::StreamJson => self.stream_event(event),
            Format::Json => {
                if let Event::Note { kind, text } = event {
                    let _ = writeln!(self.err, "{}", note_line(kind, text));
                }
            }
        }
    }

    fn text_event(&mut self, event: &Event) {
        match event {
            Event::Text(t) => {
                self.wrote_text = true;
                self.last_newline = t.ends_with('\n');
                let _ = self.out.write_all(t.as_bytes());
                let _ = self.out.flush();
            }
            Event::ToolUse { name, .. } => {
                let _ = writeln!(self.err, "[{name}]");
            }
            Event::ToolResult {
                error: true,
                content,
                ..
            } => {
                let first = content.lines().next().unwrap_or("");
                let _ = writeln!(self.err, "  failed: {first}");
            }
            Event::Note { kind, text } => {
                let _ = writeln!(self.err, "{}", note_line(kind, text));
            }
            _ => {}
        }
    }

    fn stream_event(&mut self, event: &Event) {
        let value = match event {
            Event::Text(t) => json!({"type": "text", "text": t}),
            Event::Reasoning(t) => json!({"type": "reasoning", "text": t}),
            Event::ToolUse { id, name, input } => {
                json!({"type": "tool_use", "id": id, "name": name, "input": input})
            }
            Event::ToolResult { id, content, error } => {
                json!({"type": "tool_result", "id": id, "content": content, "error": error})
            }
            Event::Note { kind, text } if *kind == CARD_NOTE => {
                json!({"type": "note", "kind": kind, "text": waiting_line(text), "card": text})
            }
            Event::Note { kind, text } => json!({"type": "note", "kind": kind, "text": text}),
            Event::Usage(u) => json!({"type": "usage", "usage": usage_value(u)}),
        };
        self.line(value);
    }

    fn line(&mut self, value: Value) {
        let _ = writeln!(self.out, "{value}");
        let _ = self.out.flush();
    }

    pub fn finish(&mut self, result: Value) {
        match self.format {
            Format::Text => {
                if self.wrote_text && !self.last_newline {
                    let _ = writeln!(self.out);
                }
            }
            Format::Json => self.line(result),
            Format::StreamJson => {
                let mut v = result;
                v["type"] = json!("result");
                self.line(v);
            }
        }
    }

    pub fn error(&mut self, message: &str) {
        let _ = writeln!(self.err, "{message}");
    }
}
