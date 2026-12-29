use super::*;

use crate::command_routes;
use notchling_engine::contract::chrome::{Adapter, Apply};
use notchling_engine::contract::commands::{split, unknown_among, SlashRoute};
use notchling_engine::contract::ToolCommands;

const CHOOSE_USAGE: &str = "session.choose takes {\"id\": text, \"answers\": [[option numbers] or text, one per question], \"question\": {\"items\": [{\"question\": text, \"options\": [text]}]}, \"askId\": text}";
const RUN_USAGE: &str =
    "session.run takes {\"id\": text, \"command\": \"/command with its arguments\"}";
const PICK_USAGE: &str =
    "session.pick takes {\"id\": text, \"number\": 1 to 9} or {\"id\": text, \"dismiss\": true}";
const BROWSE_USAGE: &str = "session.browse takes {\"id\": text, \"on\": true|false}";
const TUNE_USAGE: &str = "session.tune takes {\"id\": text, \"option\": text, \"value\": text}";
const STILL_LOADING: &str = "That session is still loading. Try again in a moment.";
const OTHER_OPTIONS: &str =
    "Those aren't the open question's options. Leave --question out to use them.";
const COMMAND_BYTES: usize = 2_000;
const MAX_ITEMS: usize = 8;
const MAX_OPTIONS: usize = 30;
const NEVER_COMMANDS: [&str; 4] = [
    "/permissions",
    "/permission-mode",
    "/allowed-tools",
    "/permission",
];
const NEVER_WORDS: [&str; 5] = [
    "bypasspermissions",
    "dangerously",
    "skip-permissions",
    "skippermissions",
    "skip_permissions",
];
const NEVER_OPTION_WORDS: [&str; 3] = ["permission", "bypass", "yolo"];

fn never() -> ApiError {
    forbidden(NEVER_PROMPTS, "never")
}

fn loosens(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    NEVER_WORDS.iter().any(|w| low.contains(w))
}

fn loosens_option(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    loosens(text) || NEVER_OPTION_WORDS.iter().any(|w| low.contains(w))
}

pub(super) fn loosening_command(command: &str) -> bool {
    let name = command
        .trim()
        .strip_prefix('/')
        .unwrap_or_default()
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    NEVER_COMMANDS.contains(&format!("/{name}").as_str()) || loosens(command)
}

fn slash_command(args: &Value, usage: &str) -> Result<String, ApiError> {
    let command = text_of(args, "command", usage)?.trim().to_string();
    let name = command.strip_prefix('/').unwrap_or_default();
    let first = name.split(char::is_whitespace).next().unwrap_or_default();
    let tidy = !first.is_empty()
        && first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
    if command.len() > COMMAND_BYTES || !tidy || command.contains(['\n', '\r', '\0']) {
        return Err(bad(usage));
    }
    Ok(command)
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn clean_items(raw: &Value) -> Option<Vec<Value>> {
    let list = raw
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= MAX_ITEMS)?;
    list.iter()
        .map(|item| {
            let question = item.get("question").and_then(Value::as_str)?;
            if question.trim().is_empty() || question.len() > MESSAGE_BYTES {
                return None;
            }
            let options = strings(item.get("options"));
            if options.len() > MAX_OPTIONS || options.iter().any(|o| o.len() > 1_000) {
                return None;
            }
            Some(json!({
                "header": item.get("header").and_then(Value::as_str).unwrap_or_default(),
                "question": question,
                "options": options,
                "details": strings(item.get("details")),
                "multiSelect": item.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
            }))
        })
        .collect()
}

fn question_key(items: &Value) -> Vec<(String, Vec<String>)> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            (
                item.get("question")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                strings(item.get("options")),
            )
        })
        .collect()
}

fn options_of(items: &[Value]) -> Vec<Vec<String>> {
    items
        .iter()
        .map(|item| strings(item.get("options")))
        .collect()
}

fn chosen(items: &[Value], answers: &[Value]) -> Result<Vec<String>, ApiError> {
    if items.len() != answers.len() {
        return Err(bad(CHOOSE_USAGE));
    }
    items
        .iter()
        .zip(answers)
        .map(|(item, answer)| match answer {
            Value::String(text) if !text.trim().is_empty() && text.len() <= MESSAGE_BYTES => {
                Ok(text.clone())
            }
            Value::Array(numbers) => {
                let options = strings(item.get("options"));
                let multi = item["multiSelect"] == json!(true);
                if numbers.is_empty() || (!multi && numbers.len() != 1) {
                    return Err(bad(CHOOSE_USAGE));
                }
                let labels: Option<Vec<String>> = numbers
                    .iter()
                    .map(|n| {
                        let n = usize::try_from(n.as_u64()?).ok()?;
                        options.get(n.checked_sub(1)?).cloned()
                    })
                    .collect();
                labels
                    .map(|l| l.join(", "))
                    .ok_or_else(|| bad(CHOOSE_USAGE))
            }
            _ => Err(bad(CHOOSE_USAGE)),
        })
        .collect()
}

fn dialog_option(dialog: &Value, number: u64) -> Option<String> {
    dialog
        .get("options")
        .and_then(Value::as_array)?
        .iter()
        .find(|o| o.get("number").and_then(Value::as_u64) == Some(number))
        .and_then(|o| o.get("label").and_then(Value::as_str))
        .map(str::to_string)
}

pub(crate) fn next_turn_op(change: &Value) -> Option<&'static str> {
    change["tool"]
        .as_str()
        .and_then(notchling_engine::contract::Tool::parse)
        .and_then(notchling_engine::contract::chrome::adapter)
        .filter(|a| a.apply == Apply::NextTurn)
        .and_then(|a| a.next_turn_op)
}

fn browse_adapter(tool: &str) -> Result<Adapter, ApiError> {
    let adapter = notchling_engine::contract::Tool::parse(tool)
        .and_then(notchling_engine::contract::chrome::adapter)
        .filter(|a| a.supported() && (a.apply != Apply::NextTurn || a.next_turn_op.is_some()))
        .ok_or_else(|| bad("That kind of session can't use Chrome.").with_reason("not_yet"))?;
    Ok(adapter)
}

impl SessionAsks {
    fn aimed(
        &self,
        caller: &Caller,
        args: &Value,
        usage: &str,
        tool: &str,
    ) -> Result<(Target, String), ApiError> {
        let id = text_of(args, "id", usage)?;
        let target = self.target_of(id, (tool == "notchling").then_some(Action::Choose))?;
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, &target.folder)?;
        if target.tool != tool {
            return Err(bad("That can't be done to this kind of session.").with_reason("not_yet"));
        }
        Ok((target, organization))
    }

    fn raise(
        &self,
        caller: &Caller,
        args: &Value,
        action: Action,
        aimed: (Target, String),
        extra: Value,
    ) -> Result<Value, ApiError> {
        let (target, organization) = aimed;
        let mut change = json!({
            "action": action.word(), "tool": target.tool, "folder": target.folder,
            "name": target.name, "session": target.id, "organization": organization,
        });
        if let (Some(into), Some(from)) = (change.as_object_mut(), extra.as_object()) {
            into.extend(from.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        self.open(caller, args, action, &target.id, change, false)
    }

    fn read_question(&self, id: &str) -> Option<(Vec<Value>, Option<Value>)> {
        let reply = (self.run)(ops::SESSION_QUESTION, &json!({"id": id})).ok()?;
        let items = clean_items(reply.get("items")?)?;
        Some((items, reply.get("askId").cloned()))
    }

    fn read_dialog(&self, id: &str) -> Result<Value, ApiError> {
        let reply = (self.run)(ops::SESSION_DIALOG, &json!({"id": id}))?;
        match reply.get("dialog").filter(|d| !d.is_null()) {
            Some(dialog) => Ok(dialog.clone()),
            None if reply.get("busy").and_then(Value::as_bool) == Some(true) => {
                Err(bad("The session is busy. Try again.").with_reason("busy"))
            }
            None => Err(bad("No dialog is open in that session.").with_reason("no_dialog")),
        }
    }

    pub(super) fn choose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let answers = args
            .get("answers")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty() && a.len() <= MAX_ITEMS)
            .ok_or_else(|| bad(CHOOSE_USAGE))?;
        self.gate(args)?;
        let hosted =
            text_of(args, "id", CHOOSE_USAGE).is_ok_and(crate::outbox_ops::is_notchling_row);
        let tool = if hosted { "notchling" } else { "claude" };
        let sent = match args.get("askId").filter(|_| hosted) {
            None | Some(Value::Null) => None,
            Some(Value::String(ask)) => Some(ask.as_str()),
            Some(_) => return Err(bad(CHOOSE_USAGE)),
        };
        let aimed = self.aimed(caller, args, CHOOSE_USAGE, tool)?;
        let given = match args.get("question").and_then(|q| q.get("items")) {
            Some(raw) => Some(clean_items(raw).ok_or_else(|| bad(CHOOSE_USAGE))?),
            None => None,
        };
        let open = (hosted || given.is_none())
            .then(|| self.read_question(&aimed.0.id))
            .flatten();
        let open_ask = open.as_ref().and_then(|(_, ask)| ask.as_ref()?.as_str());
        if sent.is_some_and(|sent| open_ask != Some(sent)) {
            return Err(crate::agent_cards::already());
        }
        let no_question = || bad("No question is open in that session.").with_reason("no_question");
        let (items, ask) = match given {
            Some(items) if hosted => {
                let (open, ask) = open.ok_or_else(no_question)?;
                if sent.is_some() {
                    if options_of(&open) != options_of(&items) {
                        return Err(bad(OTHER_OPTIONS).with_reason("no_question"));
                    }
                } else if question_key(&json!(open)) != question_key(&json!(items)) {
                    return Err(no_question());
                }
                (open, ask)
            }
            Some(items) => (items, None),
            None => open.ok_or_else(no_question)?,
        };
        let labels = chosen(&items, answers)?;
        if labels.iter().any(|l| loosens_option(l)) {
            return Err(never());
        }
        let shown: Vec<String> = items
            .iter()
            .zip(&labels)
            .map(|(item, label)| format!("{}: {label}", item["question"].as_str().unwrap_or("")))
            .collect();
        let mut extra = json!({
            "question": {"items": items, "answers": answers},
            "message": shown.join("\n"),
        });
        if let Some(ask) = ask {
            extra["askId"] = ask;
        }
        self.raise(caller, args, Action::Choose, aimed, extra)
    }

    pub(super) fn run_command(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let command = slash_command(args, RUN_USAGE)?;
        if loosening_command(&command) {
            return Err(never());
        }
        self.gate(args)?;
        let id = text_of(args, "id", RUN_USAGE)?;
        let target = self.target_of(id, Some(Action::Run))?;
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, &target.folder)?;
        let tool = Self::tool_of_target(&target)?;
        let (name, rest) = split(&command);
        let route = tool.slash_route(name, rest);
        let mut unknown = false;
        if let Some(listed) = self.listed(&target) {
            let listed = listed.map_err(|why| command_routes::not_loaded(why, tool))?;
            unknown = unknown_among(&command, &listed).is_some();
            if unknown && tool.lists_every_command() {
                return Err(command_routes::unknown(name, tool));
            }
            let off = |c: &notchling_engine::contract::commands::Command| {
                !c.available && c.name.eq_ignore_ascii_case(name)
            };
            if listed.iter().any(off) {
                return Err(command_routes::unavailable());
            }
        }
        if let Some(refused) = command_routes::for_the_app(tool, name, route) {
            return Err(refused);
        }
        if let SlashRoute::Option(option) = route {
            if rest.is_empty() {
                return Err(command_routes::needs_value(name, route));
            }
            let mut tuned = args.clone();
            tuned["option"] = json!(option);
            tuned["value"] = json!(rest);
            return self.tune(caller, &tuned);
        }
        let mut extra = json!({"message": command});
        if unknown {
            extra["unknownCommand"] = json!(true);
        }
        self.raise(caller, args, Action::Run, (target, organization), extra)
    }

    pub(super) fn pick(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let dismiss = args.get("dismiss").and_then(Value::as_bool) == Some(true);
        let number = args
            .get("number")
            .and_then(Value::as_u64)
            .filter(|n| (1..=9).contains(n));
        if dismiss == number.is_some() {
            return Err(bad(PICK_USAGE));
        }
        self.gate(args)?;
        let aimed = self.aimed(caller, args, PICK_USAGE, "claude")?;
        let dialog = self.read_dialog(&aimed.0.id)?;
        let title = dialog["title"].as_str().unwrap_or_default().to_string();
        let extra = match number {
            Some(n) => {
                let label = dialog_option(&dialog, n).ok_or_else(|| {
                    bad("The dialog has no such option.").with_reason("bad_value")
                })?;
                if loosens_option(&label) {
                    return Err(never());
                }
                json!({"dismiss": false, "number": n, "title": title, "label": label,
                    "message": format!("{title}\n{n}. {label}")})
            }
            None => json!({"dismiss": true, "title": title, "message": title}),
        };
        self.raise(caller, args, Action::Pick, aimed, extra)
    }

    pub(super) fn browse(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(BROWSE_USAGE))?;
        self.gate(args)?;
        let id = text_of(args, "id", BROWSE_USAGE)?;
        let adapter = browse_adapter(self.target_of(id, None)?.tool)?;
        let aimed = self.aimed(caller, args, BROWSE_USAGE, adapter.tool.name())?;
        let message = match (adapter.apply, on) {
            (Apply::Restart, true) => "/chrome",
            (Apply::Restart, false) => "/chrome off",
            (Apply::NextTurn, true) => "Chrome on from the next turn",
            (Apply::NextTurn, false) => "Chrome off from the next turn",
        };
        let mut reply = self.raise(
            caller,
            args,
            Action::Browse,
            aimed,
            json!({"on": on, "message": message}),
        )?;
        if adapter.apply == Apply::NextTurn {
            reply["applies"] = json!(adapter.apply.word());
        }
        Ok(reply)
    }

    pub(super) fn tune(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let word = |key: &str| -> Result<String, ApiError> {
            let text = text_of(args, key, TUNE_USAGE)?;
            if word_ok(text) {
                Ok(text.to_string())
            } else {
                Err(bad(TUNE_USAGE))
            }
        };
        let (option, value) = (word("option")?, word("value")?);
        if loosens_option(&option) || loosens_option(&value) {
            return Err(never());
        }
        let tool = match args.get("id").and_then(Value::as_str) {
            Some(id) if crate::outbox_ops::is_notchling_row(id) => "notchling",
            _ => "antigravity",
        };
        if tool == "notchling" {
            if !crate::agent_options::OPTIONS.contains(&option.as_str()) {
                return Err(bad(TUNE_USAGE).with_reason("bad_value"));
            }
            if option == "mode" && value.eq_ignore_ascii_case("full") {
                return Err(forbidden(NEVER_FULL, "never"));
            }
            if option == "mode" && value.eq_ignore_ascii_case("auto") {
                return Err(forbidden(NEVER_AUTO, "never"));
            }
            crate::agent_options::shaped_value(&option, &value)?;
        }
        self.gate(args)?;
        let aimed = self.aimed(caller, args, TUNE_USAGE, tool)?;
        if tool == "notchling" && option == "model" {
            let id = text_of(args, "id", TUNE_USAGE)?;
            match self.dir.session_models(id) {
                Offered::Live(models) => crate::agent_options::model_offered(&models, &value)?,
                Offered::Loading => {
                    return Err(bad(STILL_LOADING).with_reason("usage"));
                }
                Offered::Closed => {
                    let listed = self
                        .dir
                        .session_endpoint(id)
                        .and_then(|name| self.dir.endpoint(&name))
                        .ok_or_else(|| {
                            bad("That session's endpoint isn't saved.").with_reason("bad_value")
                        })?;
                    crate::agent_options::model_listed(&listed, &value)?;
                }
            }
        }
        self.raise(
            caller,
            args,
            Action::Tune,
            aimed,
            json!({"option": option, "value": value, "message": format!("{option} = {value}")}),
        )
    }

    pub(super) fn act(&self, action: Action, row: &Consent, id: &str) -> Result<Value, ApiError> {
        let change = &row.change;
        match action {
            Action::Run => (self.run)(
                ops::SESSION_COMMAND,
                &json!({"id": id, "command": change["message"]}),
            ),
            Action::Browse => {
                if let Some(op) = next_turn_op(change) {
                    return (self.run)(op, &json!({"id": id, "on": change["on"]}));
                }
                let command = if change["on"] == json!(true) {
                    "/chrome"
                } else {
                    "/chrome off"
                };
                (self.run)(ops::SESSION_COMMAND, &json!({"id": id, "command": command}))
            }
            Action::Pick if change["dismiss"] == json!(true) => {
                (self.run)(ops::SESSION_DIALOG_DISMISS, &json!({"id": id}))
            }
            Action::Pick => (self.run)(
                ops::SESSION_DIALOG_PICK,
                &json!({"id": id, "title": change["title"], "number": change["number"],
                    "label": change["label"]}),
            ),
            Action::Choose => {
                let mut answer = json!({"id": id, "answers": change["question"]["answers"],
                    "question": {"items": change["question"]["items"]}});
                if let Some(ask) = change.get("askId") {
                    answer["askId"] = ask.clone();
                }
                (self.run)(ops::SESSION_ANSWER, &answer)
            }
            Action::Tune if change["tool"] == json!("notchling") => (self.run)(
                ops::AGENT_SET_OPTION,
                &json!({"id": id, "config": change["option"], "value": change["value"]}),
            ),
            Action::Tune => (self.run)(
                ops::AGY_SET_OPTION,
                &json!({"id": id, "option": change["option"], "value": change["value"]}),
            ),
            _ => Err(ApiError::internal("not a session act")),
        }
    }

    pub(super) fn unchanged(&self, row: &Consent, id: &str) -> Result<(), String> {
        let change = &row.change;
        match change["action"].as_str() {
            Some("pick") => {
                let dialog = self.read_dialog(id).map_err(|e| e.message)?;
                if dialog["title"] != change["title"] {
                    return Err("the dialog changed".to_string());
                }
                if change["dismiss"] != json!(true) {
                    let now = change["number"]
                        .as_u64()
                        .and_then(|n| dialog_option(&dialog, n));
                    if now.as_deref() != change["label"].as_str() {
                        return Err("the dialog changed".to_string());
                    }
                }
                Ok(())
            }
            Some("choose") => {
                let now = (self.run)(ops::SESSION_QUESTION, &json!({"id": id}))
                    .map_err(|_| "the question is gone".to_string())?;
                let asked = &change["question"]["items"];
                let screen = now.get("items").unwrap_or(&Value::Null);
                if question_key(asked) == question_key(screen) {
                    Ok(())
                } else {
                    Err("the question changed".to_string())
                }
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stopper {
    Parent,
    SomebodyElse,
    Nobody,
}

impl SessionAsks {
    pub(super) fn names_of(target: &Target) -> impl Iterator<Item = &String> {
        std::iter::once(&target.id).chain(&target.also)
    }

    pub(super) fn stopper(&self, target: &Target, parent: Option<&str>) -> Stopper {
        if let Some(saved) = self.dir.saved_stop(target) {
            return Self::stopper_from(target, saved, parent);
        }
        let told: Vec<Child> = Self::names_of(target)
            .filter_map(|id| self.children.get(id))
            .filter(|child| child.stopped_ms.is_some())
            .collect();
        let stop = self.dir.stop_of(target);
        let parents = told.iter().any(|child| child.stop == stop);
        let may_run = matches!(target.state, TargetState::Running | TargetState::Unsure);
        let runs = (may_run || self.dir.starting(target)) && self.dir.keeps_stops(target);
        match (&stop, parents) {
            (Some(_), false) => Stopper::SomebodyElse,
            (None, _) if target.state == TargetState::Stopped => Stopper::SomebodyElse,
            (_, true) if !runs => Stopper::Parent,
            _ => Stopper::Nobody,
        }
    }

    pub(super) fn stopper_from(
        target: &Target,
        saved: Result<Option<notchling_engine::outbox::StopRecord>, String>,
        parent: Option<&str>,
    ) -> Stopper {
        match saved {
            Ok(Some(record)) => match (&record.by, parent) {
                (notchling_engine::outbox::StopBy::Agent { session: Some(by) }, Some(parent))
                    if by == parent =>
                {
                    Stopper::Parent
                }
                _ => Stopper::SomebodyElse,
            },
            Ok(None) if target.state == TargetState::Stopped => Stopper::SomebodyElse,
            Ok(None) => Stopper::Nobody,
            Err(_) => Stopper::SomebodyElse,
        }
    }

    pub(super) fn stopped_by_another(&self, target: &Target, parent: Option<&str>) -> bool {
        self.stopper(target, parent) == Stopper::SomebodyElse
    }

    pub(super) fn went_on(&self, target: &Target) -> ApiError {
        match self.dir.continued_in(target) {
            Some(later) => crate::control_ops::went_on(&later),
            None => bad(notchling_locale::chat::session_resume_unsure()).with_reason("usage"),
        }
    }

    pub(super) fn cannot_tell(&self, target: &Target) -> ApiError {
        if self.dir.starting(target) {
            return crate::control_ops::starting();
        }
        bad(notchling_locale::chat::session_resume_unsure()).with_reason("usage")
    }

    pub(super) fn check_resumable(&self, target: &Target, own: bool) -> Result<(), ApiError> {
        let hosted = target.tool == "notchling";
        if !hosted && target.tool != "claude" {
            return Err(bad("That can't be done to this kind of session.").with_reason("not_yet"));
        }
        if own || target.state == TargetState::Running {
            return Err(bad("That session is still running.").with_reason("usage"));
        }
        if target.state == TargetState::Continued {
            return Err(self.went_on(target));
        }
        if target.state == TargetState::Unsure {
            return Err(self.cannot_tell(target));
        }
        if !hosted && !matches!(target.state, TargetState::Resumable | TargetState::Stopped) {
            return Err(
                bad("Only an ended Claude Code session can be resumed.").with_reason("usage")
            );
        }
        Ok(())
    }
}
