use crate::provider::{
    ChatRequest, Completion, Message, ModelEntry, Provider, ProviderError, Role, ToolSpec, CUT,
};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub const DEFAULT_CONTEXT: u64 = 32_768;
pub const MAX_WINDOW: u64 = 10_000_000;
const NOT_A_CHAT: &str = "The endpoint answered with something that isn't a chat reply.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolsMode {
    Auto,
    Native,
    Off,
}

impl ToolsMode {
    pub fn parse(text: &str) -> Option<ToolsMode> {
        match text {
            "auto" => Some(ToolsMode::Auto),
            "native" => Some(ToolsMode::Native),
            "off" => Some(ToolsMode::Off),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ToolsMode::Auto => "auto",
            ToolsMode::Native => "native",
            ToolsMode::Off => "off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub context: u64,
    pub context_known: bool,
    pub tools: ToolsMode,
}

impl ModelInfo {
    pub fn new(id: &str, listed: &[ModelEntry], tools: ToolsMode) -> ModelInfo {
        let context = listed.iter().find(|m| m.id == id).and_then(|m| m.context);
        ModelInfo {
            id: id.to_string(),
            context: context.unwrap_or(DEFAULT_CONTEXT),
            context_known: context.is_some(),
            tools,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolSupport {
    Native,
    Text,
    Off,
}

impl ToolSupport {
    pub fn name(self) -> &'static str {
        match self {
            ToolSupport::Native => "native",
            ToolSupport::Text => "text",
            ToolSupport::Off => "off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeReport {
    pub model: String,
    pub tools: ToolSupport,
    pub streams_tool_deltas: bool,
    pub reasoning: bool,
    pub usage: bool,
    pub context: Option<u64>,
    pub context_source: Option<&'static str>,
    pub note: Option<String>,
}

impl ProbeReport {
    pub fn to_json(&self) -> Value {
        json!({
            "model": self.model,
            "tools": self.tools.name(),
            "streamsToolDeltas": self.streams_tool_deltas,
            "reasoning": self.reasoning,
            "usage": self.usage,
            "context": self.context,
            "contextSource": self.context_source,
            "note": self.note,
        })
    }

    pub fn tools_mode(&self) -> ToolsMode {
        match self.tools {
            ToolSupport::Native | ToolSupport::Text => ToolsMode::Native,
            ToolSupport::Off => ToolsMode::Off,
        }
    }
}

pub const SERVING_FIX: &str = "Serve the model with tool calling on: vLLM needs --enable-auto-tool-choice and --tool-call-parser (hermes, or qwen3_coder for Qwen3-Coder); llama.cpp needs --jinja; Ollama needs a model that lists tools.";

pub fn probe_request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![Message::new(
            Role::User,
            "Call the probe_ping tool with value 1. Do not answer in text.",
        )],
        tools: vec![ToolSpec {
            name: "probe_ping".into(),
            description: "Answers pong.".into(),
            parameters: json!({
                "type": "object",
                "properties": {"value": {"type": "integer"}},
                "required": ["value"],
                "additionalProperties": false
            }),
        }],
        max_tokens: Some(256),
        temperature: Some(0.0),
        effort: None,
        patient: false,
        waited: Default::default(),
    }
}

pub fn window_of(
    provider: &dyn Provider,
    model: &str,
    cancel: &Arc<AtomicBool>,
) -> Option<(u64, &'static str)> {
    let list = provider.models(cancel).ok()?;
    window_in(&list, provider, model, cancel)
}

pub fn window_in(
    list: &[ModelEntry],
    provider: &dyn Provider,
    model: &str,
    cancel: &Arc<AtomicBool>,
) -> Option<(u64, &'static str)> {
    match list.iter().find(|m| m.id == model).and_then(|m| m.context) {
        Some(n) if (1..=MAX_WINDOW).contains(&n) => Some((n, "/models")),
        _ => served_window(provider, model, cancel),
    }
}

pub(crate) fn served_window(
    provider: &dyn Provider,
    model: &str,
    cancel: &Arc<AtomicBool>,
) -> Option<(u64, &'static str)> {
    provider
        .served_context(model, cancel)
        .filter(|s| (1..=MAX_WINDOW).contains(&s.tokens))
        .map(|s| (s.tokens, s.source))
}

fn about_tools(message: &str, model: &str) -> bool {
    let rest = message.to_lowercase().replace(&model.to_lowercase(), "");
    rest.contains("tool") || rest.contains("function")
}

fn said_nothing(done: &Completion) -> bool {
    done.finish == CUT
        && !done.marks_end
        && done.usage.is_none()
        && done.tool_calls.is_empty()
        && done.text.is_empty()
        && done.reasoning.is_empty()
}

pub fn probe(
    provider: &dyn Provider,
    model: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<ProbeReport, ProviderError> {
    let listed = provider.models(cancel).ok();
    let mut found = listed
        .as_ref()
        .and_then(|list| list.iter().find(|m| m.id == model))
        .and_then(|m| m.context)
        .filter(|n| (1..=MAX_WINDOW).contains(n))
        .map(|n| (n, "/models"));
    let mut report = ProbeReport {
        model: model.to_string(),
        tools: ToolSupport::Off,
        streams_tool_deltas: false,
        reasoning: false,
        usage: false,
        context: None,
        context_source: None,
        note: None,
    };
    let outcome = provider.complete(&probe_request(model), cancel, &mut |_| {});
    if found.is_none() && listed.is_some() {
        found = served_window(provider, model, cancel);
    }
    report.context = found.map(|f| f.0);
    report.context_source = found.map(|f| f.1);
    match outcome {
        Ok(done) if said_nothing(&done) => Err(ProviderError::Network(NOT_A_CHAT.into())),
        Ok(done) => {
            report.reasoning = !done.reasoning.is_empty();
            report.usage = done.usage.is_some();
            report.streams_tool_deltas = done.tool_delta_events > 1;
            if done.text_calls {
                report.tools = ToolSupport::Text;
                report.note = Some(format!("The model wrote the call as text. {SERVING_FIX}"));
            } else if !done.tool_calls.is_empty() {
                report.tools = ToolSupport::Native;
            } else if done.text.contains("<tool_call>") || done.text.contains("<function=") {
                report.tools = ToolSupport::Text;
                report.note = Some(format!("The model wrote the call as text. {SERVING_FIX}"));
            } else {
                report.note = Some(format!("The model didn't call the tool. {SERVING_FIX}"));
            }
            Ok(report)
        }
        Err(ProviderError::Tools(m)) if about_tools(&m, model) => {
            report.note = Some(format!("{m}. {SERVING_FIX}"));
            Ok(report)
        }
        Err(ProviderError::Tools(message)) => Err(ProviderError::Status { code: 400, message }),
        Err(e) => Err(e),
    }
}
