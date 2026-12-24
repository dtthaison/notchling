mod auto;
mod compact;
mod compact_resume;
mod gate;
pub mod guard;
mod shell;
mod tool_approval;

pub use compact::ContextUsage;
pub use gate::PrompterGate;
pub use shell::ShellRun;
mod input;
mod mailbox;
mod network;
mod slips;

pub use mailbox::{Delivery, Mailbox, Pending};
pub use network::{NetworkWaits, NETWORK_NOTE, NETWORK_SOURCE, NO_END_NOTE};
pub use slips::LENGTH_NOTE;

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
use crate::transcript::{text_blocks, Block, Line, ReadReceipt, Shared, Writer};
use compact::Context;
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
const NO_TOOLS: &str = "You have no tools here: answer in text. The call was not run.";
const UNFINISHED: &str = "The answer did not end normally, so it was not used.";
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

#[derive(Clone, Copy)]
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
    pub context: ContextUsage,
}

pub struct Session<'a> {
    provider: &'a dyn Provider,
    registry: &'a Registry,
    config: Config,
    input: input::Input,
    cwd: PathBuf,
    writer: Option<Shared>,
    mailbox: Mailbox,
    masker: Masker,
    history: Context,
    turn: u32,
    tools_off: bool,
    transcript_failed: bool,
    permissions: Permissions,
    sandbox: crate::sandbox_paths::Sandbox,
    files: Arc<Ledger>,
    todos: Arc<Mutex<Vec<Todo>>>,
    id: String,
    bad_streak: u32,
    used_ids: HashSet<String>,
    spills: u32,
    shells: u32,
    gate: Option<Arc<dyn notchling_engine::checks::turn_gate::TurnGate>>,
    network: NetworkWaits,
    reached: bool,
    marks_end: bool,
    told_no_end: bool,
    told_context: bool,
}

#[derive(Default)]
struct Origin {
    id: Option<String>,
    source: Option<String>,
    outbox: Option<String>,
}

struct Ran {
    content: String,
    picture: Option<crate::pictures::Picture>,
    error: bool,
    ms: u64,
    denial: Option<String>,
    bad: bool,
    read: Option<ReadReceipt>,
}

pub(crate) const CANCELLED_BEFORE_RUN: &str = "The turn was cancelled before this ran.";

impl Ran {
    fn failed(content: String) -> Ran {
        Ran {
            content,
            picture: None,
            error: true,
            ms: 0,
            denial: None,
            bad: false,
            read: None,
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
        let writer = writer.map(Shared::new);
        let mailbox = Mailbox::new(writer.clone(), masker.clone());
        let mut history = Context::default();
        history.push(Message::new(Role::System, &config.system), None, 0);
        Session {
            provider,
            registry,
            input: input::Input::new(&config.model),
            config,
            cwd,
            writer,
            mailbox,
            masker,
            history,
            turn: 0,
            tools_off,
            transcript_failed: false,
            permissions: Permissions::headless(Mode::Ask),
            sandbox: crate::sandbox_paths::Sandbox::default(),
            files: Arc::new(Ledger::default()),
            todos: Arc::new(Mutex::new(Vec::new())),
            id: String::new(),
            bad_streak: 0,
            used_ids: HashSet::new(),
            spills: 0,
            shells: 0,
            gate: None,
            network: NetworkWaits::default(),
            reached: false,
            marks_end: false,
            told_no_end: false,
            told_context: false,
        }
    }

    pub fn turns(&self) -> u32 {
        self.turn
    }

    pub fn with_permissions(mut self, mut permissions: Permissions) -> Session<'a> {
        permissions.keep_seen(&mut self.permissions);
        permissions.set_folder(self.cwd.clone());
        self.permissions = permissions;
        self
    }

    pub(crate) fn with_sandbox(mut self, sandbox: crate::sandbox_paths::Sandbox) -> Self {
        self.mailbox.set_sandbox(sandbox.profile.is_some(), false);
        self.sandbox = sandbox;
        self
    }

    pub(crate) fn with_full_without_sandbox(self, allowed: bool) -> Self {
        let working = self.sandbox.profile.is_some();
        self.mailbox.set_sandbox(working, allowed);
        self
    }

    pub fn mailbox(&self) -> Mailbox {
        self.mailbox.clone()
    }

    pub fn transcript(&self) -> Option<Shared> {
        self.writer.clone()
    }

    pub fn model(&self) -> &str {
        &self.config.model
    }

    pub fn mode(&self) -> Mode {
        self.permissions.mode()
    }

    pub fn review_tally(&self) -> crate::auto_review::Tally {
        self.permissions.review_tally()
    }

    pub fn reviewer_model(&self) -> Option<String> {
        self.permissions.reviewer_model()
    }

    pub fn effort(&self) -> Option<crate::model_options::Effort> {
        self.input.effort
    }

    pub fn load_models(&self, cancel: &Arc<AtomicBool>) -> Vec<String> {
        if !self.mailbox.has_models() {
            if let Ok(list) = self.provider.models(cancel) {
                self.mailbox
                    .set_models(list.into_iter().map(|m| m.id).collect());
            }
        }
        self.mailbox.models().unwrap_or_default()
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
        self.transcript_failed || self.mailbox.failed()
    }

    pub fn tools_off(&self) -> bool {
        self.tools_off
    }

    fn log(&mut self, line: Line) -> bool {
        if let Some(writer) = self.writer.as_ref() {
            if writer.append(now_ms(), line).is_err() {
                self.transcript_failed = true;
                return false;
            }
        }
        true
    }

    fn request(&self) -> ChatRequest {
        let tools = if self.tools_off || self.registry.is_empty() {
            Vec::new()
        } else {
            self.input.profile.specs(self.registry, self.input.skills)
        };
        let mut messages = self.history.messages();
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
        self.run_turn(prompt, Origin::default(), cancel, on)
    }

    pub fn run_with_outbox(
        &mut self,
        prompt: &str,
        outbox: Option<&str>,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Outcome {
        let origin = Origin {
            outbox: outbox.map(str::to_string),
            ..Origin::default()
        };
        self.run_turn(prompt, origin, cancel, on)
    }

    pub fn run_next(
        &mut self,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Option<Outcome> {
        let pending = self.mailbox.take_next()?;
        let origin = Origin {
            id: Some(pending.id),
            source: Some(pending.source),
            outbox: pending.outbox,
        };
        Some(self.run_turn(&pending.text, origin, cancel, on))
    }

    fn run_turn(
        &mut self,
        prompt: &str,
        origin: Origin,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Outcome {
        self.mailbox.begin_turn();
        let out = self.turn_loop(prompt, origin, cancel, on);
        let change = self.mailbox.end_turn();
        self.apply(change);
        out
    }

    fn accept(&mut self, id: &str, text: &str, source: &str, outbox: Option<String>) -> Message {
        let files = self.prompt_files(text);
        let mut message = Self::user_message(text, &files.blocks);
        message.images = files.images;
        self.log(Line::User {
            id: id.to_string(),
            text: self.masker.mask(text),
            attachments: files.blocks,
            source: source.to_string(),
            outbox,
        });
        message
    }

    pub fn apply_pending(&mut self) {
        self.apply_changes();
    }

    fn apply_changes(&mut self) {
        let change = self.mailbox.take_change();
        self.apply(change);
    }

    fn apply(&mut self, change: mailbox::Change) {
        if let Some(model) = change.model {
            self.input.images = self
                .input
                .images_set
                .unwrap_or_else(|| crate::model_options::supports_images(&model));
            if self.config.model != model {
                self.new_model();
            }
            self.config.model = model;
        }
        if let Some(mode) = change.mode {
            self.permissions.set_mode(mode);
        }
        if let Some(effort) = change.effort {
            self.input.effort = Some(effort);
        }
    }

    fn deliver_steers(&mut self, turn: u32) {
        for pending in self.mailbox.take_steers() {
            let message = self.accept(&pending.id, &pending.text, &pending.source, pending.outbox);
            self.history.push(message, Some(pending.id), turn);
        }
    }

    fn turn_loop(
        &mut self,
        prompt: &str,
        origin: Origin,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Outcome {
        self.apply_changes();
        self.turn += 1;
        self.permissions.start_message();
        let turn = self.turn;
        let id = origin.id.unwrap_or_else(|| format!("u{turn}"));
        let source = origin.source.unwrap_or_else(|| self.config.source.clone());
        let mut message = self.accept(&id, prompt, &source, origin.outbox);
        self.log(Line::TurnStart {
            turn,
            model: self.config.model.clone(),
        });
        if !self.told_context && !self.config.context.is_empty() {
            message.content = format!("{}\n\n{}", self.config.context, message.content);
        }
        self.told_context = true;
        self.history.push(message, Some(id), turn);
        let mut out = Outcome {
            stop: Stop::Done,
            text: String::new(),
            steps: 0,
            usage: Usage::default(),
            denied: 0,
            denials: Vec::new(),
            tools_off: self.tools_off,
            error: None,
            context: ContextUsage::default(),
        };
        let mut doom = DoomLoop::default();
        let mut gated = 0;
        let mut outage = network::Outage::default();
        let mut slips = slips::Slips::default();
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
            if self.budget_reached(&out.usage) {
                out.stop = Stop::Budget;
                break;
            }
            self.apply_changes();
            self.deliver_steers(turn);
            let mut request = self.prepare_request(&mut out, cancel, on);
            let going_on = outage.ask_to_go_on(&mut request.messages);
            slips.nudge(&mut request.messages);
            if cancel.load(Ordering::SeqCst) {
                out.stop = Stop::Interrupted;
                break;
            }
            if self.budget_reached(&out.usage) {
                out.stop = Stop::Budget;
                break;
            }
            out.steps += 1;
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
            let whole = result.and_then(|c| self.whole_answer(c, turn, &mut out, on));
            let completion = match whole {
                Ok(c) => {
                    self.reached = true;
                    if going_on {
                        self.keep_go_on(turn, &mut outage);
                    }
                    outage.over();
                    if let Some(usage) = &c.usage {
                        self.history
                            .observe(compact::estimate(&request), usage.input);
                        self.warn_ollama(usage.input, cancel, on);
                    }
                    c
                }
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
                Err(ProviderError::TooLong { limit, message }) => {
                    if self.make_room(&mut slips, limit, on) {
                        out.steps -= 1;
                        continue;
                    }
                    out.stop = Stop::Error;
                    out.error = Some(self.masker.mask(&slips.too_long(message)));
                    break;
                }
                Err(ProviderError::Cancelled) => {
                    self.keep_shown(turn, out.steps, &shown, going_on, &mut outage);
                    out.stop = Stop::Interrupted;
                    break;
                }
                Err(e) => {
                    self.keep_shown(turn, out.steps, &shown, going_on, &mut outage);
                    if self.wait_for_network(&mut outage, &e, cancel, on) {
                        if shown.is_empty() {
                            out.steps -= 1;
                        }
                        continue;
                    }
                    out.stop = Stop::Error;
                    out.error = Some(self.masker.mask(&e.to_string()));
                    break;
                }
            };
            if !going_on {
                match self.empty_answer(&mut slips, &completion, turn, &mut out, on) {
                    slips::Empty::No => {}
                    slips::Empty::Again => continue,
                    slips::Empty::GivenUp => break,
                }
            }
            let no_end = completion.finish == CUT
                && completion.tool_calls.is_empty()
                && !self.input.isolated;
            let ended = self.step(turn, &mut out, completion, cancel, &mut doom, on);
            out.text.insert_str(0, &outage.take_kept());
            if no_end {
                self.say_no_end(on);
            }
            if ended {
                if out.stop == Stop::Done && self.gate_again(turn, &mut gated, cancel, on) {
                    continue;
                }
                break;
            }
        }
        let kept = outage.take_kept();
        if !kept.is_empty() {
            out.text = kept;
        }
        self.log(Line::TurnEnd {
            turn,
            reason: out.stop.name().into(),
            error: out.error.clone(),
        });
        out.context = self.context_usage(&self.request());
        out
    }

    fn keep_shown(
        &mut self,
        turn: u32,
        step: u32,
        shown: &str,
        going_on: bool,
        outage: &mut network::Outage,
    ) {
        if shown.is_empty() {
            return;
        }
        if going_on {
            self.keep_go_on(turn, outage);
        }
        outage.cut_mid_answer(shown);
        let id = format!("a{turn}-{step}");
        self.log(Line::Assistant {
            id: id.clone(),
            turn,
            blocks: text_blocks(shown),
            interrupted: Some(true),
        });
        self.history
            .push(Message::new(Role::Assistant, shown), Some(id), turn);
    }

    fn budget_reached(&self, usage: &Usage) -> bool {
        self.config
            .max_budget_tokens
            .is_some_and(|budget| usage.input.saturating_add(usage.output) >= budget)
    }

    fn count_usage(
        &mut self,
        turn: u32,
        usage: &Usage,
        out: &mut Outcome,
        on: &mut dyn FnMut(Event),
    ) {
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
        let id = format!("a{turn}-{}", out.steps);
        self.log(Line::Assistant {
            id: id.clone(),
            turn,
            blocks,
            interrupted: None,
        });
        if let Some(usage) = &completion.usage {
            self.count_usage(turn, usage, out, on);
        }
        let mut message = Message::new(Role::Assistant, &text);
        message.tool_calls = completion.tool_calls.clone();
        self.history.push(message, Some(id), turn);
        out.text = text;
        if completion.tool_calls.is_empty() {
            if self.input.isolated && !matches!(completion.finish.as_str(), "stop" | "end_turn") {
                out.stop = Stop::Error;
                out.error = Some(UNFINISHED.to_string());
                return true;
            }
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
                None => {
                    self.apply_changes();
                    self.run_tool(call, cut, cancel, on)
                }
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
            if ran.denial.is_none() && !ran.bad {
                self.permissions.observe_from(&call.name, &masked);
                self.tell_saturated(on);
            }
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
            let id = format!("r{}", self.spills);
            let mut blocks = text_blocks(&content);
            blocks.extend(ran.picture.as_ref().and_then(|p| self.saved_picture(p)));
            self.log(Line::ToolResult {
                call: call.id.clone(),
                id: Some(id.clone()),
                content: blocks,
                error: ran.error,
                ms: ran.ms,
                cut,
                spill: spill.clone(),
                read: ran.read,
            });
            let mut message = Message::tool_result(&call.id, &content);
            message.images.extend(ran.picture);
            self.history
                .push_tool(message, Some(id), turn, spill, cut.unwrap_or(false));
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

    fn tool_context(&self, cancel: &Arc<AtomicBool>) -> ToolContext {
        let mut ctx = ToolContext::new(self.cwd.clone(), cancel.clone());
        ctx.files = self.files.clone();
        ctx.todos = self.todos.clone();
        ctx.prompter = self.permissions.prompter();
        ctx.session = self.id.clone();
        ctx.images = self.input.images;
        ctx.skill_roots = self.input.skill_roots.clone();
        ctx.set_sandbox(&self.sandbox, self.permissions.mode(), self.spill_dir());
        ctx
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
        self.permissions.note_call(&call.id);
        on(Event::ToolUse {
            id: &call.id,
            name: &call.name,
            input: &shown,
        });
        if cut && !call.is_complete() {
            return Ran::bad(CUT_CALL.to_string());
        }
        if self.tools_off {
            return Ran::bad(NO_TOOLS.to_string());
        }
        let Some(tool) = self.registry.get(&call.name).filter(|_| {
            self.input
                .profile
                .allows(self.registry, &call.name, self.input.skills)
        }) else {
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
        if tool.class() == crate::tools::Class::WebFetch {
            return self.run_webfetch(&*tool, call, input, cancel);
        }
        let mut ctx = self.tool_context(cancel);
        let access = match ctx.prepare(tool.class(), &spec.name, &input) {
            Ok(access) => access,
            Err(error) => return Ran::failed(error),
        };
        let name = spec.name;
        let detail = self
            .masker
            .mask(&ctx.detail(&access, &*tool, &name, &input));
        let request = Request {
            class: tool.class(),
            tool: &name,
            detail: &detail,
            grant: ctx.grant(&*tool, &name, &input),
        };
        self.prepare_review();
        let spent = self.permissions.reviewer_spent();
        let call_id = call.id.clone();
        let masker = self.masker.clone();
        let model = self.permissions.reviewer_model();
        let (writer, failed) = (&self.writer, &mut self.transcript_failed);
        let mut note = |state: &str, by: &str, reason: Option<&str>| {
            if let Some(w) = writer.as_ref() {
                let line = Line::Permission {
                    call: call_id.clone(),
                    tool: name.clone(),
                    state: state.to_string(),
                    by: by.to_string(),
                    reason: reason.map(|r| masker.mask(r)),
                    model: (by == crate::auto_review::BY)
                        .then(|| model.clone())
                        .flatten(),
                    detail: (by == crate::auto_review::BY)
                        .then(|| crate::auto_review::call_detail(&detail)),
                };
                if w.append(now_ms(), line).is_err() {
                    *failed = true;
                }
            }
            if let ("waiting", crate::ask_card::BY_CARD, Some(id)) = (state, by, reason) {
                on(Event::Note {
                    kind: crate::ask_card::CARD_NOTE,
                    text: id,
                });
            }
        };
        let verdict = self
            .permissions
            .decide_access(&request, &access, &input, &masker, &mut note);
        self.note_spent(spent);
        if let Verdict::Refused(reason) = verdict {
            return Ran {
                content: reason.clone(),
                picture: None,
                error: true,
                ms: 0,
                denial: Some(reason),
                bad: false,
                read: None,
            };
        }
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Ran::failed(CANCELLED_BEFORE_RUN.to_string());
        }
        let started = Instant::now();
        let result = tool.run(&input, &ctx);
        if tool.class() == crate::tools::Class::Edit && !result.is_error {
            if let Some(file) = &ctx.file_access {
                self.permissions.wrote(&file.path);
            }
        }
        if tool.class() == crate::tools::Class::Shell {
            if let Some(command) = crate::tools::text_of(&input, "command") {
                self.permissions.wrote_by(command);
            }
        }
        Ran {
            content: result.content,
            picture: result.picture,
            error: result.is_error,
            ms: started.elapsed().as_millis() as u64,
            denial: None,
            bad: false,
            read: result.read,
        }
    }
}
