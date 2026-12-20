use super::{bad, ChecksAsks};
use crate::checks_corrections::{reader_title, NO_READER, OTHER_READER};
use crate::checks_mistakes::ledger_key;
use crate::checks_sets::required_path;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of};
use notchling_engine::checks::corrections::DAILY_CAP;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_engine::contract::transcripts::unread;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use serde_json::{json, Value};
use std::path::Path;

const NOT_OWN_PROJECT: &str = "An agent may read chat corrections only for the project it runs in.";

const USAGE: &str = "checks.corrections.request_set takes {\"path\": an absolute project folder, \"on\": true or false, \"reason\"?, \"consent\"?, \"dryRun\"?}";
const NO_CHANGE: &str = "Chat corrections are set that way already, so there is nothing to change.";

impl ChecksAsks {
    pub(super) fn corrections_request(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_path(args, ops::CHECKS_CORRECTIONS_REQUEST_SET)?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(USAGE))?;
        let project = root.display().to_string();
        let before = self.checks.corrections_state(&project)?;
        let reader = self.checks.corrections_reader_key();
        if before.on == on && (!on || before.reader == reader) {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        let inner = match (&reader, on) {
            (Some(key), true) => json!({"path": project, "on": true, "reader": key}),
            (None, true) => return Err(bad(NO_READER).with_reason("no_reader")),
            (_, false) => json!({"path": project, "on": false}),
        };
        if !on {
            if dry_run(args) {
                return Ok(
                    json!({"dryRun": true, "op": ops::CHECKS_CORRECTIONS_REQUEST_SET,
                    "would": "apply", "on": false, "error": null}),
                );
            }
            let reply = self.checks.corrections_set(&inner)?;
            return Ok(json!({"free": true, "state": "applied", "on": false,
                "project": reply["project"]}));
        }
        let request =
            json!({"op": ops::CHECKS_CORRECTIONS_REQUEST_SET, "project": project, "on": true});
        self.open_card(
            caller,
            args,
            ops::CHECKS_CORRECTIONS_REQUEST_SET,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#corrections"),
                request,
                change: json!({
                    "action": "corrections_set",
                    "project": project,
                    "on": true,
                    "apply": {"op": ops::CHECKS_CORRECTIONS_SET, "args": inner},
                }),
                facts: json!([
                    fact(
                        "consent-checks-corrections-on",
                        json!({"project": project, "cap": DAILY_CAP.to_string()})
                    ),
                    self.reader_fact(),
                    fact(
                        "consent-checks-corrections-not-read",
                        json!({"tools": unread().join(", ")})
                    ),
                ]),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    fn reader_fact(&self) -> Value {
        match self.checks.corrections_reader() {
            Some(pick) => json!(fact(
                "consent-checks-corrections-reader",
                json!({"reader": reader_title(&pick)}),
            )),
            None => json!(fact("consent-checks-corrections-no-reader", json!({}))),
        }
    }

    pub(super) fn corrections_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        self.checks
            .corrections_state(project)
            .map_err(|e| e.message)?;
        let asked = row.change["apply"]["args"]["reader"].as_str();
        if asked.is_some() && asked.map(str::to_string) != self.checks.corrections_reader_key() {
            return Err(OTHER_READER.to_string());
        }
        Ok(())
    }

    pub(crate) fn own_project(&self, caller: &Caller) -> Option<String> {
        self.consent
            .who(caller)
            .folder
            .as_deref()
            .filter(|f| Path::new(f).is_absolute())
            .map(ledger_key)
    }

    pub(super) fn corrections_read(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        if caller.tier == Tier::App {
            return self.checks.corrections_status(args, true);
        }
        let own = self
            .own_project(caller)
            .ok_or_else(|| forbidden(NOT_OWN_PROJECT, "not_own_project"))?;
        let args = match args.get("path").filter(|p| !p.is_null()) {
            Some(_) => args.clone(),
            None => json!({"path": own}),
        };
        if args["path"].as_str().map(ledger_key).as_deref() != Some(own.as_str()) {
            return Err(forbidden(NOT_OWN_PROJECT, "not_own_project"));
        }
        self.checks.corrections_status(&args, false)
    }
}
