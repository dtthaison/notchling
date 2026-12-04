use crate::display::plain;
use crate::rules::{self, Decision, Rules};
use crate::secrets::Masker;
use crate::tools::{Class, ONCE};
use serde_json::Value;
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

pub const NOT_YET: &str = "That mode isn't built yet: use ask or plan.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Plan,
    Ask,
}

impl Mode {
    pub fn parse(text: &str) -> Result<Mode, String> {
        match text.trim().to_lowercase().as_str() {
            "ask" => Ok(Mode::Ask),
            "plan" => Ok(Mode::Plan),
            "edits" | "full" => Err(NOT_YET.to_string()),
            _ => Err("--mode takes ask or plan".to_string()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Plan => "plan",
            Mode::Ask => "ask",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Session,
    Always,
    No,
}

pub trait Prompter: Send + Sync {
    fn confirm(&self, tool: &str, detail: &str) -> Answer;

    fn confirm_with_always(&self, tool: &str, detail: &str, _always: bool) -> Answer {
        self.confirm(tool, detail)
    }

    fn ask(&self, question: &str, options: &[String]) -> Option<String>;
}

struct Terminal {
    input: Box<dyn BufRead + Send>,
    output: Box<dyn Write + Send>,
    drain: Option<Box<dyn Fn() + Send>>,
}

pub struct TerminalPrompter {
    inner: Mutex<Terminal>,
}

impl TerminalPrompter {
    pub fn new(input: Box<dyn BufRead + Send>, output: Box<dyn Write + Send>) -> TerminalPrompter {
        TerminalPrompter {
            inner: Mutex::new(Terminal {
                input,
                output,
                drain: None,
            }),
        }
    }

    pub fn with_drain(self, drain: Box<dyn Fn() + Send>) -> TerminalPrompter {
        if let Ok(mut t) = self.inner.lock() {
            t.drain = Some(drain);
        }
        self
    }
}

impl Terminal {
    fn drop_typeahead(&self) {
        if let Some(drain) = &self.drain {
            drain();
        }
    }

    fn line(&mut self) -> Option<String> {
        let mut text = String::new();
        match self.input.read_line(&mut text) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(text.trim().to_string()),
        }
    }
}

impl Prompter for TerminalPrompter {
    fn confirm(&self, tool: &str, detail: &str) -> Answer {
        self.confirm_with_always(tool, detail, false)
    }

    fn confirm_with_always(&self, tool: &str, detail: &str, always: bool) -> Answer {
        let Ok(mut t) = self.inner.lock() else {
            return Answer::No;
        };
        t.drop_typeahead();
        for _ in 0..3 {
            let _ = write!(
                t.output,
                "Allow {}: {}? [y]es [s]ession {}[n]o ",
                plain(tool),
                plain(detail),
                if always { "[a]lways " } else { "" },
            );
            let _ = t.output.flush();
            let Some(line) = t.line() else {
                return Answer::No;
            };
            match line.to_lowercase().as_str() {
                "y" | "yes" => return Answer::Yes,
                "s" | "session" => return Answer::Session,
                "a" | "always" if always => return Answer::Always,
                "n" | "no" | "" => return Answer::No,
                _ => {
                    let choices = if always { "y, s, a or n" } else { "y, s or n" };
                    let _ = writeln!(t.output, "Answer {choices}.");
                }
            }
        }
        Answer::No
    }

    fn ask(&self, question: &str, options: &[String]) -> Option<String> {
        let mut t = self.inner.lock().ok()?;
        t.drop_typeahead();
        let _ = writeln!(t.output, "{}", plain(question));
        for (i, option) in options.iter().enumerate() {
            let _ = writeln!(t.output, "  {}. {}", i + 1, plain(option));
        }
        let _ = write!(t.output, "> ");
        let _ = t.output.flush();
        let line = t.line().filter(|l| !l.is_empty())?;
        match line.parse::<usize>() {
            Ok(n) if n >= 1 && n <= options.len() => Some(options[n - 1].clone()),
            _ => Some(line),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Run,
    Refused(String),
}

pub struct Request<'a> {
    pub class: Class,
    pub tool: &'a str,
    pub detail: &'a str,
    pub grant: String,
}

pub struct Permissions {
    mode: Mode,
    prompter: Option<Arc<dyn Prompter>>,
    granted: HashSet<String>,
    rules: Option<Rules>,
}

impl Permissions {
    pub fn new(mode: Mode, prompter: Option<Arc<dyn Prompter>>) -> Permissions {
        Permissions {
            mode,
            prompter,
            granted: HashSet::new(),
            rules: None,
        }
    }

    pub fn headless(mode: Mode) -> Permissions {
        Permissions::new(mode, None)
    }

    pub(crate) fn with_rules(mut self, rules: Rules) -> Permissions {
        self.rules = Some(rules);
        self
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn is_headless(&self) -> bool {
        self.prompter.is_none()
    }

    pub fn prompter(&self) -> Option<Arc<dyn Prompter>> {
        self.prompter.clone()
    }

    pub fn decide(
        &mut self,
        req: &Request,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Verdict {
        self.decide_with_input(req, &Value::Null, false, &Masker::none(), note)
    }

    pub(crate) fn decide_with_input(
        &mut self,
        req: &Request,
        input: &Value,
        sandboxed: bool,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Verdict {
        let mut always = None;
        if let Some(rules) = &self.rules {
            let check = rules.check(req.tool, input, sandboxed, masker);
            if let Some(verdict) = check.verdict(note) {
                return verdict;
            }
            if check.decision == Decision::Ask {
                return self.gated(req, note, true, None);
            }
            always = check.always;
        }
        match req.class {
            Class::Read | Class::Free => Verdict::Run,
            Class::Edit | Class::Shell | Class::Question => self.gated(req, note, false, always),
        }
    }

    fn gated(
        &mut self,
        req: &Request,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
        force: bool,
        always: Option<String>,
    ) -> Verdict {
        if self.mode == Mode::Plan
            && req.class != Class::Question
            && (!force || matches!(req.class, Class::Edit | Class::Shell))
        {
            let reason = format!(
                "Plan mode: {} isn't allowed. Describe the change in text, or ask the user to leave plan mode.",
                req.tool
            );
            note("deny", "mode", Some(&reason));
            return Verdict::Refused(reason);
        }
        if !force && self.granted.contains(&req.grant) {
            note("allow", "rule", Some("allowed for this session"));
            return Verdict::Run;
        }
        let Some(prompter) = self.prompter.clone() else {
            let reason = format!(
                "{} needs the user's approval and this run has no one to ask (-p). Skipped; go on without it.",
                req.tool
            );
            note("deny", "mode", Some(&reason));
            return Verdict::Refused(reason);
        };
        if req.class == Class::Question && !force {
            return Verdict::Run;
        }
        note("waiting", "terminal", None);
        let mut shown = if force || req.grant.starts_with(ONCE) {
            format!("{} [s allows this once only]", req.detail)
        } else if let (Class::Edit, Some((_, dir))) = (req.class, req.grant.split_once(':')) {
            format!("{} [s allows any {} in {dir}]", req.detail, req.tool)
        } else {
            req.detail.to_string()
        };
        if let Some(rule) = always.as_ref().filter(|_| req.class == Class::Edit) {
            shown.push_str(&format!(" [a saves {rule} for this folder]"));
        }
        match prompter.confirm_with_always(req.tool, &shown, always.is_some()) {
            Answer::Yes => {
                note("allow", "terminal", None);
                Verdict::Run
            }
            Answer::Session => {
                if !force && !req.grant.starts_with(ONCE) {
                    self.granted.insert(req.grant.clone());
                }
                note("session", "terminal", None);
                Verdict::Run
            }
            Answer::Always => rules::remember_answer(self.rules.as_mut(), always, note),
            Answer::No => {
                let reason = "The user denied this.".to_string();
                note("deny", "terminal", Some(&reason));
                Verdict::Refused(reason)
            }
        }
    }
}
