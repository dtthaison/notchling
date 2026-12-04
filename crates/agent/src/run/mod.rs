pub mod guard;
mod input;

use crate::catalog::ToolsMode;
use crate::permission::{Mode, Permissions, Request, Verdict};
use crate::provider::textform::{coerce, schema_error};
use crate::provider::{
    ChatRequest, Completion, Delta, Message, Provider, ProviderError, Role, ToolCall, Usage, CUT,
};
use crate::secrets::Masker;
use crate::tools::ledger::Ledger;
use crate::tools::spill::cap;
use crate::tools::{Registry, Todo, ToolContext};
use crate::transcript::{text_blocks, Block, Line, Record, Writer};
use guard::DoomLoop;
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const MAX_STEPS: u32 = 200;
const REPEATED: &str = "Stopped: the same call came three times.";
const INTERRUPTED: &str = "Interrupted by the user.";
const CUT_CALL: &str = "The answer was cut off, so this call's arguments are incomplete and it was not run. Send the call again, shorter.";
const BAD_RETRIES: u32 = 2;
const BAD_STOP: &str =
    "The model keeps sending tool calls with arguments that don't fit. Say what you want done, or try another model.";

fn retry_text(problem: &str, schema: &Value) -> String {
    format!("{problem} Send the call again with arguments that fit this schema: {schema}")
}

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
    pub denials: Vec<String>,
    pub tools_off: bool,
    pub error: Option<String>,
}

pub struct Session<'a> {
    provider: &'a dyn Provider,
    registry: &'a Registry,
    config: Config,
    input: input::Input,
    cwd: PathBuf,
    writer: Option<Writer>,
    masker: Masker,
    history: Vec<Message>,
    turn: u32,
    tools_off: bool,
    transcript_failed: bool,
    permissions: Permissions,
    files: Arc<Ledger>,
    todos: Arc<Mutex<Vec<Todo>>>,
    id: String,
    bad_streak: u32,
    used_ids: HashSet<String>,
    spills: u32,
}

struct Ran {
    content: String,
    picture: Option<crate::pictures::Picture>,
    error: bool,
    ms: u64,
    denial: Option<String>,
    bad: bool,
}

impl Ran {
    fn failed(content: String) -> Ran {
        Ran {
            content,
            picture: None,
            error: true,
            ms: 0,
            denial: None,
            bad: false,
        }
    }

    fn bad(content: String) -> Ran {
        Ran {
            bad: true,
            ..Ran::failed(content)
        }
    }
}

fn joined(blocks: &[Block]) -> String {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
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
            input: input::Input::new(&config.model),
            config,
            cwd,
            writer,
            masker,
            history,
            turn: 0,
            tools_off,
            transcript_failed: false,
            permissions: Permissions::headless(Mode::Ask),
            files: Arc::new(Ledger::default()),
            todos: Arc::new(Mutex::new(Vec::new())),
            id: String::new(),
            bad_streak: 0,
            used_ids: HashSet::new(),
            spills: 0,
        }
    }

    pub fn resume(&mut self, records: &[Record]) {
        let mut pending: Vec<String> = Vec::new();
        for record in records {
            match &record.line {
                Line::TurnStart { turn, .. } => self.turn = self.turn.max(*turn),
                Line::User {
                    text, attachments, ..
                } => {
                    self.close_calls(&mut pending);
                    let mut message = Self::user_message(text, attachments);
                    message.images = self.restore_pictures(attachments);
                    self.history.push(message);
                }
                Line::Assistant { blocks, .. } => {
                    self.close_calls(&mut pending);
                    let mut message = Message::new(Role::Assistant, &joined(blocks));
                    for block in blocks {
                        if let Block::ToolUse { id, name, input } = block {
                            self.used_ids.insert(id.clone());
                            pending.push(id.clone());
                            message.tool_calls.push(ToolCall {
                                id: id.clone(),
                                name: name.clone(),
                                raw_arguments: match input {
                                    Value::String(raw) => raw.clone(),
                                    other => other.to_string(),
                                },
                            });
                        }
                    }
                    self.history.push(message);
                }
                Line::ToolResult { call, content, .. } => {
                    pending.retain(|p| p != call);
                    let mut message = Message::tool_result(call, &joined(content));
                    message.images = self.restore_pictures(content);
                    self.history.push(message);
                }
                _ => {}
            }
        }
        self.close_calls(&mut pending);
    }

    fn close_calls(&mut self, pending: &mut Vec<String>) {
        for call in std::mem::take(pending) {
            self.history.push(Message::tool_result(&call, INTERRUPTED));
            self.log(Line::ToolResult {
                call,
                content: text_blocks(INTERRUPTED),
                error: true,
                ms: 0,
                cut: None,
                spill: None,
            });
        }
    }

    pub fn turns(&self) -> u32 {
        self.turn
    }

    pub fn with_permissions(mut self, permissions: Permissions) -> Session<'a> {
        self.permissions = permissions;
        self
    }

    pub fn with_id(mut self, id: &str) -> Session<'a> {
        self.id = id.to_string();
        self
    }

    pub fn todos(&self) -> Vec<Todo> {
        self.todos.lock().map(|t| t.clone()).unwrap_or_default()
    }

    fn spill_dir(&self) -> PathBuf {
        match &self.writer {
            Some(w) => w.folder().join("spill"),
            None => std::env::temp_dir().join(format!(
                "nl-agent-spill-{}",
                if self.id.is_empty() {
                    std::process::id().to_string()
                } else {
                    self.id.clone()
                }
            )),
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
            self.input.profile.specs(self.registry)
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
            effort: self.input.effort,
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
        let files = self.prompt_files(prompt);
        let mut message = Self::user_message(prompt, &files.blocks);
        message.images = files.images;
        self.log(Line::User {
            id,
            text: self.masker.mask(prompt),
            attachments: files.blocks,
            source: self.config.source.clone(),
            outbox: None,
        });
        self.log(Line::TurnStart {
            turn,
            model: self.config.model.clone(),
        });
        if turn == 1 && !self.config.context.is_empty() {
            message.content = format!("{}\n\n{}", self.config.context, message.content);
        }
        self.history.push(message);
        let mut out = Outcome {
            stop: Stop::Done,
            text: String::new(),
            steps: 0,
            usage: Usage::default(),
            denied: 0,
            denials: Vec::new(),
            tools_off: self.tools_off,
            error: None,
        };
        let mut doom = DoomLoop::default();
        self.bad_streak = 0;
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

    fn unique_ids(&mut self, calls: &mut [ToolCall]) {
        for call in calls {
            let mut n = 1;
            let mut id = call.id.clone();
            while !self.used_ids.insert(id.clone()) {
                n += 1;
                id = format!("{}_{n}", call.id);
            }
            call.id = id;
        }
    }

    fn step(
        &mut self,
        turn: u32,
        out: &mut Outcome,
        mut completion: Completion,
        cancel: &Arc<AtomicBool>,
        doom: &mut DoomLoop,
        on: &mut dyn FnMut(Event),
    ) -> bool {
        let mut calls = std::mem::take(&mut completion.tool_calls);
        self.unique_ids(&mut calls);
        completion.tool_calls = calls;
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
        let cut = matches!(completion.finish.as_str(), "length" | CUT);
        for call in &completion.tool_calls {
            let ran = match stopping {
                Some(Stop::Loop) => Ran::failed(REPEATED.to_string()),
                Some(_) => Ran::failed(INTERRUPTED.to_string()),
                None if cancel.load(Ordering::SeqCst) => {
                    stopping = Some(Stop::Interrupted);
                    Ran::failed(INTERRUPTED.to_string())
                }
                None if doom.third(call) => {
                    stopping = Some(Stop::Loop);
                    Ran::failed(REPEATED.to_string())
                }
                None => self.run_tool(call, cut, cancel, on),
            };
            if ran.bad {
                self.bad_streak += 1;
            } else if stopping.is_none() {
                self.bad_streak = 0;
            }
            if let Some(reason) = &ran.denial {
                out.denied += 1;
                out.denials
                    .push(self.masker.mask(&format!("{}: {reason}", call.name)));
            }
            let masked = self.masker.mask(&ran.content);
            self.spills += 1;
            let spill_name = format!("{}-{}", self.spills, call.id);
            let (content, cut, spill) = match cap(&masked, &spill_name, &self.spill_dir()) {
                Some(capped) => (
                    capped.text,
                    Some(true),
                    capped.spill.map(|p| p.display().to_string()),
                ),
                None => (masked, None, None),
            };
            on(Event::ToolResult {
                id: &call.id,
                content: &content,
                error: ran.error,
            });
            let mut blocks = text_blocks(&content);
            blocks.extend(ran.picture.as_ref().and_then(|p| self.saved_picture(p)));
            self.log(Line::ToolResult {
                call: call.id.clone(),
                content: blocks,
                error: ran.error,
                ms: ran.ms,
                cut,
                spill,
            });
            let mut message = Message::tool_result(&call.id, &content);
            message.images.extend(ran.picture);
            self.history.push(message);
        }
        if let Some(stop) = stopping {
            out.stop = stop;
            return true;
        }
        if self.bad_streak > BAD_RETRIES {
            out.stop = Stop::Error;
            out.error = Some(BAD_STOP.to_string());
            return true;
        }
        false
    }

    fn run_tool(
        &mut self,
        call: &ToolCall,
        cut: bool,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Ran {
        let args = call.arguments();
        let shown = args.clone().unwrap_or(Value::Null);
        on(Event::ToolUse {
            id: &call.id,
            name: &call.name,
            input: &shown,
        });
        if cut && !call.is_complete() {
            return Ran::bad(CUT_CALL.to_string());
        }
        let Some(tool) = self
            .registry
            .get(&call.name)
            .filter(|_| self.input.profile.allows(&call.name))
        else {
            return Ran::bad(format!("There is no tool named {}.", call.name));
        };
        let spec = tool.spec();
        let mut input = match args {
            Ok(v) => v,
            Err(m) => return Ran::bad(retry_text(&m, &spec.parameters)),
        };
        coerce(&mut input, &spec.parameters);
        if let Some(m) = schema_error(&input, &spec.parameters) {
            return Ran::bad(retry_text(&m, &spec.parameters));
        }
        let name = spec.name;
        let detail = self.masker.mask(&tool.detail(&input));
        let request = Request {
            class: tool.class(),
            tool: &name,
            detail: &detail,
            grant: tool.grant(&input),
        };
        let call_id = call.id.clone();
        let masker = self.masker.clone();
        let (writer, failed) = (&mut self.writer, &mut self.transcript_failed);
        let verdict = self.permissions.decide(&request, &mut |state, by, reason| {
            if let Some(w) = writer.as_mut() {
                let line = Line::Permission {
                    call: call_id.clone(),
                    tool: name.clone(),
                    state: state.to_string(),
                    by: by.to_string(),
                    reason: reason.map(|r| masker.mask(r)),
                };
                if w.append(now_ms(), line).is_err() {
                    *failed = true;
                }
            }
        });
        if let Verdict::Refused(reason) = verdict {
            return Ran {
                content: reason.clone(),
                picture: None,
                error: true,
                ms: 0,
                denial: Some(reason),
                bad: false,
            };
        }
        let mut ctx = ToolContext::new(self.cwd.clone(), cancel.clone());
        ctx.files = self.files.clone();
        ctx.todos = self.todos.clone();
        ctx.prompter = self.permissions.prompter();
        ctx.session = self.id.clone();
        ctx.images = self.input.images;
        ctx.roots.push(self.spill_dir());
        let started = Instant::now();
        let result = tool.run(&input, &ctx);
        Ran {
            content: result.content,
            picture: result.picture,
            error: result.is_error,
            ms: started.elapsed().as_millis() as u64,
            denial: None,
            bad: false,
        }
    }
}
