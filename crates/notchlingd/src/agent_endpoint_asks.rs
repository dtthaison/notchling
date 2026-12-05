use crate::agent_endpoints::{bad, base_of, gone, named, text, Endpoints};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use notchling_agent::endpoint::Endpoint;
use notchling_agent::endpoints::Registry;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, ENDPOINT};
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Value};

pub const USAGE: &str = "agent.endpoint.request takes {\"action\": \"add\" | \"update\" | \"remove\", \"name\": the endpoint, \"preset\"?, \"url\"?, \"vaultEntry\"?}";
const NO_KEYS: &str = "A request never carries an API key: add the key in Notchling, or save it in the Vault and name the entry with vaultEntry.";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const SECRET_FIELDS: [&str; 7] = [
    "apiKey", "api_key", "secret", "token", "password", "value", "key",
];

pub fn cites(op: &str, args: &Value) -> bool {
    matches!(op, ops::AGENT_ENDPOINT_SAVE | ops::AGENT_ENDPOINT_REMOVE)
        && args.get("consentId").is_some()
}

impl Endpoints {
    pub(crate) fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        if SECRET_FIELDS.iter().any(|field| args.get(*field).is_some()) {
            return Err(bad(NO_KEYS));
        }
        let action = match args.get("action").and_then(Value::as_str) {
            Some(a @ ("add" | "update" | "remove")) => a,
            _ => return Err(bad(USAGE)),
        };
        let id = named(args)?;
        let registry = self.load()?;
        let before = registry.get(&id).cloned();
        match (action, &before) {
            ("add", Some(_)) => {
                return Err(bad(format!("There is already an endpoint named {id}.")))
            }
            ("update" | "remove", None) => return Err(gone(&id)),
            _ => {}
        }
        let (op, inner, change_url, entry) = if action == "remove" {
            let entry = before.as_ref().and_then(|b| b.entry.clone());
            (
                ops::AGENT_ENDPOINT_REMOVE,
                json!({"name": id}),
                before.as_ref().map(|b| b.url.clone()).unwrap_or_default(),
                entry,
            )
        } else {
            let touched = ["preset", "url", "vaultEntry"]
                .iter()
                .any(|field| text(args, field).is_some());
            if action == "update" && !touched {
                return Err(bad(
                    "Nothing to change: give a url, a preset or a vaultEntry.",
                ));
            }
            let (chosen, url) = base_of(args, &id, before.as_ref())?;
            let given = match text(args, "vaultEntry") {
                Some(name) => Some(self.vault_entry(&name)?.name),
                None => None,
            };
            let entry = given
                .clone()
                .or_else(|| before.as_ref().and_then(|b| b.entry.clone()));
            let base = Endpoint::normalized(&url, entry.is_some()).map_err(bad)?;
            let mut inner = json!({"name": id, "preset": chosen, "url": base});
            if let Some(name) = &given {
                inner["vaultEntry"] = json!(name);
            }
            (ops::AGENT_ENDPOINT_SAVE, inner, base, entry)
        };
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(inner.to_string().as_bytes());
        let request =
            json!({"op": ops::AGENT_ENDPOINT_REQUEST, "action": action, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, ENDPOINT, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let fact_id = match action {
            "add" => "consent-endpoint-add",
            "update" => "consent-endpoint-update",
            _ => "consent-endpoint-remove",
        };
        let vars = if action == "remove" {
            json!({"name": id})
        } else {
            json!({
                "name": id,
                "url": change_url,
                "key": if entry.is_some() { "vault" } else { "none" },
                "entry": entry.clone().unwrap_or_default(),
            })
        };
        let opening = Opening {
            parts: None,
            kind: ENDPOINT,
            target: id.clone(),
            request,
            change: json!({
                "action": action,
                "name": id,
                "url": change_url,
                "entry": entry,
                "before": before.as_ref().map(|b| json!({"entry": b.entry, "owned": b.owned, "url": b.url})),
                "args": inner,
                "apply": {"op": op, "args": inner},
            }),
            facts: json!([fact(fact_id, vars)]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::AGENT_ENDPOINT_REQUEST,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    pub(crate) fn still_fits(&self, row: &Consent) -> Result<(), String> {
        let id = row.change["name"].as_str().unwrap_or_default();
        let registry = Registry::load(&self.file)?;
        let exists = registry.get(id).is_some();
        match row.change["action"].as_str() {
            Some("add") if exists => return Err(format!("{id} was added already")),
            Some("update" | "remove") if !exists => return Err(format!("{id} is gone")),
            Some("add" | "update" | "remove") => {}
            _ => return Err("that is not an endpoint change".to_string()),
        }
        if matches!(row.change["action"].as_str(), Some("update" | "remove")) {
            let now = registry
                .get(id)
                .map(|b| json!({"entry": b.entry, "owned": b.owned, "url": b.url}));
            if now.as_ref() != Some(&row.change["before"]) {
                return Err(format!("{id} was changed meanwhile"));
            }
        }
        if row.change["action"].as_str() != Some("remove") {
            if let Some(entry) = row.change["entry"].as_str() {
                match self.vault.store().entry(entry) {
                    Ok(Some(_)) => {}
                    _ => return Err(format!("the Vault entry {entry} is gone")),
                }
            }
        }
        let drops_owned = registry.get(id).is_some_and(|b| {
            b.owned
                && (row.change["action"] == "remove"
                    || b.entry.as_deref() != row.change["entry"].as_str())
        });
        if drops_owned && !self.vault.is_on() {
            return Err(
                "the Vault is off, so the key Notchling saved can't be removed".to_string(),
            );
        }
        Ok(())
    }

    pub fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(USAGE))?;
        let mut given = args.clone();
        if let Some(map) = given.as_object_mut() {
            map.remove("consentId");
        }
        if SECRET_FIELDS
            .iter()
            .any(|field| given.get(*field).is_some())
        {
            return Err(bad("A request card can't carry a key."));
        }
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if stored.change["apply"] != json!({"op": op, "args": given}) {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let row = self
            .consent
            .take_for_app(caller, id, ENDPOINT, Some(&stored.target))?;
        if let Err(why) = self.still_fits(&row) {
            self.consent.withdraw_use(&row);
            return Err(forbidden(&format!("It no longer fits: {why}."), "stale"));
        }
        match run(&given) {
            Ok(result) => {
                self.consent.finish_use(
                    &row,
                    Ok(json!({"action": row.change["action"], "name": row.change["name"], "done": true})),
                );
                Ok(result)
            }
            Err(e) => {
                self.consent.finish_use(&row, Err(e.message.clone()));
                Err(e)
            }
        }
    }
}

impl Cited for Endpoints {
    fn claims(&self, op: &str, args: &Value) -> bool {
        cites(op, args)
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        Endpoints::apply(self, caller, op, args, run)
    }
}
