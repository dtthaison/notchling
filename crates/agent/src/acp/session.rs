use crate::catalog::{served_window, ToolsMode, DEFAULT_CONTEXT};
use crate::cli::{self, Args, Deps, SYSTEM_PROMPT};
use crate::instructions;
use crate::lease::Lease;
use crate::mcp;
use crate::model_options::Effort;
use crate::permission::{Mode, Prompter};
use crate::provider::openai::OpenAi;
use crate::provider::Provider;
use crate::rules::{self, Rules};
use crate::run::{now_ms, Config};
use crate::sandbox::{self, FULL_REQUIRES_SANDBOX};
use crate::sandbox_paths::{Sandbox, Settings};
use crate::secrets::Masker;
use crate::session_facts::{self, Facts};
use crate::skills;
use crate::store;
use crate::tool_profile::ToolProfile;
use crate::tools::Registry;
use crate::transcript::{self, date_of, Line, Meta, Record, Writer};
use notchling_engine::bridge::net::crypto::uuid_v4;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub(super) struct Start {
    pub cwd: Option<PathBuf>,
    pub load: Option<String>,
    pub meta: Value,
}

pub(super) struct Prepared {
    pub id: String,
    pub cwd: PathBuf,
    pub provider: Arc<OpenAi>,
    pub reviewer: Arc<dyn crate::auto_review::Reviewer>,
    pub review_log: Option<Arc<dyn crate::auto_review::ReviewLog>>,
    pub registry: Registry,
    pub config: Config,
    pub writer: Option<Writer>,
    pub masker: Masker,
    pub sandbox: Sandbox,
    pub mode: Mode,
    pub effort: Option<Effort>,
    pub profile: ToolProfile,
    pub network: crate::run::NetworkWaits,
    pub images: Option<bool>,
    pub skills: Vec<skills::Skill>,
    pub rules: Rules,
    pub records: Option<Vec<Record>>,
    pub models: Option<Vec<String>>,
    pub host: Option<Arc<mcp::host::Host>>,
    pub notes: Vec<String>,
    pub prompter: Arc<dyn Prompter>,
    pub default_home: PathBuf,
    pub home: PathBuf,
    pub _lease: Lease,
}

fn text(meta: &Value, key: &str) -> Option<String> {
    meta.get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

#[derive(Default)]
struct Saved {
    model: Option<String>,
    mode: Option<String>,
    network: Option<bool>,
    effort: Option<String>,
}

fn saved_config(records: &[Record]) -> Saved {
    let mut saved = Saved::default();
    for record in records {
        if let Line::Config {
            model,
            mode,
            network,
            effort,
        } = &record.line
        {
            saved.model = model.clone().or(saved.model);
            saved.mode = mode.clone().or(saved.mode);
            saved.network = network.or(saved.network);
            saved.effort = effort.clone().or(saved.effort);
        }
    }
    saved
}

fn from_saved_name(endpoint: &str) -> Option<String> {
    (!endpoint.is_empty() && !endpoint.contains([':', '/']) && endpoint != "local")
        .then(|| endpoint.to_string())
}

pub(super) type Asker<'a> = &'a dyn Fn(&str, &Masker) -> Arc<dyn Prompter>;

pub(super) fn prepare(
    deps: &mut Deps,
    args: &Args,
    home: &Path,
    location: Option<(&Path, &Path)>,
    start: &Start,
    asker: Asker,
) -> Result<Prepared, String> {
    let mut a = args.clone();
    let found = match &start.load {
        Some(id) => Some(store::find(home, id)?),
        None => None,
    };
    let id = match &found {
        Some(info) => info.id.clone(),
        None => uuid_v4()
            .unwrap_or_else(|_| format!("s{}", now_ms()))
            .to_lowercase(),
    };
    let lease = Lease::acquire(home, &id)
        .ok_or_else(|| format!("The session {id} is open somewhere else."))?;
    let mut resumed = None;
    if let Some(info) = found {
        let records = transcript::read(&info.path)
            .map_err(|e| format!("The session {} can't be read: {e}", info.id))?;
        resumed = Some((info, records));
    }
    let saved = resumed
        .as_ref()
        .map(|(_, records)| saved_config(records))
        .unwrap_or_default();
    let model = text(&start.meta, "model")
        .or(saved.model)
        .or_else(|| resumed.as_ref().map(|(i, _)| i.meta.model.clone()))
        .or_else(|| a.model.clone())
        .ok_or("session/new needs _meta.model.")?;
    let mode = match text(&start.meta, "mode").or(saved.mode) {
        Some(name) => Mode::parse(&name)?,
        None => match &resumed {
            Some((info, _)) => Mode::parse(&info.meta.mode).unwrap_or(a.mode),
            None => a.mode,
        },
    };
    let network = match start.meta.get("network").and_then(Value::as_bool) {
        Some(on) => on,
        None => saved
            .network
            .or_else(|| resumed.as_ref().map(|(i, _)| i.meta.network))
            .unwrap_or(a.network),
    };
    let effort = match text(&start.meta, "effort").or(saved.effort) {
        Some(level) => Some(Effort::parse(&level)?),
        None => a.effort,
    };
    if let Some(name) = text(&start.meta, "endpoint") {
        a.endpoint = Some(name);
        a.base_url = None;
    } else if a.endpoint.is_none() && a.base_url.is_none() {
        a.endpoint = resumed
            .as_ref()
            .and_then(|(i, _)| from_saved_name(&i.meta.endpoint));
    }
    let cwd = start
        .cwd
        .clone()
        .or_else(|| resumed.as_ref().map(|(i, _)| PathBuf::from(&i.meta.cwd)))
        .ok_or("session/new needs cwd.")?;
    a.folder = Some(cwd.clone());
    a.mode = mode;
    a.network = network;
    a.model = Some(model.clone());
    if !cwd.is_dir() {
        return Err(format!("{} is not a folder.", cwd.display()));
    }
    let mut sandbox = Sandbox::new(
        &cwd,
        home,
        deps.env.as_ref(),
        location,
        Settings {
            added: &a.add_dirs,
            mode,
            network,
            disabled: a.no_sandbox,
            probe: true,
        },
    )?;
    if !sandbox::full_allowed(mode, sandbox.profile.is_some(), a.no_sandbox, false) {
        return Err(FULL_REQUIRES_SANDBOX.to_string());
    }
    let provider = Arc::new(cli::open(&a, deps, location)?);
    let reviewer =
        crate::auto_reviewer::for_run(&a, home, deps, location, provider.clone(), &model)
            .map_err(|m| notchling_locale::delegate::agent_reviewer_error(&m))?;
    let masker = crate::endpoint_open::masker(&provider, deps.vault.as_deref());
    let prompter = asker(&id, &masker);
    let trusted = a.trust || crate::trust::is_trusted(home, &cwd);
    let mut rules = Rules::load_for(
        home,
        &cwd,
        rules::user_home(deps.env.as_ref()).as_deref(),
        &a.rules,
        trusted,
    )
    .map_err(|reason| crate::display::plain(&masker.mask(&reason)))?;
    let unenforced = sandbox.enforce(&mut rules, &deps.cancel);
    let listed = provider.models(&deps.cancel).ok();
    let context = start
        .meta
        .get("context")
        .and_then(Value::as_u64)
        .or(a.context)
        .or_else(|| {
            listed
                .as_ref()?
                .iter()
                .find(|m| m.id == model)
                .and_then(|m| m.context)
        })
        .or_else(|| served_window(&*provider, &model, &deps.cancel).map(|w| w.0))
        .filter(|n| *n > 0);
    if deps.cancel.load(Ordering::SeqCst) {
        return Err("The client went away.".to_string());
    }
    let window = context.unwrap_or(DEFAULT_CONTEXT);
    let tools = a.tools;
    let profile = a
        .profile
        .unwrap_or_else(|| ToolProfile::for_window(context));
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
    let writer = match &resumed {
        Some((info, _)) => Writer::append_to(&info.path, masker.clone()),
        None => {
            let meta = Meta {
                id: id.clone(),
                cwd: cwd.display().to_string(),
                endpoint: provider.endpoint().name.clone(),
                host: provider.endpoint().host(),
                api: "openai".into(),
                model: model.clone(),
                mode: mode.name().into(),
                network,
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
    let writer = writer.map_err(|e| format!("The transcript couldn't be written: {e}"))?;
    let mut registry = Registry::standard_with(skill_set.active.clone());
    let mut host = None;
    let mut notes: Vec<String> = unenforced.iter().map(|n| masker.mask(n)).collect();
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
            add_dirs: &a.add_dirs,
            http: deps.http.clone(),
            cancel: deps.cancel.clone(),
            env: deps.env.as_ref(),
            flag: a.mcp_config.as_deref(),
            rules: &rules,
            prompter: Some(prompter.as_ref()),
            secret_program: None,
            vault: crate::mcp::vault::for_mcp(&deps.vault),
            trusted,
        });
        notes.extend(opened.notes.iter().map(|n| masker.mask(n)));
        facts.mcp = true;
        facts.servers = opened.servers;
        if let Some(opened) = opened.host {
            registry = registry.with_source(opened.clone(), a.mcp == Some(true));
            host = Some(opened);
        }
    }
    let config = Config {
        model,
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
        source: "acp".into(),
        context: session_facts::context(&cwd, &date_of(started), &facts),
    };
    let review_log = deps.vault.as_ref().and_then(|v| v.review_log(&id));
    Ok(Prepared {
        id,
        cwd,
        provider,
        reviewer,
        review_log,
        registry,
        config,
        writer: Some(writer),
        masker,
        sandbox,
        mode,
        effort,
        profile,
        network: crate::run::NetworkWaits::from_settings(location.map(|(data, _)| data)),
        images: a.images,
        skills: skill_set.active,
        rules,
        records: resumed.map(|(_, records)| records),
        models: listed.map(|list| list.into_iter().map(|m| m.id).collect()),
        host,
        notes,
        prompter,
        default_home: deps.default_home.clone(),
        home: home.to_path_buf(),
        _lease: lease,
    })
}
