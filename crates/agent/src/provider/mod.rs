mod busy;
pub(crate) mod ollama;
pub mod openai;
mod openai_content;
mod quoting;
pub mod textform;
mod too_long;

use serde_json::Value;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: String,
    pub images: Vec<crate::pictures::Picture>,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
}

impl Message {
    pub fn new(role: Role, content: &str) -> Message {
        Message {
            role,
            content: content.to_string(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    pub fn tool_result(call: &str, content: &str) -> Message {
        Message {
            role: Role::Tool,
            content: content.to_string(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: Some(call.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub raw_arguments: String,
}

impl ToolCall {
    pub fn is_complete(&self) -> bool {
        let raw = self.raw_arguments.trim();
        raw.is_empty() || serde_json::from_str::<Value>(raw).is_ok()
    }

    pub fn sent_arguments(&self) -> String {
        match serde_json::from_str::<Value>(&self.raw_arguments) {
            Ok(Value::Object(_)) => self.raw_arguments.clone(),
            _ => match self.arguments() {
                Ok(Value::Object(fields)) => Value::Object(fields).to_string(),
                _ => "{}".to_string(),
            },
        }
    }

    pub fn arguments(&self) -> Result<Value, String> {
        if self.raw_arguments.trim().is_empty() {
            return Ok(Value::Object(Default::default()));
        }
        textform::repair_json(&self.raw_arguments)
            .ok_or_else(|| "The arguments are not valid JSON.".to_string())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub effort: Option<crate::model_options::Effort>,
    pub patient: bool,
    pub waited: Waited,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cost: Option<f64>,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
        self.reasoning += other.reasoning;
        self.cost = match (self.cost, other.cost) {
            (Some(a), Some(b)) => Some(a + b),
            (a, None) => a,
            (None, b) => b,
        };
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delta {
    Text(String),
    Reasoning(String),
    Busy {
        wait: std::time::Duration,
        say: bool,
        so_far: Waited,
    },
}

pub const CUT: &str = "cut";
pub use busy::{BusyWaits, Waited};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Completion {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Usage>,
    pub finish: String,
    pub marks_end: bool,
    pub tool_delta_events: usize,
    pub text_calls: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    Tools(String),
    Status { code: u16, message: String },
    TooLong { limit: Option<u64>, message: String },
    Network(String),
    Unreachable(String),
    Cut(String),
    Cancelled,
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProviderError::Tools(m) => write!(f, "The model can't use tools: {m}"),
            ProviderError::Status { message, .. } | ProviderError::TooLong { message, .. } => {
                f.write_str(message)
            }
            ProviderError::Network(m) | ProviderError::Unreachable(m) | ProviderError::Cut(m) => {
                f.write_str(m)
            }
            ProviderError::Cancelled => f.write_str("Stopped."),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: String,
    pub context: Option<u64>,
}

pub trait Provider: Send + Sync {
    fn complete(
        &self,
        request: &ChatRequest,
        cancel: &Arc<AtomicBool>,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<Completion, ProviderError>;

    fn models(&self, cancel: &Arc<AtomicBool>) -> Result<Vec<ModelEntry>, ProviderError>;

    fn ollama_context(&self, _cancel: &Arc<AtomicBool>) -> Option<OllamaContext> {
        None
    }

    fn served_context(&self, _model: &str, _cancel: &Arc<AtomicBool>) -> Option<Served> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Served {
    pub tokens: u64,
    pub source: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OllamaContext {
    Reported(u64),
    Default,
}
