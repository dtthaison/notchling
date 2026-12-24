use super::vault_events::Trail;
use super::*;
use notchling_cluster::grants::encode_env;
use notchling_engine::control::grant_value::GrantValue;
use notchling_engine::vault::VaultValue;
use notchling_events::kinds::choices::Answerer;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct ReleaseFor {
    pub node_name: String,
    pub job: String,
    pub command: String,
    pub folder: String,
    pub live: bool,
    pub quiet: bool,
}

pub const DENIED: &str = "denied";
pub const WOULD_ASK: &str = "would_ask";

pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub fn reason_of(error: &ApiError) -> Option<&str> {
    error.data.as_ref().and_then(|data| data["reason"].as_str())
}

pub fn was_denied(error: &ApiError) -> bool {
    error
        .data
        .as_ref()
        .and_then(|d| d.get(DENIED))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub type Still<'a> = dyn Fn() -> Result<(), String> + 'a;

pub(super) enum Who<'a> {
    Caller(&'a Caller),
    Grant(&'a ReleaseFor),
    Machine(&'a str),
    Host,
}

pub struct PendingGrant {
    span: AllowFor,
    machine: Option<String>,
    asking: Vec<VaultEntry>,
    live: bool,
}

#[derive(Default)]
pub struct Released {
    pub values: Vec<(VaultEntry, GrantValue)>,
    pub grant: std::sync::Mutex<Option<PendingGrant>>,
    pub asked: bool,
    pub by: Option<Answerer>,
    pub device: Option<String>,
    pub waited_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looked {
    pub exists: bool,
    pub asks: bool,
}

impl VaultOps {
    pub(super) fn release_picked(
        &self,
        who: &Who<'_>,
        names: &[String],
        (folder, command): (&str, &str),
        (trail, still): (&mut Trail, &Still<'_>),
    ) -> Result<Vec<(VaultEntry, VaultValue)>, (ApiError, SecretResult)> {
        let none = |e: ApiError| (e, SecretResult::Failed);
        let all = self.entries().map_err(none)?;
        let mut picked: Vec<VaultEntry> = Vec::new();
        for name in names {
            let id = name.to_lowercase();
            match all.iter().find(|e| e.id() == id) {
                Some(e) if !picked.iter().any(|p| p.id() == id) => picked.push(e.clone()),
                Some(_) => {}
                None => return Err(none(missing(who, name, &all))),
            }
        }
        trail.names = picked.iter().map(|e| e.name.clone()).collect();
        let fail = |e: ApiError| (e, SecretResult::Failed);
        let now = now_secs();
        let live = trail.live;
        let asking: Vec<VaultEntry> = picked
            .iter()
            .filter(|e| self.asks_for(who, e, live, now))
            .cloned()
            .collect();
        let mut grant = None;
        if !asking.is_empty() && matches!(who, Who::Grant(release) if release.quiet) {
            let e = said_no("This would ask the user first.").with_reason(WOULD_ASK);
            return Err((e, SecretResult::Cancelled));
        }
        if !asking.is_empty() {
            let asked = self
                .approve(who, &asking, (command, folder), live)
                .map_err(|r| (r.err, r.result))?;
            trail.approval = Approval::Asked;
            trail.by = Some(asked.by);
            trail.device = asked.device.clone();
            trail.waited_ms = Some(asked.waited_ms);
            if !self.switch.is_on() {
                return Err((self.switch.refusal(), SecretResult::Cancelled));
            }
            match asked.decision {
                Decision::Deny => return Err(refused(&asked)),
                Decision::Once => {}
                Decision::Always(span) => grant = Some(span),
            }
        }
        let gone = || (caller_gone(), SecretResult::Cancelled);
        if !notchling_local_api::caller_still_there() {
            return Err(gone());
        }
        if let Err(why) = still() {
            let e = ApiError::new(ErrorCode::Forbidden, why);
            return Err((e, SecretResult::Cancelled));
        }
        let shown: BTreeMap<String, String> =
            picked.iter().map(|e| (e.id(), e.revision())).collect();
        let approved: BTreeSet<String> = asking.iter().map(VaultEntry::id).collect();
        let ids: Vec<String> = picked.iter().map(VaultEntry::id).collect();
        let at = now_secs();
        let same = |e: &VaultEntry| {
            shown.get(&e.id()) == Some(&e.revision())
                && (approved.contains(&e.id()) || !self.asks_for(who, e, live, at))
        };
        let Some(read) = self
            .store
            .values_if(&ids, &same)
            .map_err(|e| fail(failed(e.to_string())))?
        else {
            return Err((drifted(), SecretResult::Cancelled));
        };
        let mut pairs = Vec::new();
        for (entry, value) in read {
            match value {
                Some(value) => pairs.push((entry, value)),
                None => {
                    return Err(fail(failed(format!(
                        "{} has no value saved. Ask the user to update it with secret-request {}.",
                        entry.name, entry.name
                    ))))
                }
            }
        }
        if !self.switch.is_on() {
            return Err((self.switch.refusal(), SecretResult::Cancelled));
        }
        if !notchling_local_api::caller_still_there() {
            return Err(gone());
        }
        if let Err(why) = still() {
            let e = ApiError::new(ErrorCode::Forbidden, why);
            return Err((e, SecretResult::Cancelled));
        }
        trail.grant = grant.map(|span| PendingGrant {
            span,
            machine: match who {
                Who::Machine(machine) => Some(machine.to_lowercase()),
                Who::Caller(_) | Who::Grant(_) | Who::Host => None,
            },
            asking,
            live,
        });
        Ok(pairs)
    }

    fn asks_for(&self, who: &Who<'_>, entry: &VaultEntry, live: bool, now: i64) -> bool {
        match who {
            Who::Host => false,
            Who::Machine(machine) => entry.asks() && !self.admin_allowed(entry, machine, now),
            Who::Caller(_) | Who::Grant(_) => entry.asks_for_run(live, now),
        }
    }

    fn admin_allowed(&self, entry: &VaultEntry, machine: &str, now: i64) -> bool {
        self.admin_grants()
            .get(&(entry.id(), machine.to_lowercase()))
            .is_some_and(|(until, revision)| *until > now && *revision == entry.revision())
    }

    pub(super) fn keep_grant(&self, grant: Option<PendingGrant>) {
        let Some(grant) = grant else {
            return;
        };
        let until = now_secs().saturating_add(grant.span.secs());
        let live = grant.live;
        if let Some(machine) = &grant.machine {
            let mut grants = self.admin_grants();
            for entry in &grant.asking {
                grants.insert((entry.id(), machine.clone()), (until, entry.revision()));
            }
            return;
        }
        let shown: BTreeMap<String, String> = grant
            .asking
            .iter()
            .map(|e| (e.id(), e.revision()))
            .collect();
        let kept = if live {
            self.store.allow_live_until(&shown, until)
        } else {
            self.store.allow_until(&shown, until)
        };
        if kept.ok() != Some(true) {
            return;
        }
        let names: Vec<&str> = grant.asking.iter().map(|e| e.name.as_str()).collect();
        self.publish_changed(&names, false);
        for name in &names {
            self.note_entry(name, EntryAction::AskFirstOff);
        }
    }

    pub(super) fn forget_admin_grants(&self, name: &str) {
        let id = name.to_lowercase();
        self.admin_grants().retain(|(entry, _), _| *entry != id);
    }

    pub fn release(
        &self,
        who: &ReleaseFor,
        names: &[String],
        still: &Still<'_>,
    ) -> Result<Released, ApiError> {
        if !self.switch.is_on() {
            self.off_hook().run();
            return Err(self.switch.refusal());
        }
        let mut trail = Trail::of(who);
        let got = self.release_picked(
            &Who::Grant(who),
            names,
            (&who.folder, &who.command),
            (&mut trail, still),
        );
        match got {
            Ok(pairs) => {
                let mut values = Vec::new();
                for pair in &pairs {
                    let (env, _) = list::environment(std::slice::from_ref(pair));
                    let value = encode_env(&env).map_err(failed)?;
                    values.push((pair.0.clone(), value));
                }
                Ok(Released {
                    values,
                    grant: std::sync::Mutex::new(trail.grant.take()),
                    asked: trail.approval == Approval::Asked,
                    by: trail.by,
                    device: trail.device,
                    waited_ms: trail.waited_ms,
                })
            }
            Err((e, result)) => {
                if !trail.names.is_empty() && reason_of(&e) != Some(WOULD_ASK) {
                    self.note_used(&trail, result, false);
                }
                Err(e)
            }
        }
    }

    pub fn release_key(
        &self,
        who: &ReleaseFor,
        name: &str,
        still: &Still<'_>,
    ) -> Result<zeroize::Zeroizing<String>, ApiError> {
        self.release_one(&Who::Grant(who), who, name, still)
    }

    pub fn release_host_key(
        &self,
        name: &str,
        folder: &str,
        command: &str,
    ) -> Result<zeroize::Zeroizing<String>, ApiError> {
        let who = ReleaseFor {
            node_name: String::new(),
            job: String::new(),
            command: command.to_string(),
            folder: folder.to_string(),
            live: false,
            quiet: false,
        };
        self.release_one_with(&Who::Host, &who, name, &|| Ok(()), false)
    }

    pub fn note_host_key(&self, name: &str, folder: &str, command: &str, started: bool) -> bool {
        let mut trail = Trail::new(folder.to_string(), command.to_string());
        trail.names = vec![name.to_string()];
        if started {
            self.note_used(&trail, SecretResult::Given, true)
        } else {
            self.note_used(&trail, SecretResult::Failed, false);
            true
        }
    }

    fn release_one(
        &self,
        by: &Who<'_>,
        who: &ReleaseFor,
        name: &str,
        still: &Still<'_>,
    ) -> Result<zeroize::Zeroizing<String>, ApiError> {
        self.release_one_with(by, who, name, still, true)
    }

    fn release_one_with(
        &self,
        by: &Who<'_>,
        who: &ReleaseFor,
        name: &str,
        still: &Still<'_>,
        record: bool,
    ) -> Result<zeroize::Zeroizing<String>, ApiError> {
        if !self.switch.is_on() {
            self.off_hook().run();
            return Err(self.switch.refusal());
        }
        let mut trail = Trail::of(who);
        let got = self.release_picked(
            by,
            &[name.to_string()],
            (&who.folder, &who.command),
            (&mut trail, still),
        );
        match got {
            Ok(mut pairs) => match pairs.pop() {
                Some((_, mut value)) => {
                    if record && !self.note_used(&trail, SecretResult::Given, true) {
                        return Err(failed("The use could not be recorded.".to_string()));
                    }
                    self.keep_grant(trail.grant.take());
                    Ok(zeroize::Zeroizing::new(std::mem::take(&mut value.secret)))
                }
                None => Err(failed("The key has no value saved.".to_string())),
            },
            Err((e, result)) => {
                if !trail.names.is_empty() && reason_of(&e) != Some(WOULD_ASK) {
                    self.note_used(&trail, result, false);
                }
                Err(e)
            }
        }
    }

    pub fn lookup(&self, names: &[String]) -> Result<Vec<Looked>, ApiError> {
        if !self.switch.is_on() {
            self.off_hook().run();
            return Err(self.switch.refusal());
        }
        let all = self.entries()?;
        Ok(names
            .iter()
            .map(|name| {
                let id = name.to_lowercase();
                let found = all.iter().find(|e| e.id() == id);
                Looked {
                    exists: found.is_some(),
                    asks: found.is_some_and(VaultEntry::asks),
                }
            })
            .collect())
    }

    pub fn holds_any(&self) -> bool {
        self.switch.is_on() && self.entries().is_ok_and(|all| !all.is_empty())
    }

    pub fn info(&self, name: &str) -> Result<Option<VaultEntry>, ApiError> {
        if !self.switch.is_on() {
            self.off_hook().run();
            return Err(self.switch.refusal());
        }
        let id = name.to_lowercase();
        Ok(self.entries()?.into_iter().find(|e| e.id() == id))
    }

    pub fn note_refused(&self, who: &ReleaseFor, name: &str) {
        let mut trail = Trail::of(who);
        trail.names = vec![name.to_string()];
        self.note_used(&trail, SecretResult::Denied, false);
    }

    pub fn note_released(&self, who: &ReleaseFor, name: &str, released: &Released) -> bool {
        let mut trail = Trail::of(who);
        trail.names = vec![name.to_string()];
        trail.approval = if released.asked {
            Approval::Asked
        } else {
            Approval::AlwaysAllow
        };
        trail.by = released.by.or(Some(Answerer::NoOne));
        trail.device = released.device.clone();
        trail.waited_ms = released.waited_ms;
        if !self.note_used(&trail, SecretResult::Given, true) {
            return false;
        }
        let grant = released
            .grant
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        self.keep_grant(grant);
        true
    }
}

fn refused(asked: &super::asks::Asked) -> (ApiError, SecretResult) {
    let why = match asked.state {
        State::Answered => SecretResult::Denied,
        State::Expired => SecretResult::Expired,
        _ => SecretResult::Cancelled,
    };
    let said = match asked.note.as_deref() {
        Some(note) => format!("The user didn't allow it and asked for a change: {note}"),
        None => "The user didn't allow it.".to_string(),
    };
    let mut error = said_no(&said).with_reason(match why {
        SecretResult::Denied => "denied",
        SecretResult::Expired => "expired",
        _ => "cancelled",
    });
    if why == SecretResult::Denied {
        error = error.with_field(DENIED, json!(true));
    }
    (error, why)
}

fn caller_gone() -> ApiError {
    ApiError::new(
        ErrorCode::Forbidden,
        "The caller left before the secret was used, so nothing ran.",
    )
    .with_reason("caller_gone")
}

fn missing(who: &Who<'_>, name: &str, all: &[VaultEntry]) -> ApiError {
    let which = if valid_name(name) {
        format!("No secret named {name}.")
    } else {
        "No secret by that name.".to_string()
    };
    match who {
        Who::Grant(_) | Who::Machine(_) | Who::Host => failed(which),
        Who::Caller(_) => {
            let saved = if all.is_empty() {
                "none".to_string()
            } else {
                all.iter()
                    .map(|e| e.name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            failed(format!(
                "{which} Saved: {saved}. Ask the user for it with secret-request."
            ))
        }
    }
}
