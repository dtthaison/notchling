use std::path::{Component, Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Codex,
    Agy,
    Claude,
}

impl Tool {
    pub fn from_name(name: &str) -> Option<Tool> {
        match name.to_lowercase().as_str() {
            "codex" => Some(Tool::Codex),
            "agy" | "antigravity" => Some(Tool::Agy),
            "claude" => Some(Tool::Claude),
            _ => None,
        }
    }

    pub fn raw(self) -> &'static str {
        match self {
            Tool::Codex => "codex",
            Tool::Agy => "agy",
            Tool::Claude => "claude",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tool::Codex => "Codex",
            Tool::Agy => "Antigravity CLI",
            Tool::Claude => "Claude Code",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub tool: Tool,
    pub prompt: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub folder: String,
    pub out: Option<String>,
    pub write: bool,
    pub map: bool,
    pub session: Option<String>,
    pub timeout: Duration,
    pub commands: Vec<String>,
}

pub const MAX_COMMANDS: usize = 32;
pub const MAX_COMMAND_CHARS: usize = 200;

pub const DEFAULT_TIMEOUT_SECS: u64 = 1800;

pub const MAX_CLAUDE_TIMEOUT_SECS: u64 = 7 * 86_400;

pub const MAX_REASON_CHARS: usize = 300;

const MAX_TIMEOUT_SECS: f64 = 315_360_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub options: Options,
    pub json: bool,
    pub account: Option<String>,
    pub reason: Option<String>,
    pub no_checks: bool,
    pub clean: bool,
    pub commands_given: bool,
    pub review_rounds: u32,
    pub stall: Option<Duration>,
    pub disk_wait: Duration,
    pub urgent: bool,
    pub waiting_since: Option<f64>,
    pub role: Option<String>,
}

pub const MAX_REVIEW_ROUNDS: u32 = 3;

pub const DEFAULT_DISK_WAIT_SECS: u64 = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        message: message.into(),
    })
}

pub const USAGE: &str = "Usage: notchling delegate <codex|agy|claude> [--model <m>] [--effort <e>] [--folder <dir>] [--out <dir>]\n                         [--write] [--map] [--commands <a,b,c|none>] [--session <id>] [--timeout <seconds>] [--stall <minutes>] [--disk-wait <seconds>] [--no-wait] [--account <id|auto>] [--for <role>] [--urgent] [--waiting-since <time>] [--reason <text>] [--no-checks] [--review-rounds <0-3>] [--clean] [--json] -- <prompt>\n       notchling delegate-models [codex|agy|claude] [--json]\n       notchling delegate-models --for <role> [--written-by <tool>[:<model>]] [--urgent] [--waiting-since <time>] [--explain] [--json]";

pub const MAX_REMOTE_TIMEOUT_SECS: u64 = 2_100;

pub fn take_machine(args: &[String]) -> Result<(Option<String>, Vec<String>), ParseError> {
    let mut machine: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            rest.extend(args[i..].iter().cloned());
            break;
        }
        if a == "--machine" {
            let Some(v) = args.get(i + 1).filter(|v| !v.starts_with("--")) else {
                return fail("--machine needs a node name.");
            };
            if machine.is_some() {
                return fail("--machine takes one node.");
            }
            machine = Some(v.clone());
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    Ok((machine, rest))
}

pub fn to_args(parsed: &Parsed) -> Vec<String> {
    let o = &parsed.options;
    let mut list = vec![o.tool.raw().to_string()];
    let mut pair = |flag: &str, value: &Option<String>| {
        if let Some(v) = value {
            list.push(flag.to_string());
            list.push(v.clone());
        }
    };
    pair("--model", &o.model);
    pair("--effort", &o.effort);
    pair("--folder", &Some(o.folder.clone()));
    pair("--out", &o.out);
    pair("--session", &o.session);
    pair("--account", &parsed.account);
    pair("--for", &parsed.role);
    let secs = if o.timeout.subsec_nanos() == 0 {
        o.timeout.as_secs().to_string()
    } else {
        o.timeout.as_secs_f64().to_string()
    };
    list.push("--timeout".to_string());
    list.push(secs);
    if parsed.stall != super::watchdog::default_stall() {
        let minutes = parsed.stall.map_or(0.0, |s| s.as_secs_f64() / 60.0);
        list.push("--stall".to_string());
        list.push(minutes.to_string());
    }
    if o.write {
        list.push("--write".to_string());
    }
    if o.map {
        list.push("--map".to_string());
    }
    if !o.commands.is_empty() {
        list.push("--commands".to_string());
        list.push(o.commands.join(","));
    } else if parsed.commands_given {
        list.push("--commands".to_string());
        list.push(NO_COMMANDS.to_string());
    }
    if parsed.json {
        list.push("--json".to_string());
    }
    if parsed.no_checks {
        list.push("--no-checks".to_string());
    }
    if parsed.review_rounds != MAX_REVIEW_ROUNDS {
        list.push("--review-rounds".to_string());
        list.push(parsed.review_rounds.to_string());
    }
    if parsed.clean {
        list.push("--clean".to_string());
    }
    if parsed.urgent {
        list.push("--urgent".to_string());
    }
    if let Some(since) = parsed.waiting_since {
        list.push("--waiting-since".to_string());
        list.push(since.to_string());
    }
    if parsed.disk_wait != Duration::from_secs(DEFAULT_DISK_WAIT_SECS) {
        list.push("--disk-wait".to_string());
        list.push(parsed.disk_wait.as_secs_f64().to_string());
    }
    list.push("--".to_string());
    list.push(o.prompt.clone());
    list
}

pub const MAX_DEPTH: u32 = 2;
pub const DEPTH_VARIABLE: &str = "NOTCHLING_DELEGATE_DEPTH";
pub const READ_ONLY_VARIABLE: &str = "NOTCHLING_DELEGATE_READ_ONLY";
pub const BOT_VARIABLE: &str = "NOTCHLING_DELEGATE_BOT";

pub fn deadline_ms(timeout: std::time::Duration) -> u128 {
    std::time::SystemTime::now()
        .checked_add(timeout)
        .and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis())
}

pub fn enter_depth(raw: Option<&str>) -> Result<u32, String> {
    let depth = raw.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
    if depth >= MAX_DEPTH {
        return Err(format!(
            "This job was itself delegated {depth} times; do it yourself instead of delegating again."
        ));
    }
    Ok(depth + 1)
}

pub const NO_COMMANDS: &str = "none";

pub fn command_ok(command: &str) -> bool {
    !command.is_empty()
        && command.chars().count() <= MAX_COMMAND_CHARS
        && !command.contains(['\n', '\r', '`', '$', '*', '(', ')', ':', '\0'])
        && !command.starts_with('-')
}

fn parse_commands(list: &str) -> Result<Vec<String>, ParseError> {
    if list.trim() == NO_COMMANDS {
        return Ok(Vec::new());
    }
    let commands: Vec<String> = list
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(String::from)
        .collect();
    if commands.is_empty() {
        return fail("--commands needs at least one command.");
    }
    if commands.len() > MAX_COMMANDS {
        return fail(format!("--commands takes at most {MAX_COMMANDS} commands."));
    }
    for command in &commands {
        if command.chars().count() > MAX_COMMAND_CHARS {
            return fail(format!(
                "--commands: each command is at most {MAX_COMMAND_CHARS} characters."
            ));
        }
        if command.contains(['\n', '\r', '`', '$', '*', '(', ')', ':', '\0']) {
            return fail(
                "--commands: a command can't hold a newline, a backtick, $, *, (, ) or :.",
            );
        }
        if command.starts_with('-') {
            return fail("--commands: a command can't start with -.");
        }
    }
    Ok(commands)
}

pub fn waiting_since(given: &str) -> Result<f64, ParseError> {
    let since = given.trim().parse::<f64>().ok();
    match since.filter(|at| at.is_finite() && *at >= 0.0) {
        Some(since) => Ok(since),
        None => fail(crate::words::delegate::choice_waiting_since_wrong(given)),
    }
}

pub fn parse(args: &[String], cwd: &Path, home: Option<&Path>) -> Result<Parsed, ParseError> {
    let Some(tool) = args.first().and_then(|a| Tool::from_name(a)) else {
        return fail(format!(
            "Name the tool first: codex, agy or claude.\n{USAGE}"
        ));
    };
    let mut options = Options {
        tool,
        prompt: String::new(),
        model: None,
        effort: None,
        folder: absolute("", cwd, home),
        out: None,
        write: false,
        map: false,
        session: None,
        timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
        commands: Vec::new(),
    };
    let mut json = false;
    let mut no_checks = false;
    let mut clean = false;
    let mut urgent = false;
    let mut since: Option<f64> = None;
    let mut commands_given = false;
    let mut review_rounds = MAX_REVIEW_ROUNDS;
    let mut account: Option<String> = None;
    let mut role: Option<String> = None;
    let mut reason: Option<String> = None;
    let mut stall = super::watchdog::default_stall();
    let mut disk_wait = Duration::from_secs(DEFAULT_DISK_WAIT_SECS);
    let mut words: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--" => {
                words.extend(args[i + 1..].iter().cloned());
                break;
            }
            "--write" => options.write = true,
            "--map" => options.map = true,
            "--json" => json = true,
            "--no-checks" => no_checks = true,
            "--clean" => clean = true,
            "--urgent" => urgent = true,
            "--no-wait" => disk_wait = Duration::ZERO,
            "--model" | "--effort" | "--folder" | "--out" | "--session" | "--timeout"
            | "--prompt-file" | "--account" | "--commands" | "--reason" | "--review-rounds"
            | "--stall" | "--disk-wait" | "--for" | "--waiting-since" => {
                let Some(v) = args.get(i + 1).filter(|v| !v.starts_with("--")) else {
                    return fail(format!("{a} needs a value."));
                };
                i += 1;
                match a {
                    "--model" => options.model = Some(v.clone()),
                    "--effort" => options.effort = Some(v.to_lowercase()),
                    "--folder" => options.folder = absolute(v, cwd, home),
                    "--out" => options.out = Some(absolute(v, cwd, home)),
                    "--session" => options.session = Some(v.clone()),
                    "--for" => role = Some(v.trim().to_lowercase()).filter(|r| !r.is_empty()),
                    "--waiting-since" => since = Some(waiting_since(v)?),
                    "--account" => {
                        if options.tool == Tool::Codex {
                            return fail("--account only goes with delegate claude or agy.");
                        }
                        account = Some(v.trim().to_string());
                    }
                    "--reason" => {
                        reason = Some(v.trim().chars().take(MAX_REASON_CHARS).collect())
                            .filter(|r: &String| !r.is_empty());
                    }
                    "--commands" => {
                        if options.tool == Tool::Codex {
                            return fail("--commands only goes with delegate claude or agy.");
                        }
                        options.commands = parse_commands(v)?;
                        commands_given = true;
                    }
                    "--review-rounds" => match v.trim().parse::<u32>() {
                        Ok(n) if n <= MAX_REVIEW_ROUNDS => review_rounds = n,
                        _ => {
                            return fail(format!("--review-rounds takes 0 to {MAX_REVIEW_ROUNDS}."))
                        }
                    },
                    "--timeout" => match v.trim().parse::<f64>() {
                        Ok(t) if t.is_finite() && t > 0.0 => {
                            options.timeout = Duration::from_secs_f64(t.min(MAX_TIMEOUT_SECS));
                        }
                        _ => return fail("--timeout takes seconds."),
                    },
                    "--disk-wait" => match v.trim().parse::<f64>() {
                        Ok(t) if t.is_finite() && t >= 0.0 => {
                            disk_wait = Duration::from_secs_f64(t.min(MAX_TIMEOUT_SECS));
                        }
                        _ => return fail("--disk-wait takes seconds (0 refuses at once)."),
                    },
                    "--stall" => match v.trim().parse::<f64>() {
                        Ok(m) if m.is_finite() && m == 0.0 => stall = None,
                        Ok(m) if m.is_finite() && m > 0.0 => {
                            stall = Some(Duration::from_secs_f64((m * 60.0).min(MAX_TIMEOUT_SECS)));
                        }
                        _ => return fail("--stall takes minutes (0 turns it off)."),
                    },
                    _ => match std::fs::read_to_string(absolute(v, cwd, home)) {
                        Ok(text) => words.push(text),
                        Err(_) => return fail(format!("Couldn't read {v}.")),
                    },
                }
            }
            _ if a.starts_with("--") => return fail(format!("Unknown option {a}.\n{USAGE}")),
            _ => words.push(a.to_string()),
        }
        i += 1;
    }
    if options.tool == Tool::Claude
        && options.timeout > Duration::from_secs(MAX_CLAUDE_TIMEOUT_SECS)
    {
        return fail(format!(
            "--timeout for delegate claude is at most {MAX_CLAUDE_TIMEOUT_SECS} seconds."
        ));
    }
    if !options.commands.is_empty() && !options.write {
        return fail("--commands needs --write.");
    }
    if clean && options.tool != Tool::Claude {
        return fail("--clean only goes with delegate claude.");
    }
    options.prompt = words.join(" ").trim().to_string();
    if options.prompt.is_empty() {
        return fail(format!("No prompt given.\n{USAGE}"));
    }
    Ok(Parsed {
        options,
        json,
        account,
        reason,
        no_checks,
        clean,
        commands_given,
        review_rounds,
        stall,
        disk_wait,
        urgent,
        waiting_since: since,
        role,
    })
}

pub fn absolute(path: &str, cwd: &Path, home: Option<&Path>) -> String {
    let expanded: PathBuf = match (path, home) {
        ("~", Some(h)) => h.to_path_buf(),
        (p, Some(h)) if p.starts_with("~/") => h.join(&p[2..]),
        (p, _) => PathBuf::from(p),
    };
    let joined = if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "options_tests.rs"]
mod tests;
