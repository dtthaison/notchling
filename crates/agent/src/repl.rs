use crate::run::{Event, Session, Stop};
use crate::store::shorten;
use crate::tools::Registry;
use std::io::{BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(40);
const HELP: &str = "/help   this list\n/todos  the plan the model is following\n/compact [focus]  summarize earlier messages\n/exit   leave (Ctrl-C twice does too)\n!command  runs a shell command here\n@path  attaches a file to your message\nCtrl-C  stops the turn that is running";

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
            buf: Vec::new(),
            pos: 0,
            interactive: false,
        }
    }

    pub fn interactive(mut self, on: bool) -> Lines {
        self.interactive = on;
        self
    }

    pub fn share(&self) -> Lines {
        Lines {
            rx: self.rx.clone(),
            cancel: self.cancel.clone(),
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
        loop {
            if self.cancel.swap(false, Ordering::SeqCst) {
                return Next::Interrupt;
            }
            let Ok(rx) = self.rx.lock() else {
                return Next::Eof;
            };
            match rx.recv_timeout(TICK) {
                Ok(line) => return Next::Line(line),
                Err(RecvTimeoutError::Timeout) => {}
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
                if self.cancel.load(Ordering::SeqCst) {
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
        if !self.at_start {
            self.say("\n");
        }
        self.say(&format!("{text}\n"));
    }
}

pub fn run(
    session: &mut Session,
    registry: &Registry,
    lines: &mut Lines,
    out: Out,
    cancel: &Arc<AtomicBool>,
) -> i32 {
    let mut screen = Screen {
        out,
        at_start: true,
    };
    screen.line("Notchling Agent. /help lists the commands, /exit leaves.");
    let mut armed = false;
    loop {
        screen.say("> ");
        match lines.read_next() {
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
                    command if command.split_whitespace().next() == Some("/compact") => {
                        let focus = command["/compact".len()..].trim();
                        let result = session.compact_requested(focus, cancel, &mut |event| {
                            if let Event::Note { text, .. } = event {
                                screen.line(text);
                            }
                        });
                        cancel.store(false, Ordering::SeqCst);
                        match result {
                            Ok(true) => screen.line("Conversation compacted."),
                            Ok(false) => screen.line("There's no earlier conversation to compact."),
                            Err(error) => screen.line(&error),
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
                    prompt => {
                        lines.drain_typeahead();
                        turn(
                            session,
                            registry,
                            prompt,
                            cancel,
                            &mut screen,
                            lines.interactive,
                        )
                    }
                }
            }
        }
    }
    0
}

fn turn(
    session: &mut Session,
    registry: &Registry,
    prompt: &str,
    cancel: &Arc<AtomicBool>,
    screen: &mut Screen,
    interactive: bool,
) {
    let outcome = session.run(prompt, cancel, &mut |event| match event {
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
    });
    cancel.store(false, Ordering::SeqCst);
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
