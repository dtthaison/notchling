use super::vault_events::Trail;
use std::collections::BTreeMap;
use super::*;
use notchling_engine::cluster::grant_files::GrantValue;
use notchling_engine::cluster::grants::encode_env;
use notchling_engine::vault::VaultValue;
use notchling_events::kinds::choices::Answerer;

#[derive(Clone, Debug)]
pub struct ReleaseFor {
    pub node_name: String,
    pub job: String,
    pub command: String,
    pub folder: String,
}

pub const DENIED: &str = "denied";

pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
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

pub struct Released {
    pub values: Vec<(VaultEntry, GrantValue)>,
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
        let asking: Vec<VaultEntry> = if matches!(who, Who::Host) {
            Vec::new()
        } else {
            let now = now_secs();
            picked.iter().filter(|e| e.asks_at(now)).cloned().collect()
        };
        if !asking.is_empty() {
            let asked = self
                .approve(who, &asking, command, folder)
                .map_err(|r| (r.err, r.result))?;
            trail.approval = Approval::Asked;
            trail.by = Some(asked.by);
            trail.device = asked.device.clone();
            trail.waited_ms = Some(asked.waited_ms);
            if !self.switch.is_on() {
                return Err((self.switch.refusal(), SecretResult::Cancelled));
            }
            match asked.decision {
                Decision::Deny => {
                    let why = match asked.state {
                        State::Answered => SecretResult::Denied,
                        State::Expired => SecretResult::Expired,
                        _ => SecretResult::Cancelled,
                    };
                    let said = match asked.note.as_deref() {
                        Some(note) => {
                            format!("The user didn't allow it and asked for a change: {note}")
                        }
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
                    return Err((error, why));
                }
                Decision::Once => {}
                Decision::Always(span) => {
                    let shown: BTreeMap<String, String> = asking
                        .iter()
                        .map(|e| (e.id(), e.revision()))
                        .collect();
                    let kept = self
                        .store
                        .allow_until(&shown, now_secs().saturating_add(span.secs()))
                        .map_err(|e| fail(failed(e.to_string())))?;
                    if !kept {
                        return Err((drifted(), SecretResult::Cancelled));
                    }
                    let names: Vec<&str> = asking.iter().map(|e| e.name.as_str()).collect();
                    self.publish_changed(&names, false);
                    for name in &names {
                        self.note_entry(name, EntryAction::AskFirstOff);
                    }
                }
            }
            let now = self.entries().map_err(fail)?;
            let stale = asking.iter().any(|shown| {
                !now
                    .iter()
                    .any(|e| e.id() == shown.id() && e.revision() == shown.revision())
            });
            if stale {
                return Err((drifted(), SecretResult::Cancelled));
            }
        }
        if let Err(why) = still() {
            let e = ApiError::new(ErrorCode::Forbidden, why);
            return Err((e, SecretResult::Cancelled));
        }
        let mut pairs = Vec::new();
        for entry in picked {
            match self.store.value(&entry) {
                Ok(Some(value)) => pairs.push((entry, value)),
                Ok(None) => {
                    return Err(fail(failed(format!(
                        "{} has no value saved. Ask the user to update it with secret-request {}.",
                        entry.name, entry.name
                    ))))
                }
                Err(e) => return Err(fail(failed(e.to_string()))),
            }
        }
        if !self.switch.is_on() {
            return Err((self.switch.refusal(), SecretResult::Cancelled));
        }
        Ok(pairs)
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
        let mut trail = Trail::new(who.folder.clone(), who.command.clone());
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
                    asked: trail.approval == Approval::Asked,
                    by: trail.by,
                    device: trail.device,
                    waited_ms: trail.waited_ms,
                })
            }
            Err((e, result)) => {
                if !trail.names.is_empty() {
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
        let mut trail = Trail::new(who.folder.clone(), who.command.clone());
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
                    Ok(zeroize::Zeroizing::new(std::mem::take(&mut value.secret)))
                }
                None => Err(failed("The key has no value saved.".to_string())),
            },
            Err((e, result)) => {
                if !trail.names.is_empty() {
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

    pub fn info(&self, name: &str) -> Result<Option<VaultEntry>, ApiError> {
        if !self.switch.is_on() {
            self.off_hook().run();
            return Err(self.switch.refusal());
        }
        let id = name.to_lowercase();
        Ok(self.entries()?.into_iter().find(|e| e.id() == id))
    }

    pub fn note_refused(&self, who: &ReleaseFor, name: &str) {
        let mut trail = Trail::new(who.folder.clone(), who.command.clone());
        trail.names = vec![name.to_string()];
        self.note_used(&trail, SecretResult::Denied, false);
    }

    pub fn note_released(&self, who: &ReleaseFor, name: &str, released: &Released) -> bool {
        let mut trail = Trail::new(who.folder.clone(), who.command.clone());
        trail.names = vec![name.to_string()];
        trail.approval = if released.asked {
            Approval::Asked
        } else {
            Approval::AlwaysAllow
        };
        trail.by = released.by.or(Some(Answerer::NoOne));
        trail.device = released.device.clone();
        trail.waited_ms = released.waited_ms;
        self.note_used(&trail, SecretResult::Given, true)
    }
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
