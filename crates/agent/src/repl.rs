use crate::model_options::Effort;
use crate::permission::Mode;
use crate::run::{Event, Outcome, Session, Stop, NOTHING_EARLIER};
use crate::store::shorten;
use crate::tools::Registry;
use std::cell::RefCell;
use std::io::{BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(40);
const HELP: &str = "/help   this list\n/todos  the plan the model is following\n/compact [focus]  summarize earlier messages\n/model [name]  show or change the model\n/mode [name]  show or change the mode\n/effort [level]  show or change the effort\n/exit   leave (Ctrl-C twice does too)\n!command  runs a shell command here\n@path  attaches a file to your message\nCtrl-C  stops the turn that is running";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Retune {
    ShowModel,
    Model(String),
    ShowMode,
    Mode(Mode),
    ShowEffort,
    Effort(Effort),
}

pub(crate) fn parse_retune(text: &str) -> Option<Result<Retune, String>> {
    let mut words = text.split_whitespace();
    let command = words.next()?;
    let rest = words.collect::<Vec<_>>().join(" ");
    let value = (!rest.is_empty()).then_some(rest);
    Some(match (command, value) {
        ("/model", None) => Ok(Retune::ShowModel),
        ("/model", Some(name)) => Ok(Retune::Model(name)),
        ("/mode", None) => Ok(Retune::ShowMode),
        ("/mode", Some(name)) => Mode::parse(&name)
            .map(Retune::Mode)
            .map_err(|_| "Modes are plan, ask, edits, full and auto.".to_string()),
        ("/effort", None) => Ok(Retune::ShowEffort),
        ("/effort", Some(level)) => Effort::parse(&level)
            .map(Retune::Effort)
            .map_err(|_| "Efforts are low, medium, high and off.".to_string()),
        _ => return None,
    })
}

fn retune(session: &mut Session, retune: Retune, cancel: &Arc<AtomicBool>) -> String {
    let mailbox = session.mailbox();
    let said = match retune {
        Retune::ShowModel => {
            let models = session.load_models(cancel);
            let mut text = format!("Model: {}.", session.model());
            if !models.is_empty() {
                text.push_str(&format!("\nThe endpoint has: {}.", models.join(", ")));
            }
            return text;
        }
        Retune::Model(name) => {
            session.load_models(cancel);
            mailbox.set_model(&name).map(|()| format!("Model: {name}."))
        }
        Retune::ShowMode => return format!("Mode: {}.", session.mode().name()),
        Retune::Mode(mode) => mailbox
            .set_mode(mode, true)
            .map(|()| format!("Mode: {}.", mode.name())),
        Retune::ShowEffort => {
            return match session.effort() {
                Some(effort) => format!("Effort: {}.", effort.name()),
                None => "Effort: the model's own.".to_string(),
            }
        }
        Retune::Effort(effort) => {
            mailbox.set_effort(effort);
            Ok(format!("Effort: {}.", effort.name()))
        }
    };
    session.apply_pending();
    said.unwrap_or_else(|error| error)
}

pub trait Remote {
    fn pump(&self, session: &mut Session, echo: &dyn Fn(Event<'_>)) -> bool;
    fn begin_turn(&self) -> Option<Arc<AtomicBool>>;
    fn begin_compaction(&self) -> Option<Arc<AtomicBool>>;
    fn end_compaction(
        &self,
        session: &mut Session,
        compacted: bool,
        stopped: bool,
        echo: &dyn Fn(Event<'_>),
    );
    fn queue(&self, session: &mut Session, text: &str) -> bool;
    fn retuned(&self, session: &mut Session);
    fn show(&self, event: Event<'_>);
    fn end_turn(&self, session: &mut Session, outcome: &Outcome, echo: &dyn Fn(Event<'_>));
}

pub type Input = Box<dyn BufRead + Send>;
pub type Output = Box<dyn Write + Send>;

pub enum Next {
    Line(String),
    Eof,
    Interrupt,
}

pub struct Lines {
    rx: Arc<Mutex<Receiver<String>>>,
    cancel: Arc<AtomicBool>,
    abort: Arc<AtomicBool>,
    halt: Arc<AtomicBool>,
    buf: Vec<u8>,
    pos: usize,
    interactive: bool,
}

impl Lines {
    pub fn spawn(mut input: Input, cancel: Arc<AtomicBool>) -> Lines {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || loop {
            let mut text = String::new();
            match input.read_line(&mut text) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    let line = text.trim_end_matches(['\n', '\r']).to_string();
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            }
        });
        Lines {
            rx: Arc::new(Mutex::new(rx)),
            cancel,
            abort: Arc::new(AtomicBool::new(false)),
            halt: Arc::new(AtomicBool::new(false)),
            buf: Vec::new(),
            pos: 0,
            interactive: false,
        }
    }

    pub fn hush(&self) -> Box<dyn Fn(bool) + Send + Sync> {
        let abort = self.abort.clone();
        Box::new(move |on| abort.store(on, Ordering::SeqCst))
    }

    pub fn halt(&self) -> Arc<AtomicBool> {
        self.halt.clone()
    }

    pub fn interactive(mut self, on: bool) -> Lines {
        self.interactive = on;
        self
    }

    pub fn share(&self) -> Lines {
        Lines {
            rx: self.rx.clone(),
            cancel: self.cancel.clone(),
            abort: self.abort.clone(),
            halt: self.halt.clone(),
            buf: Vec::new(),
            pos: 0,
            interactive: self.interactive,
        }
    }

    pub fn drain_typeahead(&self) {
        if !self.interactive {
            return;
        }
        if let Ok(rx) = self.rx.lock() {
            while rx.try_recv().is_ok() {}
        }
    }

    pub fn drainer(&self) -> Box<dyn Fn() + Send> {
        let shared = self.share();
        Box::new(move || shared.drain_typeahead())
    }

    pub fn read_next(&mut self) -> Next {
        self.read_next_while(&mut || {})
    }

    pub fn read_next_while(&mut self, idle: &mut dyn FnMut()) -> Next {
        loop {
            if self.cancel.swap(false, Ordering::SeqCst) {
                return Next::Interrupt;
            }
            let Ok(rx) = self.rx.lock() else {
                return Next::Eof;
            };
            match rx.recv_timeout(TICK) {
                Ok(line) => return Next::Line(line),
                Err(RecvTimeoutError::Timeout) => {
                    drop(rx);
                    idle();
                }
                Err(RecvTimeoutError::Disconnected) => return Next::Eof,
            }
        }
    }
}

impl Read for Lines {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let available = self.fill_buf()?;
        let n = available.len().min(out.len());
        out[..n].copy_from_slice(&available[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Lines {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            loop {
                let stopped = [&self.cancel, &self.abort, &self.halt];
                if stopped.iter().any(|flag| flag.load(Ordering::SeqCst)) {
                    break;
                }
                let Ok(rx) = self.rx.lock() else {
                    break;
                };
                match rx.recv_timeout(TICK) {
                    Ok(line) => {
                        self.buf.extend_from_slice(line.as_bytes());
                        self.buf.push(b'\n');
                        break;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        }
        Ok(&self.buf[self.pos..])
    }

    fn consume(&mut self, amount: usize) {
        self.pos = (self.pos + amount).min(self.buf.len());
    }
}

#[derive(Clone)]
pub struct Out(Arc<Mutex<Output>>);

impl Out {
    pub fn new(output: Output) -> Out {
        Out(Arc::new(Mutex::new(output)))
    }
}

impl Write for Out {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        match self.0.lock() {
            Ok(mut w) => w.write(data),
            Err(_) => Ok(data.len()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.0.lock() {
            Ok(mut w) => w.flush(),
            Err(_) => Ok(()),
        }
    }
}

struct Screen {
    out: Out,
    at_start: bool,
}

impl Screen {
    fn say(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
        self.at_start = text.ends_with('\n');
    }

    fn line(&mut self, text: &str) {
        self.fresh();
        self.say(&format!("{text}\n"));
    }

    fn fresh(&mut self) {
        if !self.at_start {
            self.say("\n");
        }
    }
}

pub fn run(
    session: &mut Session,
    registry: &Registry,
    lines: &mut Lines,
    out: Out,
    cancel: &Arc<AtomicBool>,
    remote: Option<&dyn Remote>,
) -> i32 {
    let echoing = RefCell::new(Screen {
        out: out.clone(),
        at_start: true,
    });
    let prompting = std::cell::Cell::new(false);
    let echo = |event: Event<'_>| {
        let mut echoing = echoing.borrow_mut();
        if prompting.replace(false) {
            echoing.say("\n");
        }
        render(&mut echoing, registry, event)
    };
    let mut screen = Screen {
        out,
        at_start: true,
    };
    screen.line("Notchling Agent. /help lists the commands, /exit leaves.");
    let mut armed = false;
    loop {
        screen.say("> ");
        prompting.set(true);
        let next = match remote {
            Some(remote) => lines.read_next_while(&mut || {
                if remote.pump(session, &echo) && !prompting.get() {
                    echoing.borrow_mut().fresh();
                    screen.say("> ");
                    prompting.set(true);
                }
            }),
            None => lines.read_next(),
        };
        prompting.set(false);
        match next {
            Next::Eof => {
                screen.line("");
                break;
            }
            Next::Interrupt => {
                if armed {
                    screen.line("");
                    break;
                }
                armed = true;
                screen.line("\nPress Ctrl-C again to leave.");
            }
            Next::Line(text) => {
                armed = false;
                let text = text.trim();
                screen.at_start = true;
                match text {
                    "" => {}
                    "/exit" | "/quit" => break,
                    "/help" => screen.line(HELP),
                    "/todos" => {
                        let todos = session.todos();
                        if todos.is_empty() {
                            screen.line("No todos.");
                        }
                        for todo in todos {
                            screen.line(&format!("[{}] {}", todo.status, todo.content));
                        }
                    }
                    command if parse_retune(command).is_some() => {
                        if let Some(parsed) = parse_retune(command) {
                            let said = match parsed {
                                Ok(parsed) => {
                                    let said = retune(session, parsed, cancel);
                                    cancel.store(false, Ordering::SeqCst);
                                    if let Some(remote) = remote {
                                        remote.retuned(session);
                                    }
                                    said
                                }
                                Err(error) => error,
                            };
                            screen.line(&said);
                        }
                    }
                    command if command.split_whitespace().next() == Some("/compact") => {
                        let focus = command["/compact".len()..].trim();
                        let begun = remote.map(|remote| (remote, remote.begin_compaction()));
                        if let Some((_, None)) = begun {
                            screen.line("Chat is working: use /compact once it ends.");
                            continue;
                        }
                        let tied = begun.and_then(|(remote, stop)| Some((remote, stop?)));
                        let stop = tied.as_ref().map_or(cancel, |(_, stop)| stop);
                        let result = session.compact_requested(focus, stop, &mut |event| {
                            if let Event::Note { text, .. } = event {
                                screen.line(text);
                            }
                            if let Some((remote, _)) = &tied {
                                remote.show(event);
                            }
                        });
                        let stopped = stop.load(Ordering::SeqCst);
                        cancel.store(false, Ordering::SeqCst);
                        match &result {
                            Ok(true) => screen.line("Conversation compacted."),
                            Ok(false) => screen.line(NOTHING_EARLIER),
                            Err(error) => screen.line(error),
                        }
                        if let Some((remote, _)) = tied {
                            let compacted = matches!(result, Ok(true));
                            remote.end_compaction(session, compacted, stopped, &echo);
                        }
                    }
                    shell if shell.starts_with('!') => {
                        lines.drain_typeahead();
                        let ran = session.run_shell(&shell[1..], cancel);
                        cancel.store(false, Ordering::SeqCst);
                        screen.line(&ran.text);
                    }
                    other if other.starts_with('/') => {
                        screen.line("That isn't a command here. /help lists them.");
                    }
                    prompt => match remote.map(|remote| (remote, remote.begin_turn())) {
                        Some((remote, None)) => {
                            screen.line(match remote.queue(session, prompt) {
                                true => "Queued: it runs after the turn from Chat.",
                                false => "The session is closing.",
                            });
                        }
                        begun => {
                            lines.drain_typeahead();
                            let stop = begun.and_then(|(_, flag)| flag);
                            turn(
                                session,
                                registry,
                                prompt,
                                (stop.as_ref().unwrap_or(cancel), cancel),
                                &mut screen,
                                lines.interactive,
                                remote.map(|remote| (remote, &echo as &dyn Fn(Event<'_>))),
                            )
                        }
                    },
                }
            }
        }
    }
    0
}

type Tied<'a> = (&'a dyn Remote, &'a dyn Fn(Event<'_>));

fn turn(
    session: &mut Session,
    registry: &Registry,
    prompt: &str,
    (stop, cancel): (&Arc<AtomicBool>, &Arc<AtomicBool>),
    screen: &mut Screen,
    interactive: bool,
    remote: Option<Tied<'_>>,
) {
    let tracked = remote.is_some();
    let outcome = session.run(prompt, stop, &mut |event| {
        if let (true, Some((remote, _))) = (tracked, remote) {
            remote.show(event);
        }
        render(screen, registry, event)
    });
    cancel.store(false, Ordering::SeqCst);
    finish(screen, &outcome, interactive);
    if let (true, Some((remote, echo))) = (tracked, remote) {
        remote.end_turn(session, &outcome, echo);
    }
}

fn render(screen: &mut Screen, registry: &Registry, event: Event<'_>) {
    match event {
        Event::Text(t) => screen.say(t),
        Event::ToolUse { name, input, .. } => {
            let detail = registry
                .get(name)
                .map(|t| t.detail(input))
                .unwrap_or_default();
            let detail = shorten(detail.lines().next().unwrap_or(""), 100);
            screen.line(format!("[{name}] {detail}").trim_end());
        }
        Event::ToolResult {
            error: true,
            content,
            ..
        } => {
            let first = content.lines().next().unwrap_or("");
            screen.line(&format!("  failed: {}", shorten(first, 120)));
        }
        Event::Note { text, .. } => screen.line(text),
        _ => {}
    }
}

fn finish(screen: &mut Screen, outcome: &Outcome, interactive: bool) {
    match outcome.stop {
        Stop::Done => {}
        Stop::Interrupted => screen.line("Interrupted."),
        Stop::MaxSteps => screen.line("Stopped: the step limit came."),
        Stop::Budget => screen.line("Stopped: the token budget came."),
        Stop::Loop => screen.line("Stopped: the same call came three times."),
        Stop::Error => {}
    }
    if let Some(e) = &outcome.error {
        screen.line(&format!("Error: {e}"));
    }
    screen.line(&format!(
        "({} in, {} out tokens)",
        outcome.usage.input, outcome.usage.output
    ));
    if interactive {
        screen.line(&format!("\x1b[2m{}\x1b[0m", outcome.context.label()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retune_commands_parse() {
        assert_eq!(parse_retune("/model"), Some(Ok(Retune::ShowModel)));
        assert_eq!(
            parse_retune("/model  qwen3 8b"),
            Some(Ok(Retune::Model("qwen3 8b".into())))
        );
        assert_eq!(parse_retune("/mode"), Some(Ok(Retune::ShowMode)));
        assert_eq!(
            parse_retune("/mode plan"),
            Some(Ok(Retune::Mode(Mode::Plan)))
        );
        assert_eq!(
            parse_retune("/mode FULL"),
            Some(Ok(Retune::Mode(Mode::Full)))
        );
        assert!(matches!(parse_retune("/mode loud"), Some(Err(_))));
        assert_eq!(parse_retune("/effort"), Some(Ok(Retune::ShowEffort)));
        assert_eq!(
            parse_retune("/effort high"),
            Some(Ok(Retune::Effort(Effort::High)))
        );
        assert!(matches!(parse_retune("/effort max"), Some(Err(_))));
        assert_eq!(parse_retune("/modes"), None);
        assert_eq!(parse_retune("hello /model"), None);
        assert_eq!(parse_retune(""), None);
    }
}
