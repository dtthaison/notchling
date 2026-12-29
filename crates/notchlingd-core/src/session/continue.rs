use super::*;
use notchling_engine::sessions::continue_on::{self, Mode, Refusal, Tool, Wish};

const CONTINUE_USAGE: &str = "session.continue takes {\"id\": text, \"account\": text, \"model\": text, \"tool\": \"claude\"|\"codex\"|\"agy\"}, with at least one of account, model and tool";

fn optional_word(args: &Value, key: &str) -> Result<Option<String>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if word_ok(s) => Ok(Some(s.clone())),
        _ => Err(bad(CONTINUE_USAGE)),
    }
}

fn refusal(why: Refusal) -> ApiError {
    let reason = match why {
        Refusal::NothingChosen => "usage",
        _ => "not_yet",
    };
    bad(why.message()).with_reason(reason)
}

impl SessionAsks {
    pub(super) fn continue_on(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let app = caller.tier == Tier::App && caller.client == ClientKind::App;
        if app {
            if !(self.acting)() {
                return Err(crate::acting_ops::switch_off(
                    "acting",
                    crate::acting::ACTING_OFF,
                ));
            }
        } else {
            self.gate(args)?;
        }
        let id = text_of(args, "id", CONTINUE_USAGE)?;
        let target = self.target_of(id, Some(Action::Continue))?;
        let account = optional_word(args, "account")?;
        let model = optional_word(args, "model")?;
        let to = match optional_word(args, "tool")? {
            None => None,
            Some(word) => Some(
                tool_word(&word)
                    .and_then(Tool::of_row)
                    .ok_or_else(|| bad(CONTINUE_USAGE))?,
            ),
        };
        let from = Tool::of_row(target.tool).ok_or_else(|| {
            bad("That can't be done to this kind of session.").with_reason("not_yet")
        })?;
        let wish = Wish {
            tool: to,
            account: account.as_deref(),
            model: model.as_deref(),
        };
        let mode = continue_on::mode(from, &wish).map_err(refusal)?;
        if let Mode::Handoff(tool) = mode {
            let to = notchling_engine::contract::Tool::parse(tool.word())
                .ok_or_else(|| bad(CONTINUE_USAGE))?;
            check_model(self.dir.as_ref(), to, model.as_deref())?;
        }
        let config_dir = match &account {
            None => None,
            Some(name) => Some(self.dir.account_dir(name).ok_or_else(|| {
                bad("No lane or account has that name.").with_reason("bad_value")
            })?),
        };
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, &target.folder)?;
        let relation = self.relation(&who, &target);
        if !app && relation == Relation::Own {
            return Err(
                bad("That's your own session: it can't continue itself.").with_reason("usage")
            );
        }
        if matches!(mode, Mode::Resume) && target.state == TargetState::Continued {
            return Err(self.went_on(&target));
        }
        let parent = who.session.clone().filter(|_| who.verified);
        let free =
            relation == Relation::Child && !self.stopped_by_another(&target, parent.as_deref());
        let mut change = Self::change_of(&target, Action::Continue, None, organization);
        if let Some(map) = change.as_object_mut() {
            map.insert(
                "mode".into(),
                json!(match mode {
                    Mode::Resume => "resume",
                    Mode::Handoff(_) => "handoff",
                }),
            );
            map.insert("account".into(), json!(account));
            map.insert("configDir".into(), json!(config_dir));
            map.insert("model".into(), json!(model));
            map.insert(
                "to".into(),
                json!(match mode {
                    Mode::Resume => target.tool,
                    Mode::Handoff(tool) => tool.word(),
                }),
            );
        }
        if dry_run(args) && (app || free) {
            return Ok(
                json!({"dryRun": true, "op": ops::SESSION_CONTINUE, "would": "apply",
                "change": change, "request": null, "error": null}),
            );
        }
        if app {
            let result = self.run_continue(&target, &change)?;
            return Ok(json!({"action": "continue", "session": target.id, "result": result}));
        }
        if free {
            let result = self.run_continue(&target, &change)?;
            return Ok(
                json!({"free": true, "action": "continue", "session": target.id, "result": result}),
            );
        }
        self.open(caller, args, Action::Continue, &target.id, change, false)
    }

    pub(super) fn run_continue(&self, target: &Target, change: &Value) -> Result<Value, ApiError> {
        let mut args = json!({"id": target.id});
        if let Some(model) = change["model"].as_str() {
            args["model"] = json!(model);
        }
        if change["account"].is_string() {
            args["config_dir"] = change["configDir"].clone();
        }
        if change["mode"] == json!("resume") {
            let resumed = (self.run)(ops::SESSION_RESUME, &args)?;
            self.keep_child(target, &resumed, &change["to"]);
            return Ok(resumed);
        }
        let gist = self.dir.gist(&target.id);
        let mut start = json!({"folder": target.folder});
        if change["account"].is_string() {
            start["config_dir"] = change["configDir"].clone();
        }
        if let Some(model) = change["model"].as_str() {
            start["flags"] = json!(["--model", model]);
        }
        let started = (self.run)(ops::SESSION_NEW, &start)?;
        let job = started["jobId"]
            .as_str()
            .filter(|j| !j.is_empty())
            .ok_or_else(|| ApiError::new(ErrorCode::Failed, "the session didn't start"))?
            .to_string();
        self.keep_child(target, &started, &change["to"]);
        let text = continue_on::handoff(&gist);
        let queued = (self.run)(ops::SESSION_SEND, &json!({"id": job, "text": text})).is_ok();
        Ok(
            json!({"jobId": job, "continuedFrom": target.id, "handoff": true,
            "messageQueued": queued}),
        )
    }
}
