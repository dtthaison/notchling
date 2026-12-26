use crate::catalog::{probe, window_in, ToolsMode, DEFAULT_CONTEXT};
use crate::cli::*;
use crate::instructions;
use crate::lease::Lease;
use crate::mcp;
use crate::output::{agent_value, cost_value, result_value, Format, Price, Printer};
use crate::permission::{Answer, Mode, Permissions, Prompter, TerminalPrompter};
use crate::prompt_deadline::Deadline;
use crate::repl::{self, Lines, Out};
use crate::rules::{self, Rules};
use crate::run::{now_ms, Config, Session, Stop};
use crate::sandbox::{self, FULL_REQUIRES_SANDBOX, NO_SANDBOX};
use crate::sandbox_paths::{Sandbox, Settings};
use crate::secrets::Env;
use crate::session_facts::{self, Facts};
use crate::skills;
use crate::store;
use crate::tool_profile::ToolProfile;
use crate::tools::Registry;
use crate::transcript::{self, date_of, Meta, Writer};
use crate::trust;
use notchling_engine::bridge::net::crypto::uuid_v4;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) fn card_ask(
    a: &Args,
    vault: Option<&Arc<dyn crate::mcp::vault::Vault>>,
    cancel: &Arc<std::sync::atomic::AtomicBool>,
) -> Option<crate::ask_card::CardAsk> {
    if a.fail_on_deny {
        return None;
    }
    let cards = vault?.cards()?;
    Some(crate::ask_card::CardAsk {
        cards,
        limit: std::time::Duration::from_secs(a.ask_timeout),
        cancel: cancel.clone(),
    })
}

pub(crate) fn run_sessions(a: &Args, home: &std::path::Path, out: &mut dyn Write) -> i32 {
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

pub(crate) fn in_session(env: &dyn Env) -> bool {
    env.get(trust::SESSION_ENV).is_some_and(|v| !v.is_empty())
}

pub(crate) fn run_trust(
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

pub(crate) fn run_skills(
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

const HELD: &str = "That session is running somewhere else, so it can't be used here.";

type Resumed = (store::Info, Vec<transcript::Record>, Lease);

pub(crate) fn resumed(a: &Args, home: &std::path::Path) -> Result<Option<store::Info>, String> {
    if let Some(id) = &a.resume {
        return store::find(home, id).map(Some);
    }
    if !a.continue_last {
        return Ok(None);
    }
    let folder = match &a.folder {
        Some(f) => f.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    store::latest(home, &folder).map(Some)
}

pub(crate) fn resolve_resume(
    a: &mut Args,
    home: &std::path::Path,
) -> Result<Option<Resumed>, (i32, String)> {
    let bad = |m: String| (BAD_REQUEST, m);
    let Some(found) = resumed(a, home).map_err(bad)? else {
        return Ok(None);
    };
    let again = || store::find(home, &found.id);
    let held = Lease::acquire_for(home, &found.id, again).ok_or((FAILED, HELD.to_string()))?;
    let (lease, info) = held.map_err(bad)?;
    let records = transcript::read(&info.path)
        .map_err(|e| bad(format!("The session {} can't be read: {e}", info.id)))?;
    take_up(a, &info);
    Ok(Some((info, records, lease)))
}

pub(crate) fn take_up(a: &mut Args, info: &store::Info) {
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
}

pub(crate) fn run_prompt(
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
    let (resumed, held) = match resolve_resume(&mut a, home) {
        Ok(Some((info, records, lease))) => (Some((info, records)), Some(lease)),
        Ok(None) => (None, None),
        Err((FAILED, m)) => {
            Printer::new(a.format, out, err).error(&m);
            return FAILED;
        }
        Err((code, m)) => {
            let _ = writeln!(err, "{m}");
            return code;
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
    let mut sandbox = match Sandbox::new(
        &cwd,
        home,
        deps.env.as_ref(),
        location,
        Settings {
            added: &a.add_dirs,
            mode: a.mode,
            network: a.network,
            disabled: a.no_sandbox,
            probe: !a.isolated,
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
        sandbox.profile.is_some() || a.isolated,
        a.no_sandbox,
        deps.interactive,
    ) {
        let _ = writeln!(err, "{FULL_REQUIRES_SANDBOX}");
        return BAD_REQUEST;
    }
    if sandbox.profile.is_none() && !a.isolated {
        let _ = writeln!(err, "{NO_SANDBOX}");
    }
    if a.mode == Mode::Full {
        let _ = writeln!(err, "Full mode.");
    }
    if a.mode == Mode::Auto {
        let _ = writeln!(
            err,
            "Auto mode: a reviewer model decides calls that would ask."
        );
    }
    let provider = match open(a, deps, location) {
        Ok(p) => Arc::new(p),
        Err(m) => {
            let _ = writeln!(err, "{m}");
            return BAD_REQUEST;
        }
    };
    let reviewer =
        match crate::auto_reviewer::for_run(a, home, deps, location, provider.clone(), &model) {
            Ok(reviewer) => reviewer,
            Err(m) => {
                let _ = writeln!(
                    err,
                    "{}",
                    notchling_locale::delegate::agent_reviewer_error(&m)
                );
                return BAD_REQUEST;
            }
        };
    let deadline = Deadline::start(a.prompt.as_ref().map(|_| a.timeout), &deps.cancel);
    let masker = crate::endpoint_open::masker(&provider, deps.vault.as_deref());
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
                Answer::No | Answer::Unanswered => {}
            }
        }
    }
    let note_untrusted = !trusted && has_project_files;
    let mut rules = match Rules::load_for(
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
    if let Some(note) = sandbox.enforce(&mut rules, &deps.cancel) {
        let _ = writeln!(err, "{}", masker.mask(&note));
    }
    let local = provider.endpoint().is_local();
    let endpoint_name = provider.endpoint().name.clone();
    let endpoint_host = provider.endpoint().host();
    let mut tools = a.tools;
    let mut context = a.context;
    let mut names: Option<Vec<String>> = None;
    let mut printer = Printer::new(a.format, out, err);
    if a.probe {
        match probe(&*provider, &model, &deps.cancel) {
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
                return deadline.finish(provider.failed_exit());
            }
        }
    } else if context.is_none()
        && (a.prompt.is_none() || (a.profile.is_none() && tools != ToolsMode::Off))
    {
        let listed = crate::provider::Provider::models(&*provider, &deps.cancel).ok();
        context = listed
            .as_deref()
            .and_then(|list| window_in(list, &*provider, &model, &deps.cancel))
            .map(|w| w.0);
        names = listed.map(|list| list.into_iter().map(|m| m.id).collect());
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
        instructions::load_for(&cwd, home, trusted, &|path| {
            rules.denies_read(path, &masker)
        })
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
    let id = match &resumed {
        Some((info, _)) => info.id.clone(),
        None => uuid_v4()
            .unwrap_or_else(|_| format!("s{}", now_ms()))
            .to_lowercase(),
    };
    let Some(_lease) = held.or_else(|| Lease::acquire(home, &id)) else {
        printer.error(HELD);
        return deadline.finish(FAILED);
    };
    let writer = match &resumed {
        Some((info, _)) => Writer::append_to(&info.path, masker.clone()),
        None => {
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
            Writer::create(home, meta, started, masker.clone())
        }
    };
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
    let mut facts = Facts {
        sandbox: tools != ToolsMode::Off && sandbox.profile.is_some(),
        network: !sandbox.offline(),
        small: profile == ToolProfile::Small,
        ..Facts::default()
    };
    if tools != ToolsMode::Off
        && a.mcp != Some(false)
        && (profile == ToolProfile::Full || a.mcp == Some(true))
    {
        let opened = mcp::setup::open(mcp::setup::Setup {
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
        for note in opened.notes {
            printer.error(&masker.mask(&note));
        }
        facts.mcp = true;
        facts.servers = opened.servers;
        if let Some(host) = opened.host {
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
        context: session_facts::context(&cwd, &date_of(started), &facts),
    };
    let mut session = Session::new(
        &*provider,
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
    .with_skills(&skill_set.active)
    .with_isolated(a.isolated)
    .with_network_waits(crate::run::NetworkWaits::from_settings(
        location.map(|(data, _)| data),
    ));
    if let Some((_, records)) = &resumed {
        session.resume(records);
    }
    let review_log = deps.vault.as_ref().and_then(|v| v.review_log(&id));
    let Some(prompt) = a.prompt.clone() else {
        let (Some((mut lines, screen)), Some(prompter)) = (terminal, prompter) else {
            return BAD_REQUEST;
        };
        let prompter: Arc<dyn Prompter> = prompter;
        if let Some(names) = names {
            session.mailbox().set_models(names);
        }
        #[cfg(unix)]
        let (attach, prompter) = {
            let note_out = screen.clone();
            let attach = Some(&_lease).and_then(|_| {
                crate::acp::Attach::open(
                    crate::acp::Wiring {
                        home,
                        session: &session,
                        window,
                        masker: &masker,
                        records: resumed.as_ref().map(|(_, records)| records.as_slice()),
                        mode: a.mode,
                        cancel: deps.cancel.clone(),
                        halt: lines.halt(),
                        terminal: prompter.clone(),
                        hush: lines.hush(),
                        note: Box::new(move |text| {
                            let mut out = note_out.clone();
                            let _ = writeln!(out, "\n{text}");
                        }),
                    },
                    &id,
                )
            });
            match attach {
                Some((attach, joint)) => (Some(attach), joint),
                None => (None, prompter),
            }
        };
        let mut session = session
            .with_turn_gate(Arc::new(crate::run::PrompterGate(prompter.clone())))
            .with_permissions(
                Permissions::new(a.mode, Some(prompter))
                    .with_rules(rules)
                    .with_reviewer(reviewer)
                    .with_review_log_opt(review_log),
            );
        #[cfg(unix)]
        let remote: Option<&dyn repl::Remote> = attach.as_ref().map(|a| a as &dyn repl::Remote);
        #[cfg(not(unix))]
        let remote: Option<&dyn repl::Remote> = None;
        let code = repl::run(
            &mut session,
            &registry,
            &mut lines,
            screen,
            &deps.cancel,
            remote,
        );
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
    let mut permissions = Permissions::headless(a.mode)
        .with_rules(rules)
        .with_reviewer(reviewer)
        .with_review_log_opt(review_log);
    if let Some(card) = card_ask(a, deps.vault.as_ref(), &deps.cancel) {
        permissions = permissions.with_cards(card);
    }
    let mut session = session.with_permissions(permissions);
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
    let mut result = result_value(&id, &outcome, cost);
    result["agent"] = agent_value(
        session.mode().name(),
        session.review_tally(),
        session.reviewer_model().as_deref(),
    );
    printer.finish(result);
    deadline.finish(match outcome.stop {
        Stop::Done if a.fail_on_deny && outcome.denied > 0 => DENIED,
        Stop::Done => OK,
        Stop::MaxSteps | Stop::Budget => LIMIT,
        Stop::Error => provider.failed_exit(),
        Stop::Interrupted | Stop::Loop => FAILED,
    })
}
