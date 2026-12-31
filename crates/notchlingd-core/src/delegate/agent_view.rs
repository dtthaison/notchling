use crate::identity::agent_above;
use crate::reads_ops::mask_email;
use crate::vault_caller::{Processes, SystemProcesses};
use notchling_engine::contract::{caller, Tool};
use notchling_engine::delegate::claude_account::{Account, Refusal, Request};
use notchling_engine::delegate::pool::{PoolAccount, UNNAMED};
use notchling_events::kinds::choices::AgentTool;
use notchling_local_api::{bound_identity, AgentIdentity, Caller, Tier};
use serde_json::{json, Value};

const AGENT: &str = "agent";

pub fn agent_asks(caller: &Caller, args: &Value) -> bool {
    let who = bound_identity();
    asks_in(
        caller,
        who.as_ref(),
        args,
        &SystemProcesses,
        std::process::id(),
    )
}

pub(crate) fn asks_in(
    caller: &Caller,
    who: Option<&AgentIdentity>,
    args: &Value,
    procs: &dyn Processes,
    daemon: u32,
) -> bool {
    args.get(AGENT).and_then(Value::as_bool) == Some(true)
        || asks_as_agent(caller, who, &|pid| agent_above(procs, pid, daemon))
}

pub(crate) fn from_session(args: Value) -> Value {
    said_by(args, &|name| std::env::var(name).ok())
}

pub(crate) fn said_by(mut args: Value, get: &dyn Fn(&str) -> Option<String>) -> Value {
    if caller::any_in_env(get) {
        args[AGENT] = json!(true);
    }
    args
}

pub(crate) fn asks_as_agent(
    caller: &Caller,
    who: Option<&AgentIdentity>,
    above: &dyn Fn(u32) -> bool,
) -> bool {
    if caller.tier == Tier::App {
        return false;
    }
    let Some(who) = who else {
        return true;
    };
    if who.verified || who.session.is_some() {
        return true;
    }
    let name_alone_says_agent = match Tool::parse(who.tool.name()) {
        Some(tool) => !caller::named_by_delegate_command(tool),
        None => who.tool != AgentTool::Shell,
    };
    name_alone_says_agent || caller.pid.is_none_or(above)
}

pub(crate) fn name_of(id: &str, email: &str) -> String {
    let masked = mask_email(email);
    if masked.is_empty() {
        id.to_string()
    } else {
        masked
    }
}

pub(crate) fn pool(
    rows: Vec<PoolAccount>,
    on: &dyn Fn(&PoolAccount) -> bool,
    public: &dyn Fn(&str) -> Option<String>,
) -> Vec<PoolAccount> {
    let all = rows.len();
    let mut active_hidden = false;
    let mut shown: Vec<PoolAccount> = Vec::new();
    for row in rows {
        match public(&row.id).filter(|_| on(&row)) {
            Some(id) => shown.push(PoolAccount {
                label: name_of(&id, &row.label),
                id,
                ..row
            }),
            None => active_hidden |= row.active,
        }
    }
    if active_hidden || (shown.is_empty() && all > 0) {
        shown.push(PoolAccount {
            id: UNNAMED.to_string(),
            active: active_hidden,
            ..PoolAccount::default()
        });
    }
    shown
}

pub(crate) fn quota(reply: &mut Value, hidden: &[String]) {
    let is_hidden = |v: &Value| v.as_str().is_some_and(|id| hidden.iter().any(|h| h == id));
    if reply.get("progress").is_some() {
        progress(&mut reply["progress"], &is_hidden);
        return;
    }
    if reply.get("state").is_some() {
        progress(reply, &is_hidden);
        return;
    }
    if reply.get("account").is_some_and(is_hidden) {
        *reply = json!({"account": UNNAMED, "hits": []});
    }
}

fn progress(value: &mut Value, is_hidden: &dyn Fn(&Value) -> bool) {
    if value.get("account").is_some_and(is_hidden) {
        *value = json!({"state": "noRoom", "tried": []});
    }
    if let Some(tried) = value.get_mut("tried").and_then(Value::as_array_mut) {
        tried.retain(|id| !is_hidden(id));
    }
}

fn only_masked<'b>(name: &str, accounts: impl Iterator<Item = &'b Account>) -> Option<&'b Account> {
    let mut same = accounts.filter(|a| !a.email.is_empty() && mask_email(&a.email) == name);
    let only = same.next()?;
    same.next().is_none().then_some(only)
}

pub(crate) struct Names<'a> {
    pub agent: bool,
    pub public: &'a dyn Fn(&str) -> Option<String>,
}

impl Names<'_> {
    pub fn id(&self, raw: &str) -> String {
        if self.agent {
            (self.public)(raw).unwrap_or_else(|| UNNAMED.to_string())
        } else {
            raw.to_string()
        }
    }

    pub fn name(&self, raw: &str, email: &str) -> String {
        if self.agent {
            name_of(&self.id(raw), email)
        } else {
            email.to_string()
        }
    }

    pub fn find<'b>(
        &self,
        name: &str,
        accounts: &'b [Account],
        enabled: &[String],
    ) -> Option<&'b Account> {
        let allowed = |a: &&Account| !self.agent || enabled.contains(&a.id);
        accounts
            .iter()
            .filter(allowed)
            .find(|a| {
                a.id == name
                    || a.email.eq_ignore_ascii_case(name)
                    || (self.public)(&a.id).as_deref() == Some(name)
            })
            .or_else(|| only_masked(name, accounts.iter().filter(allowed)))
    }

    pub fn request(
        &self,
        request: Request,
        accounts: &[Account],
        enabled: &[String],
    ) -> Result<Request, Refusal> {
        let Request::Named(name) = request else {
            return Ok(request);
        };
        match self.find(&name, accounts, enabled) {
            Some(account) => Ok(Request::Named(account.id.clone())),
            None if self.agent => Err(Refusal::Unknown(name)),
            None => Ok(Request::Named(name)),
        }
    }

    fn masked(&self, account: Account) -> Account {
        Account {
            email: self.name(&account.id, &account.email),
            ..account
        }
    }

    pub fn refusal(&self, refusal: Refusal) -> Refusal {
        if !self.agent {
            return refusal;
        }
        match refusal {
            Refusal::NoneOnMore | Refusal::Off(_) => Refusal::NoneOn,
            Refusal::AllOut { earliest, .. } => Refusal::AllOut {
                earliest,
                more: false,
            },
            Refusal::Busy { .. } => Refusal::Busy { more: false },
            Refusal::SignedOut(account) => Refusal::SignedOut(self.masked(account)),
            Refusal::NoRoomForBots(account) => Refusal::NoRoomForBots(self.masked(account)),
            other => other,
        }
    }

    pub fn text(&self, text: String, accounts: &[Account]) -> String {
        if !self.agent {
            return text;
        }
        accounts
            .iter()
            .filter(|a| !a.email.is_empty())
            .fold(text, |text, a| {
                text.replace(&a.email, &self.name(&a.id, &a.email))
            })
    }
}

#[cfg(test)]
#[path = "agent_view_tests.rs"]
mod tests;
