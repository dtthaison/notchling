use crate::catalog::{probe, window_of, ToolsMode, DEFAULT_CONTEXT};
use crate::defaults::{self, Defaults};
use crate::endpoint::Endpoint;
use crate::instructions;
use crate::mcp;
use crate::model_options::Effort;
use crate::output::{cost_value, result_value, Format, Price, Printer};
use crate::permission::{Answer, Mode, Permissions, Prompter, TerminalPrompter};
use crate::prompt_deadline::Deadline;
use crate::provider::openai::OpenAi;
use crate::repl::{self, Input, Lines, Out, Output};
use crate::rules::{self, Rules};
use crate::run::{now_ms, Config, Session, Stop, MAX_STEPS};
use crate::sandbox::{self, FULL_REQUIRES_SANDBOX, NO_SANDBOX};
use crate::sandbox_paths::{Sandbox, Settings};
use crate::secrets::{Env, Masker};
use crate::skills;
use crate::store;
use crate::tool_profile::ToolProfile;
use crate::tools::Registry;
use crate::transcript::{self, date_of, Meta, Writer};
use crate::trust;
use notchling_engine::bridge::net::crypto::uuid_v4;
use notchling_engine::providers::http_stream::HttpStream;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub const OK: i32 = 0;
pub const FAILED: i32 = 1;
pub const BAD_REQUEST: i32 = 2;
pub const NOT_TERMINAL: i32 = 4;
pub const DENIED: i32 = 5;
pub const LIMIT: i32 = 7;
pub const TIMED_OUT: i32 = 124;

pub const SYSTEM_PROMPT: &str = "You are Notchling Agent, a coding assistant that runs in the user's terminal. Answer briefly and plainly, and say when you are unsure.";

pub const USAGE: &str = "usage:\n  notchling agent [<folder>] -p <prompt> (--endpoint <name> | --base-url <url>) --model <model>\n      [--allow-http] [--output-format text|json|stream-json] [--json] [--max-turns <n>]\n      [--max-budget-tokens <n>] [--timeout <seconds>] [--fail-on-deny] [--tools auto|native|off] [--tools full|small]\n      [--effort low|medium|high|off] [--images on|off] [--context <tokens>]\n      [--probe] [--mode plan|ask|edits|full] [--home <folder>] [--price-input <usd per million>] [--price-output <usd per million>]\n      [--resume <session> | --continue] [--no-instructions] [--network] [--add-dir <folder>] [--no-sandbox]\n      [--allow <rule>] [--deny <rule>] [--mcp on|off] [--no-mcp] [--mcp-config <file>] [--trust]\n  notchling agent [<folder>] (--endpoint <name> | --base-url <url>) --model <model>   (the terminal session: /help, /exit)\n  notchling agent sessions [<folder>] [--json] [--home <folder>]\n  notchling agent rules [<folder>] [--json] [--home <folder>] [--allow <rule>] [--deny <rule>] [--trust]\n  notchling agent skills [<folder>] [--json] [--home <folder>] [--tools full|small] [--no-shared-skills] [--trust]\n  notchling agent trust [<folder>] [--json] [--home <folder>]\n  notchling agent probe (--endpoint <name> | --base-url <url>) --model <model> [--allow-http] [--context <tokens>] [--json]\n  notchling agent endpoint add|update|remove|list|test ...   (see: notchling agent endpoint)\n  notchling agent mcp list|add|remove|import ...   (see: notchling agent mcp)\n  notchling agent acp [--home <folder>] [--endpoint <name> | --base-url <url>] [--allow-http] [--no-sandbox] [--allow <rule>] [--deny <rule>]   (the Agent Client Protocol on stdin and stdout, for Notchling)\n  notchling agent home [--home <folder>]";

pub struct Deps {
    pub env: Box<dyn Env>,
    pub http: Arc<dyn HttpStream>,
    pub cancel: Arc<AtomicBool>,
    pub default_home: PathBuf,
    pub retry: Option<Vec<Duration>>,
    pub terminal: Option<(Input, Output)>,
    pub interactive: bool,
    pub vault: Option<Arc<dyn crate::mcp::vault::Vault>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    pub command: Command,
    pub folder: Option<PathBuf>,
    pub prompt: Option<String>,
    pub endpoint: Option<String>,
    pub base_url: Option<String>,
    pub allow_http: bool,
    pub model: Option<String>,
    pub format: Format,
    pub max_turns: u32,
    pub budget: Option<u64>,
    pub timeout: u64,
    pub fail_on_deny: bool,
    pub tools: ToolsMode,
    pub profile: Option<ToolProfile>,
    pub effort: Option<Effort>,
    pub images: Option<bool>,
    pub context: Option<u64>,
    pub mode: Mode,
    pub mode_set: bool,
    pub network: bool,
    pub add_dirs: Vec<PathBuf>,
    pub no_sandbox: bool,
    pub probe: bool,
    pub home: Option<PathBuf>,
    pub price: (Option<f64>, Option<f64>),
    pub resume: Option<String>,
    pub continue_last: bool,
    pub no_instructions: bool,
    pub no_shared_skills: bool,
    pub rules: rules::Lists,
    pub mcp: Option<bool>,
    pub mcp_config: Option<PathBuf>,
    pub trust: bool,
    pub rest: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Prompt,
    Probe,
    Home,
    Sessions,
    Rules,
    Skills,
    Trust,
    Mcp,
    Acp,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        command: Command::Prompt,
        folder: None,
        prompt: None,
        endpoint: None,
        base_url: None,
        allow_http: false,
        model: None,
        format: Format::Text,
        max_turns: MAX_STEPS,
        budget: None,
        timeout: 1800,
        fail_on_deny: false,
        tools: ToolsMode::Auto,
        profile: None,
        effort: None,
        images: None,
        context: None,
        mode: Mode::Ask,
        mode_set: false,
        network: false,
        add_dirs: Vec::new(),
        no_sandbox: false,
        probe: false,
        home: None,
        price: (None, None),
        resume: None,
        continue_last: false,
        no_instructions: false,
        no_shared_skills: false,
        rules: rules::Lists::default(),
        mcp: None,
        mcp_config: None,
        trust: false,
        rest: Vec::new(),
    };
    let mut it = args.iter().peekable();
    match it.peek().map(|s| s.as_str()) {
        Some("probe") => {
            a.command = Command::Probe;
            it.next();
        }
        Some("home") => {
            a.command = Command::Home;
            it.next();
        }
        Some("sessions") => {
            a.command = Command::Sessions;
            it.next();
        }
        Some("rules") => {
            a.command = Command::Rules;
            it.next();
        }
        Some("skills") => {
            a.command = Command::Skills;
            it.next();
        }
        Some("acp") => {
            a.command = Command::Acp;
            it.next();
        }
        Some("trust") => {
            a.command = Command::Trust;
            it.next();
        }
        Some("mcp") => {
            a.command = Command::Mcp;
            it.next();
            let mut before = true;
            while let Some(arg) = it.next() {
                if before && arg == "--home" {
                    let v = it.next().ok_or("--home needs a value")?;
                    a.home = Some(PathBuf::from(v));
                    continue;
                }
                if arg == "--" {
                    before = false;
                }
                a.rest.push(arg.clone());
            }
            return Ok(a);
        }
        _ => {}
    }
    let mut json = false;
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        let number = |name: &str, text: String| {
            text.parse::<u64>()
                .map_err(|_| format!("{name} needs a whole number"))
        };
        let price = |name: &str, text: String| {
            text.parse::<f64>()
                .ok()
                .filter(|p| p.is_finite() && *p >= 0.0)
                .ok_or_else(|| format!("{name} needs a price in dollars"))
        };
        match arg.as_str() {
            "-p" | "--print" => a.prompt = Some(value("-p")?),
            "--endpoint" => a.endpoint = Some(value("--endpoint")?),
            "--base-url" => a.base_url = Some(value("--base-url")?),
            "--allow-http" => a.allow_http = true,
            "--model" => a.model = Some(value("--model")?),
            "--output-format" => {
                let v = value("--output-format")?;
                a.format = Format::parse(&v)
                    .ok_or("--output-format takes text, json or stream-json".to_string())?;
            }
            "--json" => json = true,
            "--max-turns" => {
                a.max_turns =
                    number("--max-turns", value("--max-turns")?)?.min(u64::from(u32::MAX)) as u32
            }
            "--max-budget-tokens" => {
                a.budget = Some(number(
                    "--max-budget-tokens",
                    value("--max-budget-tokens")?,
                )?)
            }
            "--timeout" => a.timeout = number("--timeout", value("--timeout")?)?,
            "--fail-on-deny" => a.fail_on_deny = true,
            "--tools" => {
                let v = value("--tools")?;
                if let Some(profile) = ToolProfile::parse(&v) {
                    a.profile = Some(profile);
                } else {
                    a.tools = ToolsMode::parse(&v)
                        .ok_or("--tools takes auto, native, off, full or small")?;
                }
            }
            "--effort" => a.effort = Some(Effort::parse(&value("--effort")?)?),
            "--images" => {
                a.images = Some(match value("--images")?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err("--images takes on or off".into()),
                })
            }
            "--context" => {
                a.context = Some(
                    number("--context", value("--context")?)
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or("--context needs a whole number of tokens above 0")?,
                )
            }
            "--mcp" => {
                a.mcp = Some(match value("--mcp")?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err("--mcp takes on or off".into()),
                })
            }
            "--no-mcp" => a.mcp = Some(false),
            "--trust" => a.trust = true,
            "--mcp-config" => a.mcp_config = Some(PathBuf::from(value("--mcp-config")?)),
            "--mode" => {
                a.mode = Mode::parse(&value("--mode")?)?;
                a.mode_set = true;
            }
            "--network" => a.network = true,
            "--add-dir" => a.add_dirs.push(PathBuf::from(value("--add-dir")?)),
            "--no-sandbox" => a.no_sandbox = true,
            flag @ ("--allow" | "--deny") => {
                let rule = value(flag)?;
                rules::validate(&rule)?;
                if flag == "--allow" {
                    &mut a.rules.allow
                } else {
                    &mut a.rules.deny
                }
                .push(rule);
            }
            "--probe" => a.probe = true,
            "--resume" => a.resume = Some(value("--resume")?),
            "--continue" | "-c" => a.continue_last = true,
            "--no-instructions" => a.no_instructions = true,
            "--no-shared-skills" => a.no_shared_skills = true,
            "--home" => a.home = Some(PathBuf::from(value("--home")?)),
            "--price-input" => a.price.0 = Some(price("--price-input", value("--price-input")?)?),
            "--price-output" => {
                a.price.1 = Some(price("--price-output", value("--price-output")?)?)
            }
            other if other.starts_with('-') => return Err(format!("unknown argument: {other}")),
            folder => {
                if a.folder.is_some()
                    || !matches!(
                        a.command,
                        Command::Prompt
                            | Command::Sessions
                            | Command::Rules
                            | Command::Skills
                            | Command::Trust
                    )
                {
                    return Err(format!("unexpected argument: {folder}"));
                }
                let path = PathBuf::from(folder);
                a.folder = Some(path.canonicalize().unwrap_or(path));
            }
        }
    }
    if json {
        a.format = Format::Json;
    }
    if a.command == Command::Prompt && a.max_turns == 0 {
        return Err("--max-turns needs at least 1".into());
    }
    if a.resume.is_some() && a.continue_last {
        return Err("Use --resume or --continue, not both.".into());
    }
    Ok(a)
}

pub fn run(args: &[String], deps: &mut Deps, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    run_with_paths(args, deps, out, err, None)
}

pub fn run_with_paths(
    args: &[String],
    deps: &mut Deps,
    out: &mut dyn Write,
    err: &mut dyn Write,
    location: Option<(&Path, &Path)>,
) -> i32 {
    let parsed = match parse(args) {
        Ok(a) => a,
        Err(m) => {
            let _ = writeln!(err, "{m}\n{USAGE}");
            return BAD_REQUEST;
        }
    };
    let home = resolve_home(&parsed, deps.env.as_ref(), &deps.default_home);
    match parsed.command {
        Command::Home => {
            let _ = writeln!(out, "{}", home.display());
            OK
        }
        Command::Probe => run_probe(&parsed, deps, out, err, location),
        Command::Sessions => run_sessions(&parsed, &home, out),
        Command::Rules => rules::run_list(&parsed, &home, deps.env.as_ref(), out, err),
        Command::Skills => run_skills(&parsed, &home, deps, out, location),
        Command::Trust => run_trust(
            &parsed,
            &home,
            deps.env.as_ref(),
            deps.interactive,
            out,
            err,
        ),
        Command::Mcp => {
            let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let cx = mcp::commands::Context {
                home: &home,
                user_home: rules::user_home(deps.env.as_ref()),
                folder,
            };
            mcp::commands::run(&parsed.rest, &cx, out, err)
        }
        Command::Acp => crate::acp::serve_stdio(&parsed, deps, location),
        Command::Prompt => run_prompt(&parsed, &home, deps, out, err, location),
    }
}

pub(crate) fn resolve_home(a: &Args, env: &dyn Env, default_home: &Path) -> PathBuf {
    env.get("NOTCHLING_AGENT_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| a.home.clone())
        .unwrap_or_else(|| default_home.to_path_buf())
}

pub fn skills_home(args: &[String], env: &dyn Env, default_home: &Path) -> Option<PathBuf> {
    let parsed = parse(args).ok()?;
    matches!(
        parsed.command,
        Command::Prompt | Command::Skills | Command::Acp
    )
    .then(|| resolve_home(&parsed, env, default_home))
}

pub(crate) fn open(
    a: &Args,
    deps: &mut Deps,
    location: Option<(&Path, &Path)>,
) -> Result<OpenAi, String> {
    let endpoint = match (&a.endpoint, &a.base_url) {
        (Some(_), Some(_)) => return Err("Use --endpoint or --base-url, not both.".into()),
        (Some(name), None) => {
            let folder = a
                .folder
                .clone()
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| PathBuf::from("."));
            let saved = crate::endpoint_open::saved(
                name,
                location.map(|(data, _)| data),
                deps.vault.as_deref(),
                &folder,
                &deps.cancel,
            )?;
            match saved {
                Some(endpoint) => endpoint,
                None => {
                    let (_, token_var) = notchling_engine::vault::entry::default_vars(
                        name,
                        notchling_engine::vault::entry::Kind::Token,
                    );
                    let wrapped = deps.env.get(&token_var).is_some_and(|t| !t.is_empty());
                    let entry = if wrapped {
                        None
                    } else {
                        crate::endpoint_open::from_entry(
                            name,
                            deps.vault.as_deref(),
                            &folder,
                            &deps.cancel,
                            a.allow_http,
                        )?
                    };
                    match entry {
                        Some(endpoint) => endpoint,
                        None => Endpoint::from_vault(name, deps.env.as_mut(), a.allow_http)?,
                    }
                }
            }
        }
        (None, Some(url)) => Endpoint::keyless(url)?,
        (None, None) => {
            return Err(
                "Name an endpoint: --endpoint <name> (added with notchling agent endpoint add, or a Vault entry run through notchling secret) or --base-url <url>."
                    .into(),
            )
        }
    };
    let mut provider = OpenAi::new(endpoint, deps.http.clone());
    if let Some(delays) = &deps.retry {
        provider = provider.with_retry(delays.clone());
    }
    Ok(provider)
}

fn fill_defaults(a: &mut Args, location: Option<(&Path, &Path)>) -> Result<(), String> {
    let Some((data, _)) = location else {
        return Ok(());
    };
    let defaults = Defaults::read(data);
    if a.endpoint.is_none() && a.base_url.is_none() {
        if let Some(name) = defaults.endpoint {
            if !defaults::saved(data, &name) {
                return Err(defaults::stale(&name));
            }
            a.endpoint = Some(name);
        }
    }
    if !a.mode_set {
        if let Some(mode) = defaults.mode.as_deref().and_then(|m| Mode::parse(m).ok()) {
            a.mode = mode;
        }
    }
    Ok(())
}

fn run_probe(
    a: &Args,
    deps: &mut Deps,
    out: &mut dyn Write,
    err: &mut dyn Write,
    location: Option<(&Path, &Path)>,
) -> i32 {
    let mut a = a.clone();
    if let Err(m) = fill_defaults(&mut a, location) {
        let _ = writeln!(err, "{m}");
        return BAD_REQUEST;
    }
    let a = &a;
    let Some(model) = a.model.clone() else {
        let _ = writeln!(err, "--model is required.\n{USAGE}");
        return BAD_REQUEST;
    };
    let provider = match open(a, deps, location) {
        Ok(p) => p,
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    match probe(&provider, &model, &deps.cancel) {
        Ok(mut report) => {
            if let Some(n) = a.context {
                report.context = Some(n);
                report.context_source = Some("--context");
            }
            if a.format == Format::Json {
                let _ = writeln!(out, "{}", report.to_json());
            } else {
                let _ = writeln!(out, "{}: tools {}", report.model, report.tools.name());
                match (report.context, report.context_source) {
                    (Some(n), Some(from)) => {
                        let _ = writeln!(out, "context {n} tokens (from {from})");
                    }
                    _ => {
                        let _ = writeln!(out, "context not reported: use --context <tokens>");
                    }
                }
                if let Some(n) = &report.note {
                    let _ = writeln!(out, "{n}");
                }
            }
            OK
        }
        Err(e) => {
            let _ = writeln!(err, "{e}");
            FAILED
        }
    }
}

fn run_sessions(a: &Args, home: &std::path::Path, out: &mut dyn Write) -> i32 {
    let folder = match &a.folder {
        Some(f) => f.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    let found = store::list(home, Some(&folder));
    if a.format == Format::Json {
        let list: Vec<_> = found.iter().map(|i| i.to_json()).collect();
        let _ = writeln!(out, "{}", serde_json::Value::Array(list));
        return OK;
    }
    if found.is_empty() {
        let _ = writeln!(out, "No sessions in {}.", folder.display());
    }
    for i in &found {
        let _ = writeln!(
            out,
            "{}  {}  {}  {}",
            i.id,
            date_of(i.started),
            i.meta.model,
            store::shorten(&i.first_prompt, 60)
        );
    }
    OK
}

const SESSION_TRUST: &str = "A session can't trust a folder. Ask the user to run this.";
const TRUST_TERMINAL: &str = "Trusting a folder needs a terminal. Run this yourself in a terminal.";

fn in_session(env: &dyn Env) -> bool {
    env.get(trust::SESSION_ENV).is_some_and(|v| !v.is_empty())
}

fn run_trust(
    a: &Args,
    home: &Path,
    env: &dyn Env,
    interactive: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if in_session(env) {
        let _ = writeln!(err, "{SESSION_TRUST}");
        return DENIED;
    }
    if !interactive {
        let _ = writeln!(err, "{TRUST_TERMINAL}");
        return NOT_TERMINAL;
    }
    let folder = match &a.folder {
        Some(f) => f.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    match trust::trust(home, &folder) {
        Ok(done) => {
            if a.format == Format::Json {
                let _ = writeln!(out, "{}", done.to_json());
            } else if done.already {
                let _ = writeln!(out, "{} was already trusted.", done.folder);
            } else {
                let _ = writeln!(out, "Trusted {}.", done.folder);
            }
            OK
        }
        Err(m) => {
            let _ = writeln!(err, "{m}");
            BAD_REQUEST
        }
    }
}

fn run_skills(
    a: &Args,
    home: &Path,
    deps: &Deps,
    out: &mut dyn Write,
    location: Option<(&Path, &Path)>,
) -> i32 {
    let folder = match &a.folder {
        Some(f) => f.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    let profile = a.profile.unwrap_or(ToolProfile::Full);
    let names = profile.names(&Registry::standard());
    let found = skills::load(
        &skills::Request {
            refuse_shared: a.no_shared_skills,
            home,
            folder: &folder,
            data: location.map(|(data, _)| data),
            project: a.trust || trust::is_trusted(home, &folder),
        },
        deps.env.as_ref(),
        &names,
    );
    let small = profile == ToolProfile::Small;
    if a.format == Format::Json {
        let _ = writeln!(
            out,
            "{}",
            serde_json::Value::Array(skills::rows(&found, small, None))
        );
        return OK;
    }
    let lines = skills::lines(&found, small, None);
    if lines.is_empty() {
        let _ = writeln!(out, "No skills for {}.", folder.display());
    }
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
    OK
}

fn resolve_resume(
    a: &mut Args,
    home: &std::path::Path,
) -> Result<Option<(store::Info, Vec<transcript::Record>)>, String> {
    let info = if let Some(id) = &a.resume {
        store::find(home, id)?
    } else if a.continue_last {
        let folder = match &a.folder {
            Some(f) => f.clone(),
            None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        };
        store::latest(home, &folder)?
    } else {
        return Ok(None);
    };
    let records = transcript::read(&info.path)
        .map_err(|e| format!("The session {} can't be read: {e}", info.id))?;
    if a.model.is_none() {
        a.model = Some(info.meta.model.clone());
    }
    if a.folder.is_none() {
        let saved = PathBuf::from(&info.meta.cwd);
        a.folder = Some(saved.canonicalize().unwrap_or(saved));
    }
    let named = &info.meta.endpoint;
    if a.endpoint.is_none()
        && a.base_url.is_none()
        && !named.is_empty()
        && !named.contains([':', '/'])
        && named != "local"
    {
        a.endpoint = Some(named.clone());
    }
    Ok(Some((info, records)))
}

fn run_prompt(
    a: &Args,
    home: &std::path::Path,
    deps: &mut Deps,
    out: &mut dyn Write,
    err: &mut dyn Write,
    location: Option<(&Path, &Path)>,
) -> i32 {
    if a.trust && in_session(deps.env.as_ref()) {
        let _ = writeln!(err, "{SESSION_TRUST}");
        return DENIED;
    }
    let mut a = a.clone();
    let resumed = match resolve_resume(&mut a, home) {
        Ok(r) => r,
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    if let Err(m) = fill_defaults(&mut a, location) {
        let _ = writeln!(err, "{m}");
        return BAD_REQUEST;
    }
    let a = &a;
    let Some(model) = a.model.clone() else {
        let _ = writeln!(err, "--model is required.\n{USAGE}");
        return BAD_REQUEST;
    };
    let cwd = match &a.folder {
        Some(f) => f.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    if !cwd.is_dir() {
        let _ = writeln!(err, "{} is not a folder.", cwd.display());
        return BAD_REQUEST;
    }
    if a.prompt.is_none() && deps.terminal.is_none() {
        let _ = writeln!(
            err,
            "The terminal session needs a terminal: give -p <prompt> to run once.\n{USAGE}"
        );
        return BAD_REQUEST;
    }
    let sandbox = match Sandbox::new(
        &cwd,
        home,
        deps.env.as_ref(),
        location,
        Settings {
            added: &a.add_dirs,
            mode: a.mode,
            network: a.network,
            disabled: a.no_sandbox,
        },
    ) {
        Ok(sandbox) => sandbox,
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    if !sandbox::full_allowed(
        a.mode,
        sandbox.profile.is_some(),
        a.no_sandbox,
        deps.interactive,
    ) {
        let _ = writeln!(err, "{FULL_REQUIRES_SANDBOX}");
        return BAD_REQUEST;
    }
    if sandbox.profile.is_none() {
        let _ = writeln!(err, "{NO_SANDBOX}");
    }
    if a.mode == Mode::Full {
        let _ = writeln!(err, "Full mode.");
    }
    let provider = match open(a, deps, location) {
        Ok(p) => p,
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    let deadline = Deadline::start(a.prompt.as_ref().map(|_| a.timeout), &deps.cancel);
    let masker = Masker::of(&provider.endpoint().secrets());
    let mut terminal = None;
    let mut prompter: Option<Arc<TerminalPrompter>> = None;
    if a.prompt.is_none() {
        if let Some((input, output)) = deps.terminal.take() {
            let lines = Lines::spawn(input, deps.cancel.clone()).interactive(deps.interactive);
            let screen = Out::new(output);
            prompter = Some(Arc::new(
                TerminalPrompter::new(Box::new(lines.share()), Box::new(screen.clone()))
                    .with_drain(lines.drainer()),
            ));
            terminal = Some((lines, screen));
        }
    }
    if let Err(m) = trust::settle(home) {
        let _ = writeln!(err, "{m}");
        return FAILED;
    }
    let mut trusted = a.trust || trust::is_trusted(home, &cwd);
    let has_project_files = trust::has_project_files(&cwd, home);
    let may_ask = deps.interactive && !in_session(deps.env.as_ref());
    if !trusted && has_project_files && may_ask {
        if let Some(prompter) = prompter.as_deref() {
            match prompter.confirm_with_always(
                trust::QUESTION_TOOL,
                &trust::question_detail(&cwd),
                true,
            ) {
                Answer::Always => match trust::trust(home, &cwd) {
                    Ok(_) => trusted = true,
                    Err(m) => {
                        let _ = writeln!(err, "{m}");
                    }
                },
                Answer::Yes | Answer::Session => trusted = true,
                Answer::No => {}
            }
        }
    }
    let note_untrusted = !trusted && has_project_files;
    let rules = match Rules::load_for(
        home,
        &cwd,
        rules::user_home(deps.env.as_ref()).as_deref(),
        &a.rules,
        trusted,
    ) {
        Ok(rules) => rules,
        Err(reason) => {
            let _ = writeln!(err, "{}", crate::display::plain(&masker.mask(&reason)));
            return BAD_REQUEST;
        }
    };
    let local = provider.endpoint().is_local();
    let endpoint_name = provider.endpoint().name.clone();
    let endpoint_host = provider.endpoint().host();
    let mut tools = a.tools;
    let mut context = a.context;
    let mut printer = Printer::new(a.format, out, err);
    if a.probe {
        match probe(&provider, &model, &deps.cancel) {
            Ok(report) => {
                context = context.or(report.context);
                if report.tools_mode() == ToolsMode::Off && tools == ToolsMode::Auto {
                    tools = ToolsMode::Off;
                    printer.event(&crate::run::Event::Note {
                        kind: "tools_off",
                        text: "This model has no tool calling; tools are off.",
                    });
                }
            }
            Err(e) => {
                printer.error(&masker.mask(&e.to_string()));
                return deadline.finish(FAILED);
            }
        }
    } else if context.is_none()
        && (a.prompt.is_none() || (a.profile.is_none() && tools != ToolsMode::Off))
    {
        context = window_of(&provider, &model, &deps.cancel).map(|w| w.0);
    }
    let context = context.filter(|n| *n > 0);
    let window = context.unwrap_or(DEFAULT_CONTEXT);
    let profile = a
        .profile
        .unwrap_or_else(|| ToolProfile::for_window(context));
    if note_untrusted {
        printer.event(&crate::run::Event::Note {
            kind: "untrusted_folder",
            text: trust::NOTE,
        });
    }
    let found = if a.no_instructions {
        instructions::Instructions::default()
    } else {
        instructions::load_for(&cwd, home, trusted)
    };
    let skill_set = skills::load(
        &skills::Request {
            refuse_shared: a.no_shared_skills,
            home,
            folder: &cwd,
            data: location.map(|(data, _)| data),
            project: trusted,
        },
        deps.env.as_ref(),
        &profile.names(&Registry::standard()),
    );
    let started = now_ms();
    let (id, writer) = match &resumed {
        Some((info, _)) => (
            info.id.clone(),
            Writer::append_to(&info.path, masker.clone()),
        ),
        None => {
            let id = uuid_v4()
                .unwrap_or_else(|_| format!("s{}", now_ms()))
                .to_lowercase();
            let meta = Meta {
                id: id.clone(),
                cwd: cwd.display().to_string(),
                endpoint: endpoint_name,
                host: endpoint_host,
                api: "openai".into(),
                model: model.clone(),
                mode: a.mode.name().into(),
                network: a.network,
                sandbox: if sandbox.profile.is_some() {
                    "seatbelt"
                } else {
                    "none"
                }
                .into(),
                tool_calls: tools.name().into(),
                profile: profile.name().into(),
                parent: None,
                agent: env!("CARGO_PKG_VERSION").into(),
                instructions: found
                    .files
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect(),
            };
            let writer = Writer::create(home, meta, started, masker.clone());
            (id, writer)
        }
    };
    let _lease = crate::lease::Lease::acquire(home, &id);
    let writer = match writer {
        Ok(w) => Some(w),
        Err(e) => {
            printer.error(&format!(
                "The transcript couldn't be written ({e}); going on without one."
            ));
            None
        }
    };
    let mut registry = Registry::standard_with(skill_set.active.clone());
    let mut mcp_host = None;
    if tools != ToolsMode::Off
        && a.mcp != Some(false)
        && (profile == ToolProfile::Full || a.mcp == Some(true))
    {
        let (host, notes) = mcp::setup::open(mcp::setup::Setup {
            home,
            cwd: &cwd,
            trusted,
            add_dirs: &a.add_dirs,
            http: deps.http.clone(),
            cancel: deps.cancel.clone(),
            env: deps.env.as_ref(),
            flag: a.mcp_config.as_deref(),
            rules: &rules,
            prompter: prompter.as_deref().map(|p| p as &dyn Prompter),
            secret_program: None,
            vault: crate::mcp::vault::for_mcp(&deps.vault),
        });
        for note in notes {
            printer.error(&masker.mask(&note));
        }
        if let Some(host) = host {
            registry = registry.with_source(host.clone(), a.mcp == Some(true));
            mcp_host = Some(host);
        }
    }
    let interactive = a.prompt.is_none();
    let config = Config {
        model: model.clone(),
        system: {
            let system = instructions::system_prompt(SYSTEM_PROMPT, &found);
            if tools == ToolsMode::Off {
                system
            } else {
                skills::with_index(&system, &skill_set, profile == ToolProfile::Small, context)
            }
        },
        max_steps: a.max_turns,
        max_budget_tokens: a.budget,
        tools,
        window,
        source: if interactive { "terminal" } else { "oneshot" }.into(),
        context: format!("Folder: {}\nDate: {}", cwd.display(), date_of(started)),
    };
    let mut session = Session::new(
        &provider,
        &registry,
        config,
        cwd.clone(),
        writer,
        masker.clone(),
    )
    .with_sandbox(sandbox)
    .with_full_without_sandbox(a.no_sandbox && deps.interactive)
    .with_id(&id)
    .with_input(a.effort, profile, a.images, home, &deps.default_home)
    .with_skills(&skill_set.active);
    if let Some((_, records)) = &resumed {
        session.resume(records);
    }
    let Some(prompt) = a.prompt.clone() else {
        let (Some((mut lines, screen)), Some(prompter)) = (terminal, prompter) else {
            return BAD_REQUEST;
        };
        let mut session =
            session.with_permissions(Permissions::new(a.mode, Some(prompter)).with_rules(rules));
        let code = repl::run(&mut session, &registry, &mut lines, screen, &deps.cancel);
        if session.transcript_failed() {
            printer.error("The transcript couldn't be written to the end.");
        }
        if let Some(host) = &mcp_host {
            host.shutdown();
            for note in host.take_notes() {
                printer.error(&masker.mask(&note));
            }
        }
        printer.error(&format!(
            "Session {id}. Resume it with: notchling agent --resume {id}"
        ));
        return code;
    };
    let mut session = session.with_permissions(Permissions::headless(a.mode).with_rules(rules));
    printer.init(&id, &model);
    let outcome = session.run(&prompt, &deps.cancel, &mut |e| printer.event(&e));
    if let Some(host) = &mcp_host {
        host.shutdown();
        for note in host.take_notes() {
            printer.error(&masker.mask(&note));
        }
    }
    if session.transcript_failed() {
        printer.error("The transcript couldn't be written to the end.");
    }
    let price = match a.price {
        (Some(input), Some(output)) => Some(Price {
            input_per_million: input,
            output_per_million: output,
        }),
        _ => None,
    };
    let cost = cost_value(&outcome.usage, price, local);
    if let Some(e) = &outcome.error {
        printer.error(e);
    }
    printer.finish(result_value(&id, &outcome, cost));
    deadline.finish(match outcome.stop {
        Stop::Done if a.fail_on_deny && outcome.denied > 0 => DENIED,
        Stop::Done => OK,
        Stop::MaxSteps | Stop::Budget => LIMIT,
        Stop::Interrupted | Stop::Loop | Stop::Error => FAILED,
    })
}
