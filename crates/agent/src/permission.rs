use crate::ask_card::{self, CardAsk, Why};
use crate::auto_hard_ask::user_decides;
use crate::auto_review::{
    Auto, Call, First, ReviewLog, Reviewer, Tally, BUSY, BY, CHANGED_SINCE, NETWORK_FIRST,
    OFFLINE_FIRST, SANDBOXED_FIRST,
};
use crate::display::plain;
use crate::rules::{self, Decision, Doubt, Rules};
use crate::sandbox_paths::DENIED_PATH;
use crate::sandbox_permissions::{prompt_grant, Access, Gate};
use crate::sandbox_rules::RULE_REFUSED;
use crate::secrets::Masker;
use crate::shell_confined::Place;
use crate::tools::bash::{network_mark, wants_network};
use crate::tools::{flag_of, text_of, Class, ONCE};
use serde_json::Value;
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Plan,
    Ask,
    Edits,
    Full,
    Auto,
}

impl Mode {
    pub fn parse(text: &str) -> Result<Mode, String> {
        match text.trim().to_lowercase().as_str() {
            "ask" => Ok(Mode::Ask),
            "plan" => Ok(Mode::Plan),
            "edits" => Ok(Mode::Edits),
            "full" => Ok(Mode::Full),
            "auto" => auto_supported(cfg!(windows)).map(|()| Mode::Auto),
            _ => Err("--mode takes plan, ask, edits, full or auto".to_string()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Plan => "plan",
            Mode::Ask => "ask",
            Mode::Edits => "edits",
            Mode::Full => "full",
            Mode::Auto => "auto",
        }
    }

    pub fn bounds(self) -> Mode {
        if self == Mode::Auto {
            Mode::Full
        } else {
            self
        }
    }
}

pub const AUTO_NOT_ON_WINDOWS: &str =
    "Auto mode isn't available on Windows yet. Use ask, edits or full.";

pub fn auto_supported(windows: bool) -> Result<(), String> {
    if windows {
        Err(AUTO_NOT_ON_WINDOWS.to_string())
    } else {
        Ok(())
    }
}

struct Found {
    gate: Gate,
    forced: bool,
    named: bool,
    rule_allows: bool,
    always: Option<String>,
    holds: Option<String>,
    path_denies: Vec<String>,
}

const UNANSWERED: &str = "Nobody answered in time, so this wasn't run.";
const NOT_AT_ONCE: &str = "Don't repeat this call right away; say in your reply what you need.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Session,
    Always,
    No,
    Unanswered,
}

pub struct Asking<'a> {
    pub tool: &'a str,
    pub detail: &'a str,
    pub shown: &'a str,
    pub told: Option<&'a str>,
    pub class: Class,
    pub input: &'a Value,
    pub session: bool,
    pub always: bool,
}

pub trait Prompter: Send + Sync {
    fn confirm(&self, tool: &str, detail: &str) -> Answer;

    fn at_call(&self, _call: &str) {}

    fn confirm_call(&self, asking: &Asking) -> Answer {
        self.confirm_with_always(asking.tool, asking.shown, asking.always)
    }

    fn confirm_with_always(&self, tool: &str, detail: &str, _always: bool) -> Answer {
        self.confirm(tool, detail)
    }

    fn ask(&self, question: &str, options: &[String]) -> Option<String>;

    fn turn_gate(
        &self,
        _end: &notchling_engine::checks::turn_gate::TurnEnd,
    ) -> Option<notchling_engine::checks::turn_gate::TurnVerdict> {
        None
    }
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Standard,
    Rule,
}

impl Approval {
    pub(crate) fn from_decision(state: &str, by: &str, reason: Option<&str>) -> Self {
        match (state, by, reason) {
            ("allow", "rule", None) | ("allow", "terminal", Some("saved a folder rule")) => {
                Self::Rule
            }
            _ => Self::Standard,
        }
    }
}

fn plan_refusal(req: &Request, note: &mut dyn FnMut(&str, &str, Option<&str>)) -> Verdict {
    let reason = format!(
        "Plan mode: {} isn't allowed. Describe the change in text, or ask the user to leave plan mode.",
        req.tool
    );
    note("deny", "mode", Some(&reason));
    Verdict::Refused(reason)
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
    auto: Auto,
    card: Option<CardAsk>,
    folder: String,
    rule_refused: bool,
}

impl Permissions {
    pub fn new(mode: Mode, prompter: Option<Arc<dyn Prompter>>) -> Permissions {
        Permissions {
            mode,
            prompter,
            granted: HashSet::new(),
            rules: None,
            auto: Auto::default(),
            card: None,
            folder: String::new(),
            rule_refused: false,
        }
    }

    pub fn with_reviewer(mut self, reviewer: Arc<dyn Reviewer>) -> Permissions {
        self.auto.set_reviewer(reviewer);
        self
    }

    pub fn with_review_log(mut self, log: Arc<dyn ReviewLog>) -> Permissions {
        self.auto.set_log(log);
        self
    }

    pub fn with_review_log_opt(self, log: Option<Arc<dyn ReviewLog>>) -> Permissions {
        match log {
            Some(log) => self.with_review_log(log),
            None => self,
        }
    }

    pub fn reviewer_model(&self) -> Option<String> {
        self.auto.model()
    }

    pub fn review_tally(&self) -> Tally {
        self.auto.tally()
    }

    pub fn with_cards(mut self, card: CardAsk) -> Permissions {
        self.card = Some(card);
        self
    }

    #[cfg(test)]
    pub fn observe(&mut self, tool_output: &str) {
        self.observe_from("", tool_output);
    }

    pub(crate) fn observe_local(&mut self, text: &str) {
        self.auto.observe_local(text);
    }

    pub(crate) fn observe_from(&mut self, tool: &str, output: &str) {
        self.rule_refused |= tool == "Bash" && output.contains(RULE_REFUSED);
        self.auto.observe(tool, output);
    }

    pub(crate) fn start_message(&mut self) {
        self.auto.start_message();
    }

    pub(crate) fn keep_seen(&mut self, before: &mut Permissions) {
        self.rule_refused |= before.rule_refused;
        self.auto.keep(&mut before.auto);
    }

    pub(crate) fn wrote(&mut self, path: &std::path::Path) {
        self.auto.wrote(path);
    }

    pub(crate) fn fetched(&mut self, url: &str) {
        self.auto.fetched(url);
    }

    pub(crate) fn ran(&mut self, command: &str) {
        self.auto.ran(command);
    }

    pub(crate) fn tried(&mut self, command: &str) {
        self.auto.tried(command);
    }

    pub(crate) fn ran_sandboxed(&mut self, command: &str) {
        self.auto.ran_sandboxed(command);
    }

    fn already_ran(&self, req: &Request, input: &Value) -> Option<&'static str> {
        let wants_more = flag_of(input, "unsandboxed") || wants_network(input);
        let command = text_of(input, "command")?;
        let ran = req.class == Class::Shell && wants_more && self.auto.already_ran(command);
        ran.then(crate::words::already_ran)
    }

    pub(crate) fn try_sandbox(
        &mut self,
        req: &Request,
        input: &Value,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Option<Value> {
        if self.mode != Mode::Auto || self.rule_refused || !self.auto.offline() {
            return None;
        }
        let networked = wants_network(input);
        let command = text_of(input, "command").filter(|_| {
            req.class == Class::Shell && (networked || flag_of(input, "unsandboxed"))
        })?;
        if let Some(rules) = &self.rules {
            let check = rules.check(req.tool, input, networked, masker);
            let denied = matches!(check.decision, Decision::Deny(_)) || check.doubt.is_some();
            if denied || rules.named_ask(req.tool, input) {
                return None;
            }
        }
        let call = Call {
            req,
            input,
            masker,
            named: false,
            secret_read: false,
            confined: false,
            network: networked,
            once: networked,
            folder_edit: false,
            agreed: false,
        };
        let first = self.auto.sandbox_first(&call, command)?;
        let mut sandboxed = input.clone();
        let fields = sandboxed.as_object_mut()?;
        fields.remove("unsandboxed");
        fields.remove("network");
        let mut detail = masker.mask(&crate::display::command(command));
        let (access, told) = match first {
            First::Offline if networked => (Access::Shell { sandboxed: true }, OFFLINE_FIRST),
            First::Offline => (Access::Shell { sandboxed: true }, SANDBOXED_FIRST),
            First::Network => {
                fields.insert("network".into(), Value::Bool(true));
                detail.push_str(&network_mark());
                (Access::Networked, NETWORK_FIRST)
            }
        };
        let request = Request {
            class: req.class,
            tool: req.tool,
            detail: &detail,
            grant: req.grant.clone(),
        };
        let (prompter, card) = (self.prompter.take(), self.card.take());
        let mut allowed = None;
        let verdict = self.decide_access(
            &request,
            &access,
            &sandboxed,
            masker,
            &mut |state, by, reason| match state {
                BUSY => note(state, by, reason),
                "allow" => allowed = Some((by.to_string(), reason.map(str::to_string))),
                _ => {}
            },
        );
        self.prompter = prompter;
        self.card = card;
        if !matches!(verdict, Verdict::Run) {
            return None;
        }
        self.auto.tried(command);
        let (by, reason) = allowed.unwrap_or_else(|| ("mode".into(), None));
        let said = match reason {
            Some(reason) => format!("{told} {reason}"),
            None => told.to_string(),
        };
        note("allow", &by, Some(&said));
        Some(sandboxed)
    }

    pub(crate) fn wrote_by(&mut self, command: &str) {
        self.auto.wrote_by(command);
    }

    pub(crate) fn saturated_news(&mut self) -> bool {
        self.auto.saturated_news()
    }

    pub(crate) fn set_folder(&mut self, folder: std::path::PathBuf) {
        self.folder = folder.display().to_string();
        self.auto.set_folder(folder);
    }

    pub(crate) fn set_sandbox_reach(
        &mut self,
        offline: bool,
        temp: std::path::PathBuf,
        place: Place,
    ) {
        self.auto.set_sandbox_reach(offline, temp, place);
    }

    pub(crate) fn set_stop(&mut self, stop: Arc<std::sync::atomic::AtomicBool>) {
        self.auto.set_stop(stop);
    }

    pub(crate) fn set_review_context(&mut self, goal: String, recent: String) {
        self.auto.set_context(goal, recent);
    }

    pub(crate) fn reviewer_spent(&self) -> (u32, u64) {
        self.auto.spent()
    }

    pub(crate) fn restore_reviewer_spent(&mut self, calls: u32, tokens: u64) {
        self.auto.restore_spent(calls, tokens);
    }

    pub fn headless(mode: Mode) -> Permissions {
        Permissions::new(mode, None)
    }

    pub(crate) fn denies_read(&self, path: &std::path::Path, masker: &Masker) -> bool {
        self.rules
            .as_ref()
            .is_some_and(|rules| rules.denies_read(path, masker))
    }

    pub(crate) fn with_rules(mut self, rules: Rules) -> Permissions {
        self.rules = Some(rules);
        self
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn note_call(&self, call: &str) {
        if let Some(prompter) = &self.prompter {
            prompter.at_call(call);
        }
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
        self.decide_access(req, &Access::Standard, &Value::Null, &Masker::none(), note)
    }

    pub(crate) fn decide_access(
        &mut self,
        req: &Request,
        access: &Access,
        input: &Value,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Verdict {
        let gate = access.gate(self.mode, req.class);
        if gate == Gate::DenyPath {
            note("deny", "mode", Some(DENIED_PATH));
            return Verdict::Refused(DENIED_PATH.into());
        }
        let sandboxed = access.sandboxed();
        let networked = matches!(access, Access::Networked);
        let auto = self.mode == Mode::Auto && req.class != Class::Question;
        let mut always = None;
        let mut forced = false;
        let mut named = false;
        let mut rule_allows = false;
        let mut holds = None;
        let mut path_denies = Vec::new();
        if let Some(rules) = &self.rules {
            let check = rules.check(req.tool, input, sandboxed, masker);
            if let Some(Doubt::Holds(rule)) = check.doubt {
                let why = format!(
                    "may reach a file that the rule {} denies",
                    masker.mask(rule)
                );
                holds = Some(user_decides(req.tool, &why));
            }
            path_denies = check.path_denies.iter().map(|r| masker.mask(r)).collect();
            match check.decision {
                Decision::Deny(_) => {
                    if let Some(verdict) = check.verdict(note) {
                        return verdict;
                    }
                }
                Decision::Allow if networked => {}
                Decision::Allow if matches!(gate, Gate::Allow | Gate::Ask) => {
                    if auto {
                        rule_allows = true;
                    } else if let Some(verdict) = check.verdict(note) {
                        return verdict;
                    }
                }
                Decision::Ask if gate != Gate::DenyPlan => {
                    forced = true;
                    named = rules.named_ask(req.tool, input);
                }
                Decision::Default if gate == Gate::Ask && !networked => always = check.always,
                _ => {}
            }
        }
        if auto {
            let found = Found {
                gate,
                forced,
                named,
                rule_allows,
                always,
                holds,
                path_denies,
            };
            return self.decide_auto(req, access, input, masker, note, found);
        }
        match gate {
            Gate::Allow if !forced => {
                if matches!(req.class, Class::Edit | Class::Shell | Class::WebFetch) {
                    note("allow", "mode", None);
                }
                Verdict::Run
            }
            Gate::DenyPlan => plan_refusal(req, note),
            _ => {
                let grant = prompt_grant(&req.grant, &gate);
                if !forced && self.granted.contains(&grant) {
                    note("allow", "rule", Some("allowed for this session"));
                    return Verdict::Run;
                }
                let why = holds.as_deref().map(Why::Fact);
                self.gated(req, &grant, input, (masker, why), note, forced, always)
            }
        }
    }

    fn decide_auto(
        &mut self,
        req: &Request,
        access: &Access,
        input: &Value,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
        found: Found,
    ) -> Verdict {
        let Found {
            gate,
            forced,
            named,
            rule_allows,
            always,
            holds,
            path_denies,
        } = found;
        let grant = prompt_grant(&req.grant, &gate);
        let networked = matches!(access, Access::Networked);
        let offline = self.auto.offline();
        let server = matches!(req.class, Class::Mcp | Class::McpRead);
        let call = Call {
            req,
            input,
            masker,
            named,
            secret_read: matches!(
                access,
                Access::Read {
                    sensitive: true,
                    ..
                }
            ),
            confined: access.sandboxed() && !networked && offline,
            network: networked || access.sandboxed() && !offline,
            once: networked,
            folder_edit: req.class == Class::Edit
                && matches!(access, Access::Edit { outside: false }),
            agreed: server && !forced && (rule_allows || self.granted.contains(&grant)),
        };
        let mut look = self.auto.look(&call);
        look.deny_rules = path_denies;
        look.must_review |= networked;
        if self.rule_refused && matches!(access, Access::Shell { sandboxed: false }) {
            look.held.get_or_insert_with(|| {
                user_decides(
                    req.tool,
                    "would run without the sandbox after a deny rule stopped a command",
                )
            });
        }
        let once = look.held.is_some();
        let choice = look.choice.as_ref().or(holds.as_ref());
        if let Some(reason) = look.held.as_ref().or(choice) {
            self.auto.decided(req.tool, "ask", reason);
            note("ask", BY, Some(reason));
            return self.gated(
                req,
                &grant,
                input,
                (masker, Some(Why::Fact(reason.as_str()))),
                note,
                once || forced,
                always.filter(|_| !once),
            );
        }
        if rule_allows && !look.must_review {
            note("allow", "rule", None);
            return Verdict::Run;
        }
        if look.free && !forced {
            note("allow", "mode", None);
            return Verdict::Run;
        }
        let forced = forced || look.must_review;
        if !forced && self.granted.contains(&grant) {
            note("allow", "rule", Some("allowed for this session"));
            return Verdict::Run;
        }
        let reviewed =
            gate != Gate::Allow || forced || !matches!(req.class, Class::Read | Class::Free);
        if !reviewed {
            return Verdict::Run;
        }
        let mut why: Option<String> = None;
        let reviewed = {
            let mut keep = |state: &str, by: &str, reason: Option<&str>| {
                if state == "ask" {
                    why = reason.map(str::to_string);
                }
                note(state, by, reason);
            };
            let reach = access.reach(req.class, offline);
            self.auto
                .review(req, input, &look, reach, masker, &mut keep)
        };
        if let Some(verdict) = reviewed {
            let judged_as_it_is = !matches!(verdict, Verdict::Run)
                || req.class != Class::Shell
                || self.auto.unchanged(&call, &look);
            if judged_as_it_is {
                return verdict;
            }
            self.auto.decided(req.tool, "ask", CHANGED_SINCE);
            note("ask", BY, Some(CHANGED_SINCE));
            let why = Some(Why::Fact(CHANGED_SINCE));
            return self.gated(req, &grant, input, (masker, why), note, true, None);
        }
        self.gated(
            req,
            &grant,
            input,
            (masker, why.as_deref().map(Why::Reviewer)),
            note,
            forced,
            always.filter(|_| !look.must_review),
        )
    }

    pub(crate) fn decide_typed(
        &mut self,
        req: &Request,
        access: &Access,
        input: &Value,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Verdict {
        match access.gate(self.mode, req.class) {
            Gate::DenyPath => {
                note("deny", "mode", Some(DENIED_PATH));
                return Verdict::Refused(DENIED_PATH.into());
            }
            Gate::DenyPlan => return plan_refusal(req, note),
            _ => {}
        }
        let sandboxed = access.sandboxed();
        if let Some(rules) = &self.rules {
            let check = rules.check(req.tool, input, sandboxed, masker);
            if matches!(check.decision, Decision::Deny(_)) {
                if let Some(verdict) = check.verdict(note) {
                    return verdict;
                }
            }
        }
        note("allow", "terminal", Some("typed by the user"));
        Verdict::Run
    }

    #[allow(clippy::too_many_arguments)]
    fn gated(
        &mut self,
        req: &Request,
        grant: &str,
        input: &Value,
        (masker, why): (&Masker, Option<Why>),
        note: &mut dyn FnMut(&str, &str, Option<&str>),
        force: bool,
        always: Option<String>,
    ) -> Verdict {
        if !force && self.granted.contains(grant) {
            note("allow", "rule", Some("allowed for this session"));
            return Verdict::Run;
        }
        let told = self.already_ran(req, input);
        let Some(prompter) = self.prompter.clone() else {
            if let Some(ask) = self.card.as_ref().filter(|_| req.class != Class::Question) {
                let mut card = ask_card::card_for(req, masker, why, &self.folder, ask.limit);
                if let Some(told) = told {
                    card.add(told);
                }
                return ask_card::decide(ask, &card, note);
            }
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
        let mut shown = if force || grant.starts_with(ONCE) {
            format!("{} [s allows this once only]", req.detail)
        } else if let (Class::Edit, Some((_, dir))) = (req.class, grant.split_once(':')) {
            format!("{} [s allows any {} in {dir}]", req.detail, req.tool)
        } else {
            req.detail.to_string()
        };
        if let Some(rule) = always.as_ref().filter(|_| req.class == Class::Edit) {
            shown.push_str(&format!(" [a saves {rule} for this folder]"));
        }
        if let Some(told) = told {
            shown.push_str(&format!(" [{told}]"));
        }
        let once = force || grant.starts_with(ONCE);
        let asking = Asking {
            tool: req.tool,
            detail: req.detail,
            shown: &shown,
            told,
            class: req.class,
            input,
            session: !once,
            always: always.is_some(),
        };
        match prompter.confirm_call(&asking) {
            Answer::Yes => {
                note("allow", "terminal", None);
                Verdict::Run
            }
            Answer::Session => {
                if !force && !grant.starts_with(ONCE) {
                    self.granted.insert(grant.to_string());
                }
                note("session", "terminal", None);
                Verdict::Run
            }
            Answer::Always => rules::remember_answer(self.rules.as_mut(), always, note),
            Answer::Unanswered => {
                note("unanswered", "terminal", Some(UNANSWERED));
                Verdict::Refused(format!("{UNANSWERED} {NOT_AT_ONCE}"))
            }
            Answer::No => {
                let reason = "The user denied this.".to_string();
                note("deny", "terminal", Some(&reason));
                Verdict::Refused(reason)
            }
        }
    }
}
