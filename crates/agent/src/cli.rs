use crate::catalog::{probe, ToolsMode};
use crate::cli_run::{run_prompt, run_sessions, run_skills, run_trust};
use crate::defaults::{self, Defaults};
use crate::endpoint::Endpoint;
use crate::mcp;
use crate::model_options::Effort;
use crate::output::Format;
use crate::permission::Mode;
use crate::provider::openai::OpenAi;
use crate::repl::{Input, Output};
use crate::rules;
use crate::run::MAX_STEPS;
use crate::secrets::Env;
use crate::tool_profile::ToolProfile;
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

pub const USAGE: &str = "usage:\n  notchling agent [<folder>] -p <prompt> (--endpoint <name> | --base-url <url>) --model <model>\n      [--allow-http] [--output-format text|json|stream-json] [--json] [--max-turns <n>]\n      [--max-budget-tokens <n>] [--timeout <seconds>] [--fail-on-deny] [--ask-timeout <seconds>] [--tools auto|native|off] [--tools full|small]\n      [--effort low|medium|high|off] [--images on|off] [--context <tokens>]\n      [--probe] [--mode plan|ask|edits|full|auto] [--reviewer-endpoint <name>] [--reviewer-model <model>] [--home <folder>] [--price-input <usd per million>] [--price-output <usd per million>]\n      [--resume <session> | --continue] [--no-instructions] [--isolated] [--network] [--add-dir <folder>] [--no-sandbox]\n      [--allow <rule>] [--deny <rule>] [--mcp on|off] [--no-mcp] [--mcp-config <file>] [--trust]\n  notchling agent [<folder>] (--endpoint <name> | --base-url <url>) --model <model>   (the terminal session: /help, /exit)\n  notchling agent sessions [<folder>] [--json] [--home <folder>]\n  notchling agent rules [<folder>] [--json] [--home <folder>] [--allow <rule>] [--deny <rule>] [--trust]\n  notchling agent skills [<folder>] [--json] [--home <folder>] [--tools full|small] [--no-shared-skills] [--trust]\n  notchling agent trust [<folder>] [--json] [--home <folder>]\n  notchling agent probe (--endpoint <name> | --base-url <url>) --model <model> [--allow-http] [--context <tokens>] [--json]\n  notchling agent endpoint add|update|remove|list|test ...   (see: notchling agent endpoint)\n  notchling agent mcp list|add|remove|import ...   (see: notchling agent mcp)\n  notchling agent acp [--home <folder>] [--endpoint <name> | --base-url <url>] [--allow-http] [--no-sandbox] [--allow <rule>] [--deny <rule>]   (the Agent Client Protocol on stdin and stdout, for Notchling)\n  notchling agent home [--home <folder>]";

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
    pub ask_timeout: u64,
    pub tools: ToolsMode,
    pub profile: Option<ToolProfile>,
    pub effort: Option<Effort>,
    pub images: Option<bool>,
    pub context: Option<u64>,
    pub mode: Mode,
    pub mode_set: bool,
    pub reviewer: crate::auto_reviewer::Choice,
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
    pub isolated: bool,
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
        ask_timeout: crate::ask_card::TIMEOUT_DEFAULT,
        tools: ToolsMode::Auto,
        profile: None,
        effort: None,
        images: None,
        context: None,
        mode: Mode::Ask,
        mode_set: false,
        reviewer: crate::auto_reviewer::Choice::default(),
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
        isolated: false,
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
            "--ask-timeout" => {
                a.ask_timeout = crate::ask_card::parse_timeout(&value("--ask-timeout")?)?
            }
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
            "--reviewer-endpoint" => a.reviewer.endpoint = Some(value("--reviewer-endpoint")?),
            "--reviewer-model" => a.reviewer.model = Some(value("--reviewer-model")?),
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
            "--isolated" => a.isolated = true,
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
    if a.isolated
        && (a.command != Command::Prompt
            || a.prompt.is_none()
            || a.probe
            || a.tools != ToolsMode::Off
            || a.resume.is_some()
            || a.continue_last)
    {
        return Err("--isolated is for one prompt with --tools off and a new session.".into());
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

pub(crate) fn fill_defaults(a: &mut Args, location: Option<(&Path, &Path)>) -> Result<(), String> {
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
            provider.failed_exit()
        }
    }
}
