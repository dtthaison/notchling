use super::{
    bad, check_listed, message_of, text_of, tool_word, word_ok, Action, Runner, SessionAsks,
    START_USAGE,
};
use crate::agent_launch::check_pick;
use crate::codex_ops::{OwnerRefusal, Owners};
use crate::session_children::Child;
use notchling_engine::accounts::ids::is_hex_id;
use notchling_engine::consent::Consent;
use notchling_engine::contract::session_start::{
    self, Asks, FolderTrust, Models, Network, Part, Start, StartError, StartHost,
};
use notchling_engine::contract::Tool;
use notchling_local_api::{ApiError, Caller, ErrorCode};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const DEFAULT_TOOL: &str = "claude";
const DEFAULTS: &str = "defaults";
const WHEN_ALLOWED: &str = "networkWhenAllowed";
const READS_WHEN_ALLOWED: &str = "networkReadsWhenAllowed";
const NOT_STARTED: &str = "the session didn't start";

struct Hands<'a>(&'a Runner);

impl StartHost for Hands<'_> {
    fn run(&self, op: &str, args: &Value) -> Result<Value, StartError> {
        (self.0)(op, args)
            .map_err(|e| StartError::Host(serde_json::to_value(e).unwrap_or(Value::Null)))
    }
}

fn not_started() -> ApiError {
    ApiError::new(ErrorCode::Failed, NOT_STARTED)
}

fn refused(e: StartError) -> ApiError {
    match e {
        StartError::Usage(why) => bad(why).with_reason("usage"),
        StartError::Host(said) => serde_json::from_value(said).unwrap_or_else(|_| not_started()),
        StartError::NoSession => not_started(),
    }
}

fn tool_of(change: &Value) -> Option<Tool> {
    change["tool"].as_str().and_then(Tool::parse)
}

fn network_of(change: &Value) -> Network {
    if change[WHEN_ALLOWED] == json!(true) {
        Network::WhenAllowed
    } else if change[READS_WHEN_ALLOWED] == json!(true) {
        Network::ReadsWhenAllowed
    } else if change["network"] == json!(false) {
        Network::Closed
    } else {
        Network::Open
    }
}

fn asked(args: &Value, folder: &str, models: Models) -> Result<Start, ApiError> {
    let word = |part: Part| match args.get(part.key()) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if models == Models::OfEndpoint || word_ok(s) => Ok(Some(s.clone())),
        _ => Err(bad(START_USAGE)),
    };
    let message = match args.get(Part::Message.key()) {
        None | Some(Value::Null) => None,
        Some(_) => Some(message_of(args, Part::Message.key(), START_USAGE)?),
    };
    let terminal = match args.get(Part::Terminal.key()) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(on)) => *on,
        _ => return Err(bad(START_USAGE)),
    };
    Ok(Start {
        folder: folder.to_string(),
        message,
        model: word(Part::Model)?,
        effort: word(Part::Effort)?,
        mode: word(Part::Mode)?,
        endpoint: word(Part::Endpoint)?,
        terminal,
        account: word(Part::Account)?,
        trusts: false,
    })
}

impl SessionAsks {
    pub(super) fn start(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate(args)?;
        let folder = text_of(args, "folder", START_USAGE)?;
        if !folder.starts_with('/') || folder.contains('\0') {
            return Err(bad(START_USAGE));
        }
        let word = args.get("tool").and_then(Value::as_str);
        let tool = tool_word(word.unwrap_or(DEFAULT_TOOL))
            .and_then(Tool::parse)
            .ok_or_else(|| bad(START_USAGE))?;
        let starter = session_start::of(tool);
        let real = self.dir.real_folder(folder);
        let folder = real.as_deref().unwrap_or(folder);
        let start = asked(args, folder, starter.models())?;
        if let Some(why) = session_start::misfit(starter, &start) {
            return Err(bad(why).with_reason("usage"));
        }
        let mut listed = true;
        let pick = if starter.models() == Models::OfEndpoint {
            let named = |name: &str| self.dir.endpoint(name);
            Some(check_pick(args, false, &self.dir.agent_defaults(), named)?)
        } else {
            let (model, effort) = (start.model.as_deref(), start.effort.as_deref());
            listed = check_listed(self.dir.as_ref(), tool, model, effort)?;
            None
        };
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, folder)?;
        let account_label = match start.account.as_deref() {
            None => None,
            Some(account) if !is_hex_id(account, "acct-") => {
                return Err(bad(START_USAGE).with_reason("usage"));
            }
            Some(account) => match self.dir.start_account(tool, account) {
                Some(info) => {
                    Owners {
                        session: Some(organization.as_str()),
                        target: info.organization.as_deref(),
                        following_active: false,
                        account_gone: false,
                    }
                    .check()
                    .map_err(|refusal| match refusal {
                        OwnerRefusal::Other => ApiError::new(
                            ErrorCode::Forbidden,
                            "That account is in another organization.",
                        )
                        .with_reason("other_organization"),
                        OwnerRefusal::Unknown => ApiError::new(
                            ErrorCode::Forbidden,
                            "Notchling can't tell which organization that account belongs to.",
                        )
                        .with_reason("unknown_owner"),
                    })?;
                    Some(info.label)
                }
                None => None,
            },
        };
        if real.is_none() {
            return Err(bad("That folder doesn't exist.").with_reason("bad_value"));
        }
        let trust = starter.folder_trust();
        let untrusted = trust != FolderTrust::NotAsked && !self.dir.trusted(tool.name(), folder);
        let trusts = untrusted && trust == FolderTrust::GivenOnYes;
        let mut change = json!({
            "action": Action::Start.word(), "tool": tool.name(), "folder": folder, "name": folder,
            "model": start.model, "message": start.message, "organization": organization,
            "trusts": trusts,
        });
        if let Some(effort) = &start.effort {
            change["effort"] = json!(effort);
        }
        if let Some(account) = &start.account {
            change["account"] = json!(account);
        }
        if let Some(label) = &account_label {
            change["accountLabel"] = json!(label);
        }
        if let Some(pick) = &pick {
            if let (Some(map), Some(extra)) = (change.as_object_mut(), pick.change().as_object()) {
                map.extend(extra.clone());
            }
            change["host"] = json!(self.host_of(&pick.endpoint));
        }
        let filled = |part: &Part| !start.has(*part) && !change[part.key()].is_null();
        let filled = Part::ALL.into_iter().filter(filled).map(Part::key);
        let filled: Vec<&str> = filled.collect();
        if !filled.is_empty() {
            change[DEFAULTS] = json!(filled);
        }
        if start.terminal {
            change["terminal"] = json!(true);
        }
        if trust == FolderTrust::Told {
            change["untrusted"] = json!(untrusted);
        }
        if !listed {
            change["unlisted"] = json!(true);
        }
        let ready = starter
            .check(&Start::of(&change), &Hands(&self.run))
            .map_err(refused)?;
        change["network"] = json!(ready.network == Network::Open);
        if ready.network == Network::WhenAllowed {
            change[WHEN_ALLOWED] = json!(true);
        }
        if ready.network == Network::ReadsWhenAllowed {
            change[READS_WHEN_ALLOWED] = json!(true);
        }
        self.open(caller, args, Action::Start, folder, change, trusts)
    }

    pub(super) fn asked_hash(tool: &Value, folder: &str, args: &Value) -> String {
        let given = |part: Part| args.get(part.key()).filter(|v| **v != json!(false));
        let first_parts = Part::ALL.into_iter().filter(|part| *part != Part::Account);
        let mut sent: Vec<Option<&Value>> = first_parts.map(given).collect();
        sent.extend(given(Part::Account).filter(|v| !v.is_null()).map(Some));
        let asked = json!([tool, folder, sent]);
        format!("{:x}", Sha256::digest(asked.to_string().as_bytes()))
    }

    pub(super) fn start_lines(change: &Value) -> Vec<Value> {
        let on = |key: &str| change[key] == json!(true);
        let asks = tool_of(change).map(|tool| session_start::of(tool).asks(&Start::of(change)));
        let lines = [
            on("unlisted").then_some("consent-session-unlisted"),
            Some(match asks {
                Some(Asks::BeforeActing) => "consent-session-asks",
                Some(Asks::ReviewerDecides) => "consent-session-reviewer",
                Some(Asks::Never) | None => "consent-session-acts-alone",
            }),
            Some(match network_of(change) {
                Network::Open => "consent-session-network",
                Network::WhenAllowed => "consent-session-network-when-allowed",
                Network::ReadsWhenAllowed => "consent-session-offline-plan",
                Network::Closed => "consent-session-offline",
            }),
            Some(if on(Part::Terminal.key()) {
                "consent-session-terminal"
            } else {
                "consent-session-child"
            }),
        ];
        let shown = lines.into_iter().flatten();
        shown
            .map(|line| json!({"line": line, "args": {}}))
            .collect()
    }

    fn host_of(&self, endpoint: &str) -> String {
        self.dir
            .endpoint(endpoint)
            .map(|e| e.host)
            .unwrap_or_default()
    }

    pub(super) fn run_start(&self, row: &Consent) -> Result<Value, ApiError> {
        let tool = tool_of(&row.change).ok_or_else(not_started)?;
        let start = Start::of(&row.change);
        let started = session_start::of(tool)
            .start(&start, &Hands(&self.run))
            .map_err(refused)?;
        let parent = row.session.clone().filter(|_| row.verified);
        if let (Some(parent), Some(id)) = (parent, &started.session) {
            self.children.record(
                id,
                Child {
                    started_by: parent,
                    tool: tool.name().to_string(),
                    folder: start.folder,
                    started_ms: (self.clock)(),
                    stopped_ms: None,
                    stop: None,
                },
            );
        }
        Ok(
            json!({"session": started.session, "tool": tool.name(), "started": true,
            "messageQueued": started.message_queued}),
        )
    }

    pub(super) fn start_is_slow(change: &Value) -> bool {
        change["action"] == json!(Action::Start.word())
            && tool_of(change).is_some_and(|tool| session_start::of(tool).starts_slowly())
    }

    pub(super) fn start_still_fits(&self, change: &Value) -> Result<(), String> {
        let folder = change["folder"].as_str().unwrap_or_default();
        match self.dir.real_folder(folder) {
            None => return Err("the folder is gone".to_string()),
            Some(real) if real != folder => return Err("the folder leads elsewhere".to_string()),
            Some(_) => {}
        }
        let tool = tool_of(change).ok_or_else(|| "no such tool".to_string())?;
        let start = Start::of(change);
        let now = session_start::of(tool).check(&start, &Hands(&self.run));
        if start.account.is_some() {
            if let Err(err) = now {
                return Err(refused(err).message);
            }
        }
        if now.is_ok_and(|ready| ready.network != network_of(change)) {
            return Err("the network was switched".to_string());
        }
        if session_start::of(tool).models() != Models::OfEndpoint {
            return Ok(());
        }
        let mut sent = change.clone();
        for key in change[DEFAULTS].as_array().into_iter().flatten() {
            sent[key.as_str().unwrap_or_default()] = Value::Null;
        }
        let pick = check_pick(&sent, true, &self.dir.agent_defaults(), |name| {
            self.dir.endpoint(name)
        })
        .map_err(|e| e.message)?;
        if change["endpoint"] != json!(pick.endpoint) || change["mode"] != json!(pick.mode) {
            return Err("a default changed".to_string());
        }
        if self.host_of(&pick.endpoint) == change["host"].as_str().unwrap_or_default() {
            return Ok(());
        }
        Err(format!(
            "the endpoint {} changed its address",
            pick.endpoint
        ))
    }
}
