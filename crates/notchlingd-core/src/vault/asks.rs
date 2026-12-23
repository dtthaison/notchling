use super::*;
use notchling_engine::inbox::State;
use notchling_engine::vault::naming;
use std::time::Instant;

pub(super) struct Asked {
    pub(super) decision: Decision,
    pub(super) state: State,
    pub(super) by: Answerer,
    pub(super) device: Option<String>,
    pub(super) waited_ms: u64,
    pub(super) note: Option<String>,
}

pub(super) struct Refusal {
    pub(super) err: ApiError,
    pub(super) result: SecretResult,
}

fn refusal(err: ApiError, result: SecretResult) -> Refusal {
    Refusal { err, result }
}

pub(crate) fn digest_of(bound: &Value) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(bound.to_string().as_bytes());
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

impl VaultOps {
    pub(super) fn approve(
        &self,
        who: &Who<'_>,
        asking: &[VaultEntry],
        command: &str,
        folder: &str,
    ) -> Result<Asked, Refusal> {
        if !self.room.can_follow(topics::VAULT) {
            return Err(refusal(
                said_no(
                    "This secret needs the user's approval in the Notchling app, and the app isn't open. Ask the user to open it, then try again.",
                )
                .with_reason("no_app"),
                SecretResult::NoApp,
            ));
        }
        let ticket = self.approvals.open().map_err(|r| match r {
            Refused::Full => refusal(
                failed("Too many uses wait for the user's approval; try again later.")
                    .with_reason("busy"),
                SecretResult::Failed,
            ),
            Refused::NoId => refusal(
                ApiError::internal("no randomness for an approval id"),
                SecretResult::Failed,
            ),
        })?;
        let id = ticket.id.clone();
        let names: Vec<&str> = asking.iter().map(|e| e.name.as_str()).collect();
        let entries: Vec<Value> = asking.iter().map(entry_json).collect();
        let verified = match who {
            Who::Caller(caller) => {
                crate::vault_caller::verified(self.processes.as_ref(), caller, folder)
            }
            Who::Grant(grant) => json!({"node": grant.node_name, "job": grant.job}),
            Who::Machine(_) | Who::Host => Value::Null,
        };
        let revisions: Map<String, Value> = asking
            .iter()
            .map(|e| (e.name.clone(), json!(e.revision())))
            .collect();
        let fields: Vec<Vec<String>> = asking.iter().map(VaultEntry::all_variables).collect();
        let bound = json!({"id": id, "names": names, "revisions": revisions, "fields": fields,
                           "command": command, "folder": folder, "verified": verified});
        let digest = digest_of(&bound);
        let mut event = json!({"id": id, "names": names, "entries": entries, "command": command,
                           "folder": folder, "verified": verified, "revisions": revisions,
                           "fields": fields, "digest": digest});
        if let Who::Machine(machine) = who {
            event["machine"] = json!(machine);
        }
        let session = match who {
            Who::Caller(caller) => self.trusted_session(caller),
            Who::Grant(_) | Who::Machine(_) | Who::Host => None,
        };
        if let Some(session) = &session {
            event["session"] = json!(session);
        }
        self.approvals.describe(&id, &event);
        let by = match who {
            Who::Grant(grant) => Some(*grant),
            Who::Caller(_) | Who::Machine(_) | Who::Host => None,
        };
        let raised = self.raise_approval(&id, &names, (command, folder), by, session);
        self.room
            .publish(topics::VAULT, topics::VAULT_APPROVAL_PENDING, &event);
        let still = || {
            self.switch.is_on()
                && self.room.can_follow(topics::VAULT)
                && notchling_local_api::caller_still_there()
        };
        let started = Instant::now();
        let decided =
            self.approvals
                .wait(ticket, self.timing.approval_wait, self.timing.slice, &still);
        let (state, answer) = match decided {
            Some(answer) => {
                if let Some(note) = &answer.note {
                    raised.note(note);
                }
                raised.close(
                    State::Answered,
                    Some(inbox::action_of(answer.value)),
                    Some(answer.by),
                );
                (State::Answered, Some(answer))
            }
            None => {
                let state = self.ended_without_answer(started, self.timing.approval_wait, &still);
                raised.close(state, None, None);
                (state, None)
            }
        };
        let decision = answer.as_ref().map_or(Decision::Deny, |a| a.value);
        self.room.publish(
            topics::VAULT,
            topics::VAULT_APPROVAL_RESOLVED,
            &json!({"id": id, "decision": decision.as_str()}),
        );
        Ok(Asked {
            decision,
            state,
            by: answer.as_ref().map_or(Answerer::NoOne, |a| a.by),
            note: answer.as_ref().and_then(|a| a.note.clone()),
            device: answer.and_then(|a| a.device),
            waited_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    pub(super) fn answer(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        Self::the_app(caller)?;
        let bad = || {
            ApiError::bad_request(
                "vault.approval.answer takes {id, decision: \"deny\" | \"once\" | \"always\", for: \"8h\" | \"1d\" | \"7d\" (with always only), digest: text (to allow), note?: text (with deny only)}",
            )
        };
        let id = args.get("id").and_then(Value::as_str).ok_or_else(bad)?;
        let said = args
            .get("decision")
            .and_then(Value::as_str)
            .ok_or_else(bad)?;
        let decision = match said {
            "always" => Decision::Always(
                args.get("for")
                    .and_then(Value::as_str)
                    .and_then(AllowFor::parse)
                    .ok_or_else(|| {
                        ApiError::new(
                            ErrorCode::Forbidden,
                            "Always Allow needs an end: for 8h, 1d or 7d. A permanent approval isn't possible.",
                        )
                        .with_reason("always_needs_end")
                    })?,
            ),
            other => Decision::parse(other).ok_or_else(bad)?,
        };
        match args.get("digest") {
            Some(seen) => {
                let shown = self
                    .approvals
                    .pending()
                    .into_iter()
                    .find(|e| e["id"].as_str() == Some(id))
                    .and_then(|e| e["digest"].as_str().map(str::to_string));
                if seen.as_str().is_none() || shown.as_deref() != seen.as_str() {
                    return Err(drifted());
                }
            }
            None if decision != Decision::Deny => {
                return Err(ApiError::new(
                    ErrorCode::Forbidden,
                    "An answer that allows a use must name the request it was shown (digest). Update Notchling and answer again.",
                )
                .with_reason("needs_digest"));
            }
            None => {}
        }
        let note = match args.get("note") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if decision == Decision::Deny => Some(
                notchling_engine::consent::clean_note(text)
                    .ok_or_else(|| ApiError::bad_request("The note is empty."))?,
            ),
            Some(_) => return Err(bad()),
        };
        Ok(json!({"answered": self.approvals.answer(id, Answered::by_mac(decision).noted(note))}))
    }

    pub(super) fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let dry = args.get("dryRun").and_then(Value::as_bool) == Some(true);
        match self.request_inner(caller, args, dry) {
            Err(e) if dry => Ok(json!({
                "dryRun": true, "op": ops::VAULT_REQUEST, "would": "refuse",
                "change": {"name": args.get("name")}, "request": null,
                "error": crate::contract::Failure::from_api(Some(ops::VAULT_REQUEST), e)
                    .to_value()["error"].clone()})),
            other => other,
        }
    }

    fn request_inner(&self, caller: &Caller, args: &Value, dry: bool) -> Result<Value, ApiError> {
        let name = text(args, "name", MAX_SHORT)?.unwrap_or_default();
        if !valid_name(&name) {
            return Err(ApiError::bad_request(
                "Give a name: letters, digits, - _ or ., starting with a letter.",
            ));
        }
        let kind = text(args, "kind", MAX_SHORT)?;
        if kind.as_deref().is_some_and(|k| Kind::parse(k).is_none()) {
            return Err(ApiError::bad_request("kind is token or login."));
        }
        let expires = text(args, "expires", MAX_SHORT)?;
        if expires
            .as_deref()
            .is_some_and(|d| notchling_engine::vault::expiry::parse(d).is_none())
        {
            return Err(ApiError::bad_request(
                "expires takes a day as YYYY-MM-DD, like 2026-12-06.",
            ));
        }
        let consent = self
            .consent
            .get()
            .ok_or_else(|| ApiError::internal("the vault has no consent ops"))?;
        let (reason, expires_in_ms, key) = options(args);
        let request = VaultRequest {
            name,
            kind,
            url: text(args, "url", MAX_SHORT)?,
            note: text(args, "note", MAX_TEXT)?,
            how_to: text(args, "how", MAX_TEXT)?,
            expires,
            reason: None,
        };
        let vault_on = self.switch.is_on() && !dry;
        let existing = if vault_on {
            self.store
                .entry(&request.name)
                .map_err(|e| failed(e.to_string()))?
        } else {
            None
        };
        if vault_on && existing.is_none() && naming::generic(&request.name) {
            return Err(ApiError::bad_request(naming::refusal(&request.name)));
        }
        let known = if vault_on {
            json!(existing.is_some())
        } else {
            Value::Null
        };
        let (entry, changes) = match &existing {
            Some(saved) => (
                saved.prefilled(&request),
                PrefillChanges::of(saved, &request),
            ),
            None => (
                VaultEntry::from_request(&request),
                PrefillChanges::default(),
            ),
        };
        let who = consent.who(caller);
        let folder = who.folder.clone().unwrap_or_default();
        let verified = json!({"verified": who.verified,
            "session": who.session.as_ref().filter(|_| who.verified),
            "tool": who.tool.name(), "exe": caller.peer.as_ref().map(|p| p.to_string_lossy()),
            "pid": caller.pid, "cwd": who.folder, "parents": [],
            "folder_matches": who.folder.is_some()});
        let opening = Opening {
            parts: None,
            kind: SECRET_REQUEST,
            target: request.name.clone(),
            change: json!({"name": request.name, "folder": folder, "request": request,
                           "entry": entry_json(&entry), "existing": known,
                           "revision": existing.as_ref().map(VaultEntry::revision),
                           "changes": changes, "verified": verified}),
            facts: json!([{"line": "consent-secret-request", "args": {"name": request.name}}]),
            request: json!({"op": ops::VAULT_REQUEST, "request": request}),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry {
            let would = consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::VAULT_REQUEST, "would": "ask",
                             "change": {"name": request.name},
                             "request": would, "error": null}),
            );
        }
        let opened = consent.open(caller, opening)?;
        let row = opened.row().clone();
        if matches!(opened, notchling_engine::consent::Opened::Fresh(_)) && self.switch.is_on() {
            self.room.publish(
                topics::VAULT,
                topics::VAULT_REQUEST_PENDING,
                &self.request_event(&row),
            );
        }
        Ok(json!({"state": row.state.as_str(), "request": consent.project(&row, true)}))
    }

    pub(super) fn cancel(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        Self::the_app(caller)?;
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("vault.request.cancel takes {id}"))?;
        let answered = self.consent.get().is_some_and(|c| {
            let is_request = c
                .store()
                .get(id)
                .ok()
                .flatten()
                .is_some_and(|row| row.kind == SECRET_REQUEST);
            is_request && c.deny_by_app(id)
        });
        Ok(json!({"answered": answered}))
    }

    pub(super) fn pending(&self) -> Value {
        let now = self.consent.get().map_or(0, |c| c.now());
        let requests: Vec<Value> = self
            .consent
            .get()
            .map(|c| c.store().open_rows().unwrap_or_default())
            .unwrap_or_default()
            .iter()
            .filter(|r| r.kind == SECRET_REQUEST && r.state.open() && r.expires_ms > now)
            .map(|r| self.request_event(r))
            .collect();
        json!({"approvals": self.approvals.pending(), "requests": requests})
    }

    pub(super) fn request_event(&self, row: &notchling_engine::consent::Consent) -> Value {
        let row = self.resolved(row);
        let mut request = row.change.get("request").cloned().unwrap_or(Value::Null);
        if let (Some(reason), Some(map)) = (&row.reason, request.as_object_mut()) {
            map.insert("reason".into(), json!(reason));
        }
        let field = |key: &str| row.change.get(key).cloned().unwrap_or(Value::Null);
        let mut event = json!({"id": row.id, "request": request,
            "entry": field("entry"), "existing": field("existing"), "changes": field("changes"),
            "revision": field("revision"), "verified": field("verified")});
        if let Some(session) = &row.session {
            event["session"] = json!(session);
        }
        event
    }

    pub(super) fn resolved(
        &self,
        row: &notchling_engine::consent::Consent,
    ) -> notchling_engine::consent::Consent {
        let unknown = row.change.get("existing").is_none_or(Value::is_null);
        if row.kind != SECRET_REQUEST || !unknown || !row.state.open() || !self.switch.is_on() {
            return row.clone();
        }
        let (Some(consent), Some(change)) = (self.consent.get(), self.snapshot(&row.change)) else {
            return row.clone();
        };
        consent
            .store()
            .resolve_change(&row.id, &change)
            .ok()
            .flatten()
            .unwrap_or_else(|| row.clone())
    }

    fn snapshot(&self, change: &Value) -> Option<Value> {
        let request: VaultRequest = serde_json::from_value(change.get("request")?.clone()).ok()?;
        let saved = self.store.entry(&request.name).ok()?;
        let (entry, changes) = match &saved {
            Some(saved) => (
                saved.prefilled(&request),
                PrefillChanges::of(saved, &request),
            ),
            None => (
                VaultEntry::from_request(&request),
                PrefillChanges::default(),
            ),
        };
        let mut change = change.clone();
        change["entry"] = entry_json(&entry);
        change["existing"] = json!(saved.is_some());
        change["revision"] = json!(saved.as_ref().map(VaultEntry::revision));
        change["changes"] = serde_json::to_value(changes).ok()?;
        Some(change)
    }
}

pub(super) struct SecretHandler {
    pub(super) ops: std::sync::Weak<VaultOps>,
}

impl crate::consent_ops::Handler for SecretHandler {
    fn shape(&self, row: &notchling_engine::consent::Consent, view: &mut Value, agent: bool) {
        let Some(ops) = self.ops.upgrade() else {
            return;
        };
        let on = ops.switch.is_on();
        let shown = (!agent).then(|| ops.resolved(row));
        if let Some(shown) = &shown {
            view["change"] = shown.change.clone();
        }
        let update = shown
            .as_ref()
            .and_then(|r| r.change.get("existing").cloned());
        let facts = view.get_mut("facts").and_then(Value::as_array_mut);
        for fact in facts.into_iter().flatten() {
            if let Some(args) = fact.get_mut("args").and_then(Value::as_object_mut) {
                args.insert("vaultOn".into(), json!(on));
                args.remove("update");
                if let Some(update) = &update {
                    args.insert("update".into(), update.clone());
                }
            }
        }
        if agent {
            if let Some(change) = view.get_mut("change").and_then(Value::as_object_mut) {
                for key in ["entry", "existing", "changes", "revision", "verified"] {
                    change.remove(key);
                }
            }
        }
    }

    fn ended(
        &self,
        row: &notchling_engine::consent::Consent,
        then: notchling_events::kinds::choices::ConsentThen,
        _device: Option<&str>,
    ) {
        use notchling_events::kinds::choices::ConsentThen;
        let Some(ops) = self.ops.upgrade() else {
            return;
        };
        let (result, saved) = match then {
            ConsentThen::Applied => (RequestResult::Saved, true),
            ConsentThen::Denied | ConsentThen::Cancelled => (RequestResult::Cancelled, false),
            ConsentThen::Expired => (RequestResult::Expired, false),
            _ => (RequestResult::Withdrawn, false),
        };
        let folder = row
            .change
            .get("folder")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let by = row.by.as_deref().and_then(Answerer::from_name);
        let saved_as = row
            .result
            .as_ref()
            .and_then(|r| r.get("savedName"))
            .and_then(Value::as_str)
            .filter(|name| saved && *name != row.target);
        ops.note_requested(&row.target, folder, result, by, saved_as, saved);
        ops.room.publish(
            topics::VAULT,
            topics::VAULT_REQUEST_RESOLVED,
            &json!({"id": row.id, "saved": saved}),
        );
    }
}
