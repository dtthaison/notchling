use super::{bad, ChecksAsks};
use crate::checks_corrections::reader_title;
use crate::checks_sets::required_path;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{dry_run, fact, session_of};
use notchling_engine::checks::corrections::DAILY_CAP;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_engine::contract::transcripts::unread;
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Value};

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
        if before.on == on {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        let inner = json!({"path": project, "on": on});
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
            .map(|_| ())
            .map_err(|e| e.message)
    }
}
