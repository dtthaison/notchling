use super::features::shows;
use super::{bad, ChecksAsks, KEY_REUSED};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{dry_run, fact, shown};
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_locale as t;
use notchling_work::checks::card;
use notchling_work::checks::lessons::reason;
use serde_json::{json, Value};

const OP: &str = ops::CHECKS_LESSONS_REQUEST_SET;
const USAGE: &str = "checks.lessons.request_set takes {\"path\": an absolute project folder, \"lesson\": its id, \"on\": true or false, \"reason\"?, \"consent\"?, \"dryRun\"?}";

impl ChecksAsks {
    pub(super) fn lessons_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let text = |key: &str| args.get(key).and_then(Value::as_str);
        let path = text("path").ok_or_else(|| bad(USAGE))?;
        let id = text("lesson").ok_or_else(|| bad(USAGE))?;
        let on = args.get("on").and_then(Value::as_bool);
        let on = on.ok_or_else(|| bad(USAGE))?;
        let (given, _, key) = options(args);
        let why = text("reason").or(given.as_deref()).and_then(reason);
        let mut inner = json!({"path": path, "lesson": id, "on": on});
        if let Some(why) = &why {
            inner["reason"] = json!(why);
        }
        if caller.tier == Tier::App {
            if dry_run(args) {
                self.checks.lesson_asked(&inner)?;
                return Ok(json!({"dryRun": true, "op": OP, "would": "apply",
                    "change": inner, "error": null}));
            }
            let mut reply = self.checks.lessons_set(&inner)?;
            reply["free"] = json!(true);
            reply["state"] = json!("applied");
            return Ok(reply);
        }
        let project = self.checks.lesson_folder(&inner)?;
        inner["path"] = json!(project);
        let mut request = inner.clone();
        request["op"] = json!(OP);
        let key = key.filter(|key| !key.is_empty() && !dry_run(args));
        if let Some(key) = key {
            match self.consent.earlier(caller, CHECKS_APPROVE, &key)? {
                Some(first) if first.request == request => return Ok(shown(&self.consent, &first)),
                Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                None => {}
            }
        }
        if !shows(&project, card::PROJECT) {
            return Err(bad(t::settings::checks_lessons_unshown()).with_reason("too_long"));
        }
        let asked = self.checks.lesson_asked(&inner)?;
        if asked.same {
            let said = match on {
                true => t::settings::checks_lessons_not_off_now(&asked.title),
                false => t::settings::checks_lessons_off_already(&asked.title),
            };
            return Err(bad(&said).with_reason("no_change"));
        }
        let mut args = args.clone();
        if let Some(why) = &why {
            let consent = args["consent"].as_object().cloned();
            let mut consent = consent.unwrap_or_default();
            consent.insert("reason".to_string(), json!(why));
            args["consent"] = Value::Object(consent);
        }
        inner["byAgent"] = json!(true);
        inner["expected"] = asked.now.clone();
        let line = match on {
            true => "consent-checks-lesson-on",
            false => "consent-checks-lesson-off",
        };
        let mut facts = vec![fact(
            line,
            json!({"project": project, "lesson": asked.title}),
        )];
        if asked.ready {
            let line = match asked.carried {
                true => "consent-checks-lesson-carried",
                false => "consent-checks-lesson-ready",
            };
            facts.push(fact(line, json!({})));
        }
        if let Some(why) = &asked.why {
            facts.push(fact("consent-checks-lesson-why", json!({ "why": why })));
        }
        self.open_card(
            caller,
            &args,
            OP,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#lesson-{id}"),
                request,
                change: json!({
                    "action": "lesson_set",
                    "project": project,
                    "lesson": id,
                    "title": asked.title,
                    "on": on,
                    "was": asked.now,
                    "apply": {"op": ops::CHECKS_LESSONS_SET, "args": inner},
                }),
                facts: Value::Array(facts),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(&args),
            },
        )
    }

    pub(super) fn lesson_fits(&self, row: &Consent) -> Result<(), String> {
        let asked = self.checks.lesson_asked(&row.change["apply"]["args"]);
        let asked = asked.map_err(|e| e.message.trim_end_matches('.').to_string())?;
        match asked.now == row.change["was"] {
            true => Ok(()),
            false => Err(t::settings::checks_lessons_changed().to_string()),
        }
    }
}
