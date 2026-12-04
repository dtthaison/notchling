use crate::catalog::{probe, ToolsMode, DEFAULT_CONTEXT};
use crate::endpoint::Endpoint;
use crate::output::{cost_value, result_value, Format, Price, Printer};
use crate::permission::{Mode, Permissions};
use crate::provider::openai::OpenAi;
use crate::run::{now_ms, Config, Session, Stop, MAX_STEPS};
use crate::secrets::{Env, Masker};
use crate::tools::Registry;
use crate::transcript::{date_of, Meta, Writer};
use notchling_engine::bridge::net::crypto::uuid_v4;
use notchling_engine::providers::http_stream::HttpStream;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const OK: i32 = 0;
pub const FAILED: i32 = 1;
pub const BAD_REQUEST: i32 = 2;
pub const DENIED: i32 = 5;
pub const LIMIT: i32 = 7;
pub const TIMED_OUT: i32 = 124;

pub const SYSTEM_PROMPT: &str = "You are Notchling Agent, a coding assistant that runs in the user's terminal. Answer briefly and plainly, and say when you are unsure.";

pub const USAGE: &str = "usage:\n  notchling agent [<folder>] -p <prompt> (--endpoint <vault entry> | --base-url <url>) --model <model>\n      [--allow-http] [--output-format text|json|stream-json] [--json] [--max-turns <n>]\n      [--max-budget-tokens <n>] [--timeout <seconds>] [--fail-on-deny] [--tools auto|native|off]\n      [--probe] [--mode ask|plan] [--home <folder>] [--price-input <usd per million>] [--price-output <usd per million>]\n  notchling agent probe (--endpoint <vault entry> | --base-url <url>) --model <model> [--allow-http] [--json]\n  notchling agent home [--home <folder>]";

pub struct Deps {
    pub env: Box<dyn Env>,
    pub http: Arc<dyn HttpStream>,
    pub cancel: Arc<AtomicBool>,
    pub default_home: PathBuf,
    pub retry: Option<Vec<Duration>>,
}

#[derive(Debug, PartialEq)]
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
    pub mode: Mode,
    pub probe: bool,
    pub home: Option<PathBuf>,
    pub price: (Option<f64>, Option<f64>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Prompt,
    Probe,
    Home,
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
        mode: Mode::Ask,
        probe: false,
        home: None,
        price: (None, None),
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
                a.tools = ToolsMode::parse(&v).ok_or("--tools takes auto, native or off")?;
            }
            "--mode" => a.mode = Mode::parse(&value("--mode")?)?,
            "--probe" => a.probe = true,
            "--home" => a.home = Some(PathBuf::from(value("--home")?)),
            "--price-input" => a.price.0 = Some(price("--price-input", value("--price-input")?)?),
            "--price-output" => {
                a.price.1 = Some(price("--price-output", value("--price-output")?)?)
            }
            other if other.starts_with('-') => return Err(format!("unknown argument: {other}")),
            folder => {
                if a.folder.is_some() || a.command != Command::Prompt {
                    return Err(format!("unexpected argument: {folder}"));
                }
                a.folder = Some(PathBuf::from(folder));
            }
        }
    }
    if json {
        a.format = Format::Json;
    }
    if a.command == Command::Prompt && a.max_turns == 0 {
        return Err("--max-turns needs at least 1".into());
    }
    Ok(a)
}

pub fn run(args: &[String], deps: &mut Deps, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parsed = match parse(args) {
        Ok(a) => a,
        Err(m) => {
            let _ = writeln!(err, "{m}\n{USAGE}");
            return BAD_REQUEST;
        }
    };
    let home = deps
        .env
        .get("NOTCHLING_AGENT_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| parsed.home.clone())
        .unwrap_or_else(|| deps.default_home.clone());
    match parsed.command {
        Command::Home => {
            let _ = writeln!(out, "{}", home.display());
            OK
        }
        Command::Probe => run_probe(&parsed, deps, out, err),
        Command::Prompt => run_prompt(&parsed, &home, deps, out, err),
    }
}

fn open(a: &Args, deps: &mut Deps) -> Result<OpenAi, String> {
    let endpoint = match (&a.endpoint, &a.base_url) {
        (Some(_), Some(_)) => return Err("Use --endpoint or --base-url, not both.".into()),
        (Some(name), None) => Endpoint::from_vault(name, deps.env.as_mut(), a.allow_http)?,
        (None, Some(url)) => Endpoint::keyless(url)?,
        (None, None) => {
            return Err("Name an endpoint: --endpoint <Vault entry> or --base-url <url>.".into())
        }
    };
    let mut provider = OpenAi::new(endpoint, deps.http.clone());
    if let Some(delays) = &deps.retry {
        provider = provider.with_retry(delays.clone());
    }
    Ok(provider)
}

fn run_probe(a: &Args, deps: &mut Deps, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let Some(model) = a.model.clone() else {
        let _ = writeln!(err, "--model is required.\n{USAGE}");
        return BAD_REQUEST;
    };
    let provider = match open(a, deps) {
        Ok(p) => p,
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    match probe(&provider, &model, &deps.cancel) {
        Ok(report) => {
            if a.format == Format::Json {
                let _ = writeln!(out, "{}", report.to_json());
            } else {
                let _ = writeln!(out, "{}: tools {}", report.model, report.tools.name());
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

fn run_prompt(
    a: &Args,
    home: &std::path::Path,
    deps: &mut Deps,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let (Some(prompt), Some(model)) = (a.prompt.clone(), a.model.clone()) else {
        let _ = writeln!(
            err,
            "The terminal session isn't built yet: give -p <prompt> and --model.\n{USAGE}"
        );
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
    let provider = match open(a, deps) {
        Ok(p) => p,
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    let masker = Masker::of(&provider.endpoint().secrets());
    let local = provider.endpoint().is_local();
    let endpoint_name = provider.endpoint().name.clone();
    let mut tools = a.tools;
    let mut printer = Printer::new(a.format, out, err);
    if a.probe {
        match probe(&provider, &model, &deps.cancel) {
            Ok(report) => {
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
                return FAILED;
            }
        }
    }
    let id = uuid_v4()
        .unwrap_or_else(|_| format!("s{}", now_ms()))
        .to_lowercase();
    let started = now_ms();
    let meta = Meta {
        id: id.clone(),
        cwd: cwd.display().to_string(),
        endpoint: endpoint_name,
        api: "openai".into(),
        model: model.clone(),
        mode: a.mode.name().into(),
        network: false,
        sandbox: "none".into(),
        tool_calls: tools.name().into(),
        profile: "full".into(),
        parent: None,
        agent: env!("CARGO_PKG_VERSION").into(),
    };
    let writer = match Writer::create(home, meta, started, masker.clone()) {
        Ok(w) => Some(w),
        Err(e) => {
            printer.error(&format!(
                "The transcript couldn't be written ({e}); going on without one."
            ));
            None
        }
    };
    let registry = Registry::standard();
    let config = Config {
        model: model.clone(),
        system: SYSTEM_PROMPT.into(),
        max_steps: a.max_turns,
        max_budget_tokens: a.budget,
        tools,
        window: DEFAULT_CONTEXT,
        source: "oneshot".into(),
        context: format!("Folder: {}\nDate: {}", cwd.display(), date_of(started)),
    };
    let mut session = Session::new(&provider, &registry, config, cwd, writer, masker.clone())
        .with_permissions(Permissions::headless(a.mode))
        .with_id(&id);
    printer.init(&id, &model);
    let timed_out = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let (timed_out, finished, cancel) =
            (timed_out.clone(), finished.clone(), deps.cancel.clone());
        let deadline = Instant::now() + Duration::from_secs(a.timeout);
        std::thread::spawn(move || {
            while !finished.load(Ordering::SeqCst) {
                if Instant::now() >= deadline {
                    timed_out.store(true, Ordering::SeqCst);
                    cancel.store(true, Ordering::SeqCst);
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        })
    };
    let outcome = session.run(&prompt, &deps.cancel, &mut |e| printer.event(&e));
    finished.store(true, Ordering::SeqCst);
    let _ = watchdog.join();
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
    if timed_out.load(Ordering::SeqCst) {
        return TIMED_OUT;
    }
    match outcome.stop {
        Stop::Done if a.fail_on_deny && outcome.denied > 0 => DENIED,
        Stop::Done => OK,
        Stop::MaxSteps | Stop::Budget => LIMIT,
        Stop::Interrupted | Stop::Loop | Stop::Error => FAILED,
    }
}
