pub mod guard;

use crate::catalog::ToolsMode;
use crate::provider::{
    ChatRequest, Completion, Delta, Message, Provider, ProviderError, Role, ToolCall, Usage,
};
use crate::secrets::Masker;
use crate::tools::{Registry, ToolContext};
use crate::transcript::{text_blocks, Block, Line, Writer};
use guard::DoomLoop;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const MAX_STEPS: u32 = 200;
const REPEATED: &str = "Stopped: the same call came three times.";
const INTERRUPTED: &str = "Interrupted by the user.";

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Clone, Debug)]
pub struct Config {
    pub model: String,
    pub system: String,
    pub max_steps: u32,
    pub max_budget_tokens: Option<u64>,
    pub tools: ToolsMode,
    pub window: u64,
    pub source: String,
    pub context: String,
}

pub enum Event<'a> {
    Text(&'a str),
    Reasoning(&'a str),
    ToolUse {
        id: &'a str,
        name: &'a str,
        input: &'a Value,
    },
    ToolResult {
        id: &'a str,
        content: &'a str,
        error: bool,
    },
    Note {
        kind: &'a str,
        text: &'a str,
    },
    Usage(&'a Usage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Done,
    Interrupted,
    Error,
    MaxSteps,
    Loop,
    Budget,
}

impl Stop {
    pub fn name(self) -> &'static str {
        match self {
            Stop::Done => "done",
            Stop::Interrupted => "interrupted",
            Stop::Error => "error",
            Stop::MaxSteps => "max_steps",
            Stop::Loop => "loop",
            Stop::Budget => "budget",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub stop: Stop,
    pub text: String,
    pub steps: u32,
    pub usage: Usage,
    pub denied: u32,
    pub tools_off: bool,
    pub error: Option<String>,
}

pub struct Session<'a> {
    provider: &'a dyn Provider,
    registry: &'a Registry,
    config: Config,
    cwd: PathBuf,
    writer: Option<Writer>,
    masker: Masker,
    history: Vec<Message>,
    turn: u32,
    tools_off: bool,
    transcript_failed: bool,
}

impl<'a> Session<'a> {
    pub fn new(
        provider: &'a dyn Provider,
        registry: &'a Registry,
        config: Config,
        cwd: PathBuf,
        writer: Option<Writer>,
        masker: Masker,
    ) -> Session<'a> {
        let tools_off = config.tools == ToolsMode::Off;
        let history = vec![Message::new(Role::System, &config.system)];
        Session {
            provider,
            registry,
            config,
            cwd,
            writer,
            masker,
            history,
            turn: 0,
            tools_off,
            transcript_failed: false,
        }
    }

    pub fn transcript_failed(&self) -> bool {
        self.transcript_failed
    }

    pub fn tools_off(&self) -> bool {
        self.tools_off
    }

    fn log(&mut self, line: Line) {
        if let Some(writer) = self.writer.as_mut() {
            if writer.append(now_ms(), line).is_err() {
                self.transcript_failed = true;
            }
        }
    }

    fn request(&self) -> ChatRequest {
        let tools = if self.tools_off || self.registry.is_empty() {
            Vec::new()
        } else {
            self.registry.specs()
        };
        let mut messages = self.history.clone();
        if tools.is_empty() {
            if let Some(first) = messages.first_mut() {
                first
                    .content
                    .push_str(" You have no tools here: answer in text.");
            }
        }
        ChatRequest {
            model: self.config.model.clone(),
            messages,
            tools,
            max_tokens: None,
            temperature: None,
        }
    }

    pub fn run(
        &mut self,
        prompt: &str,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Outcome {
        self.turn += 1;
        let turn = self.turn;
        let id = format!("u{turn}");
        self.log(Line::User {
            id,
            text: self.masker.mask(prompt),
            source: self.config.source.clone(),
            outbox: None,
        });
        self.log(Line::TurnStart {
            turn,
            model: self.config.model.clone(),
        });
        let first = if turn == 1 && !self.config.context.is_empty() {
            format!("{}\n\n{prompt}", self.config.context)
        } else {
            prompt.to_string()
        };
        self.history.push(Message::new(Role::User, &first));
        let mut out = Outcome {
            stop: Stop::Done,
            text: String::new(),
            steps: 0,
            usage: Usage::default(),
            denied: 0,
            tools_off: self.tools_off,
            error: None,
        };
        let mut doom = DoomLoop::default();
        loop {
            if cancel.load(Ordering::SeqCst) {
                out.stop = Stop::Interrupted;
                break;
            }
            if out.steps >= self.config.max_steps.min(MAX_STEPS) {
                out.stop = Stop::MaxSteps;
                break;
            }
            if let Some(budget) = self.config.max_budget_tokens {
                if out.usage.input + out.usage.output >= budget {
                    out.stop = Stop::Budget;
                    break;
                }
            }
            out.steps += 1;
            let request = self.request();
            let sent_tools = !request.tools.is_empty();
            let mut shown = String::new();
            let masker = self.masker.clone();
            let mut stream = masker.stream();
            let result = self.provider.complete(&request, cancel, &mut |d| match d {
                Delta::Text(t) => {
                    let safe = stream.push(&t);
                    shown.push_str(&safe);
                    if !safe.is_empty() {
                        on(Event::Text(&safe));
                    }
                }
                Delta::Reasoning(t) => on(Event::Reasoning(&masker.mask(&t))),
            });
            let tail = stream.finish();
            if !tail.is_empty() {
                shown.push_str(&tail);
                on(Event::Text(&tail));
            }
            let completion = match result {
                Ok(c) => c,
                Err(ProviderError::Tools(_))
                    if sent_tools && self.config.tools == ToolsMode::Auto =>
                {
                    self.tools_off = true;
                    out.tools_off = true;
                    out.steps -= 1;
                    let text = "This model has no tool calling; tools are off.";
                    self.log(Line::Note {
                        kind: "tools_off".into(),
                        text: text.into(),
                    });
                    on(Event::Note {
                        kind: "tools_off",
                        text,
                    });
                    continue;
                }
                Err(ProviderError::Cancelled) => {
                    if !shown.is_empty() {
                        let blocks = text_blocks(&shown);
                        self.log(Line::Assistant {
                            id: format!("a{}", out.steps),
                            turn,
                            blocks,
                            interrupted: Some(true),
                        });
                    }
                    out.stop = Stop::Interrupted;
                    break;
                }
                Err(e) => {
                    out.stop = Stop::Error;
                    out.error = Some(self.masker.mask(&e.to_string()));
                    break;
                }
            };
            if self.step(turn, &mut out, completion, cancel, &mut doom, on) {
                break;
            }
        }
        self.log(Line::TurnEnd {
            turn,
            reason: out.stop.name().into(),
            error: out.error.clone(),
        });
        out
    }

    fn step(
        &mut self,
        turn: u32,
        out: &mut Outcome,
        completion: Completion,
        cancel: &Arc<AtomicBool>,
        doom: &mut DoomLoop,
        on: &mut dyn FnMut(Event),
    ) -> bool {
        let text = self.masker.mask(&completion.text);
        let mut blocks = Vec::new();
        if !completion.reasoning.is_empty() {
            blocks.push(Block::Thinking {
                text: self.masker.mask(&completion.reasoning),
            });
        }
        if !text.is_empty() {
            blocks.push(Block::Text { text: text.clone() });
        }
        for call in &completion.tool_calls {
            let input = call
                .arguments()
                .unwrap_or_else(|_| Value::String(self.masker.mask(&call.raw_arguments)));
            blocks.push(Block::ToolUse {
                id: call.id.clone(),
                name: call.name.clone(),
                input,
            });
        }
        self.log(Line::Assistant {
            id: format!("a{}", out.steps),
            turn,
            blocks,
            interrupted: None,
        });
        if let Some(usage) = &completion.usage {
            out.usage.add(usage);
            on(Event::Usage(usage));
            self.log(Line::Usage {
                turn,
                model: self.config.model.clone(),
                input: usage.input,
                cached: usage.cached,
                output: usage.output,
                reasoning: usage.reasoning,
                cost: usage.cost,
                window: self.config.window,
            });
        }
        let mut message = Message::new(Role::Assistant, &text);
        message.tool_calls = completion.tool_calls.clone();
        self.history.push(message);
        out.text = text;
        if completion.tool_calls.is_empty() {
            out.stop = Stop::Done;
            return true;
        }
        let mut stopping: Option<Stop> = None;
        for call in &completion.tool_calls {
            let (content, error, ms) = match stopping {
                Some(Stop::Loop) => (REPEATED.to_string(), true, 0),
                Some(_) => (INTERRUPTED.to_string(), true, 0),
                None if cancel.load(Ordering::SeqCst) => {
                    stopping = Some(Stop::Interrupted);
                    (INTERRUPTED.to_string(), true, 0)
                }
                None if doom.third(call) => {
                    stopping = Some(Stop::Loop);
                    (REPEATED.to_string(), true, 0)
                }
                None => self.run_tool(call, cancel, on),
            };
            let content = self.masker.mask(&content);
            on(Event::ToolResult {
                id: &call.id,
                content: &content,
                error,
            });
            self.log(Line::ToolResult {
                call: call.id.clone(),
                content: text_blocks(&content),
                error,
                ms,
                cut: None,
                spill: None,
            });
            self.history.push(Message::tool_result(&call.id, &content));
        }
        if let Some(stop) = stopping {
            out.stop = stop;
            return true;
        }
        false
    }

    fn run_tool(
        &mut self,
        call: &ToolCall,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> (String, bool, u64) {
        let args = call.arguments();
        let shown = args.clone().unwrap_or(Value::Null);
        on(Event::ToolUse {
            id: &call.id,
            name: &call.name,
            input: &shown,
        });
        let Some(tool) = self.registry.get(&call.name) else {
            return (format!("There is no tool named {}.", call.name), true, 0);
        };
        let input = match args {
            Ok(v) => v,
            Err(m) => return (m, true, 0),
        };
        let ctx = ToolContext {
            cwd: self.cwd.clone(),
            cancel: cancel.clone(),
        };
        let started = Instant::now();
        let result = tool.run(&input, &ctx);
        (
            result.content,
            result.is_error,
            started.elapsed().as_millis() as u64,
        )
    }
}
