use crate::bots_acts::PRIORITIES;
use crate::bots_ops::{bad, need, refuse, store_error, text_of, BotsOps};
use notchling_engine::bots::{ItemEvent, LogEvent, Outcome, State, Task, TaskStatus, WorkItem};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use serde_json::{json, Value};

pub const PROPOSALS_PER_DAY: u32 = 10;
pub const NOTE_CHARS: usize = 500;
pub const NOTES_PER_DAY: u32 = 100;
pub const AGENT_NOTES_PER_ITEM: u32 = 50;
pub const TASK_TITLE_CHARS: usize = 120;
pub const MAX_TASKS: usize = 20;
const TITLE_CHARS: usize = 200;
const KEY_BYTES: usize = 128;
const KIND_CHARS: usize = 32;
const LIST_MAX: usize = 200;
const EVENTS: u32 = 50;
const PROPOSE_USAGE: &str = "work.propose takes {\"project\": text, \"title\": text, \"kind\": text, \"dedupeKey\": text, \"parent\": id?, \"why\": text?, \"bot\": text?}";
const TASK_USAGE: &str = "work.task.add takes {\"id\": text, \"title\": text, \"run\": text?}; work.task.update takes {\"id\": text, \"task\": number, \"status\": \"todo\"|\"doing\"|\"done\"|\"skipped\"?, \"title\": text?, \"run\": text?}";
const NOTE_USAGE: &str = "work.note takes {\"id\": text, \"text\": text}";
const REPORT_USAGE: &str = "work.report takes {\"id\": text, \"outcome\": \"pass\"|\"issues\"|\"blocked\", \"summary\": text?, \"run\": text?}";

pub(crate) fn item_json(i: &WorkItem, tasks: &[Task]) -> Value {
    let done = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .count();
    json!({
        "id": i.id,
        "project": i.project,
        "parent": i.parent,
        "kind": i.kind,
        "title": i.title,
        "state": i.state.as_text(),
        "owner": i.owner,
        "priority": i.priority,
        "dedupeKey": i.dedupe_key,
        "links": i.links,
        "createdMs": i.created,
        "updatedMs": i.updated,
        "tasks": {"done": done, "total": tasks.len()},
    })
}

fn event_json(e: &LogEvent) -> Value {
    json!({
        "atMs": e.at,
        "kind": e.kind.as_str(),
        "from": e.from.map(State::as_text),
        "to": e.to.map(State::as_text),
        "run": e.run,
        "count": e.count,
    })
}

fn task_json(t: &Task) -> Value {
    json!({"n": t.id, "title": t.title, "status": t.status.as_str()})
}

fn clean(text: &str, cap: usize, usage: &str) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > cap {
        return Err(bad(usage).with_reason("bad_value"));
    }
    Ok(text.to_string())
}

impl BotsOps {
    pub(crate) fn work(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::WORK_LIST => self.work_list(caller, args),
            ops::WORK_GET => self.work_get(caller, args),
            ops::WORK_PROPOSE => self.work_propose(caller, args),
            ops::WORK_TASK_ADD => self.task_add(caller, args),
            ops::WORK_TASK_UPDATE => self.task_update(caller, args),
            ops::WORK_NOTE => self.work_note(caller, args),
            ops::WORK_REPORT => self.work_report(caller, args),
            ops::WORK_STEER => self.work_steer(caller, args),
            ops::WORK_PRIORITY_SET => self.work_priority(caller, args),
            ops::WORK_APPROVE => self.change(caller, args, ItemEvent::Approved, true),
            ops::WORK_REJECT => self.change(caller, args, ItemEvent::Closed, false),
            ops::WORK_STOP => self.change(caller, args, ItemEvent::Stop, false),
            ops::WORK_PARK => {
                let until = args
                    .get("until")
                    .and_then(Value::as_i64)
                    .unwrap_or(i64::MAX);
                self.change(
                    caller,
                    args,
                    ItemEvent::LimitHit { resets_at: until },
                    false,
                )
            }
            ops::WORK_RETRY => self.work_retry(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }

    fn item_of(&self, caller: &Caller, args: &Value) -> Result<WorkItem, ApiError> {
        let id = need(args, "id", "name the item with {\"id\": text}")?;
        let item = self
            .store
            .get_item(id)
            .map_err(store_error)?
            .ok_or_else(|| bad("There is no such item.").with_reason("no_item"))?;
        self.visible(caller, &item.project)
            .map_err(|_| bad("There is no such item.").with_reason("no_item"))?;
        Ok(item)
    }

    fn work_list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.visible(caller, project)?;
        }
        let state = match text_of(args, "state") {
            Some(text) => Some(
                State::parse(text)
                    .ok_or_else(|| bad("That is not a state.").with_reason("bad_value"))?,
            ),
            None => None,
        };
        let mut items = self.store.list_items(project, state).map_err(store_error)?;
        items.retain(|i| self.sees(caller, &i.project).unwrap_or(false));
        items.sort_by_key(|i| std::cmp::Reverse(i.updated));
        items.truncate(LIST_MAX);
        let mut out = Vec::new();
        for item in &items {
            let tasks = self.store.list_tasks(&item.id).map_err(store_error)?;
            out.push(item_json(item, &tasks));
        }
        Ok(json!({"items": out}))
    }

    fn work_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        let tasks = self.store.list_tasks(&item.id).map_err(store_error)?;
        let app = caller.tier == Tier::App;
        let notes: Vec<Value> = self
            .store
            .notes(&item.id, None)
            .map_err(store_error)?
            .iter()
            .map(|n| {
                let hidden = n.kind == "steer" && !app;
                json!({"n": n.n, "kind": n.kind, "by": n.by, "atMs": n.at,
                    "text": if hidden { Value::Null } else { json!(n.text) }})
            })
            .collect();
        let events: Vec<Value> = self
            .store
            .recent_events(&item.id, EVENTS)
            .map_err(store_error)?
            .iter()
            .map(event_json)
            .collect();
        let lease = self.store.lease(&item.id).map_err(store_error)?;
        let mut out = item_json(&item, &tasks);
        out["taskList"] = json!(tasks.iter().map(task_json).collect::<Vec<_>>());
        out["notes"] = json!(notes);
        out["events"] = json!(events);
        out["lease"] = json!(lease.map(|l| json!({"holder": l.holder, "expiresMs": l.expires})));
        Ok(out)
    }

    fn work_propose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let project = need(args, "project", PROPOSE_USAGE)?;
        let title = clean(
            need(args, "title", PROPOSE_USAGE)?,
            TITLE_CHARS,
            PROPOSE_USAGE,
        )?;
        let kind = need(args, "kind", PROPOSE_USAGE)?;
        let key = need(args, "dedupeKey", PROPOSE_USAGE)?;
        let kind_ok = kind.chars().count() <= KIND_CHARS
            && kind
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if !kind_ok || key.len() > KEY_BYTES {
            return Err(bad(PROPOSE_USAGE).with_reason("bad_value"));
        }
        let why = match text_of(args, "why") {
            Some(text) => Some(clean(text, NOTE_CHARS, PROPOSE_USAGE)?),
            None => None,
        };
        if self
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?
            .is_empty()
        {
            return Err(bad("There is no such project.").with_reason("no_project"));
        }
        self.visible(caller, project)?;
        let parent = match text_of(args, "parent") {
            Some(id) => {
                let found = self.store.get_item(id).map_err(store_error)?;
                if found.as_ref().is_none_or(|p| p.project != project) {
                    return Err(bad("There is no such parent.").with_reason("no_item"));
                }
                Some(id.to_string())
            }
            None => None,
        };
        if let Some(id) = self.store.item_by_key(project, key).map_err(store_error)? {
            return Ok(json!({"id": id, "state": "proposed", "created": false,
                "dedupeKey": key, "duplicateOf": id}));
        }
        let bot = text_of(args, "bot");
        let who = self.caller_key(caller, self.known(project, bot));
        if !self
            .store
            .take_quota(&who, "work.propose", PROPOSALS_PER_DAY, self.now())
            .map_err(store_error)?
        {
            return Err(refuse("That is enough proposals for today.", "cap")
                .with_field("capPerDay", json!(PROPOSALS_PER_DAY)));
        }
        let now = self.now();
        let digest = sha256_hex(format!("{project}\0{key}").as_bytes());
        let id = format!("w-{}", &digest[..12]);
        let inserted = self
            .store
            .insert_item(&WorkItem {
                id: id.clone(),
                project: project.to_string(),
                parent,
                kind: kind.to_string(),
                title,
                state: State::Proposed,
                owner: None,
                priority: "normal".to_string(),
                dedupe_key: Some(key.to_string()),
                links: Vec::new(),
                created: now,
                updated: now,
            })
            .map_err(store_error)?;
        if !inserted.fresh {
            return Ok(
                json!({"id": inserted.id, "state": "proposed", "created": false,
                "dedupeKey": key, "duplicateOf": inserted.id}),
            );
        }
        if let Some(why) = why {
            self.store
                .add_note(&id, "why", &who, &why, now)
                .map_err(store_error)?;
        }
        Ok(json!({"id": id, "state": "proposed", "created": true, "dedupeKey": key}))
    }

    fn known<'a>(&self, project: &str, bot: Option<&'a str>) -> Option<&'a str> {
        let bot = bot?;
        let found = self.store.list_instances(Some(project), None).ok()?;
        found.iter().any(|i| i.bot == bot).then_some(bot)
    }

    fn holder_or_app(
        &self,
        caller: &Caller,
        item: &WorkItem,
        args: &Value,
    ) -> Result<(), ApiError> {
        if caller.tier == Tier::App {
            return Ok(());
        }
        let run = text_of(args, "run");
        let lease = self.store.lease(&item.id).map_err(store_error)?;
        match (run, lease) {
            (Some(run), Some(l)) if l.holder == run && l.expires > self.now() => Ok(()),
            _ => Err(refuse(
                "Only the run that holds the item may do that.",
                "no_lease",
            )),
        }
    }

    fn task_add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        self.holder_or_app(caller, &item, args)?;
        let title = clean(
            need(args, "title", TASK_USAGE)?,
            TASK_TITLE_CHARS,
            TASK_USAGE,
        )?;
        let tasks = self.store.list_tasks(&item.id).map_err(store_error)?;
        if tasks.len() >= MAX_TASKS {
            return Err(bad("An item has at most 20 tasks.").with_reason("too_many"));
        }
        let next = tasks
            .iter()
            .filter_map(|t| t.id.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        let task = Task {
            item: item.id.clone(),
            id: next.to_string(),
            title,
            status: TaskStatus::Todo,
            order: next,
        };
        self.store.add_task(&task).map_err(store_error)?;
        Ok(json!({"task": task_json(&task), "done": 0, "total": tasks.len() + 1}))
    }

    fn task_update(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        self.holder_or_app(caller, &item, args)?;
        let n = match args.get("task") {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => return Err(bad(TASK_USAGE)),
        };
        let status = match text_of(args, "status") {
            Some(text) => Some(TaskStatus::parse(text).ok_or_else(|| bad(TASK_USAGE))?),
            None => None,
        };
        let title = match text_of(args, "title") {
            Some(text) => Some(clean(text, TASK_TITLE_CHARS, TASK_USAGE)?),
            None => None,
        };
        if status.is_none() && title.is_none() {
            return Err(bad(TASK_USAGE));
        }
        let mut tasks = self.store.list_tasks(&item.id).map_err(store_error)?;
        let Some(found) = tasks.iter_mut().find(|t| t.id == n) else {
            return Err(bad("There is no such task.").with_reason("no_task"));
        };
        if let Some(title) = title {
            found.title = title;
        }
        if let Some(status) = status {
            found.status = status;
        }
        self.store.add_task(found).map_err(store_error)?;
        let task = found.clone();
        let done = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Done)
            .count();
        Ok(json!({"task": task_json(&task), "done": done, "total": tasks.len()}))
    }

    fn author(&self, caller: &Caller, args: &Value, project: &str) -> String {
        if caller.tier == Tier::App {
            return "app".to_string();
        }
        self.caller_key(caller, self.known(project, text_of(args, "bot")))
    }

    fn work_note(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        let text = clean(need(args, "text", NOTE_USAGE)?, NOTE_CHARS, NOTE_USAGE)?;
        let by = self.author(caller, args, &item.project);
        if caller.tier != Tier::App {
            let used = self.store.agent_note_count(&item.id).map_err(store_error)?;
            if used >= AGENT_NOTES_PER_ITEM {
                return Err(refuse("That is enough notes on this item.", "cap")
                    .with_field("capPerItem", json!(AGENT_NOTES_PER_ITEM)));
            }
            if !self
                .store
                .take_quota(&by, "work.note", NOTES_PER_DAY, self.now())
                .map_err(store_error)?
            {
                return Err(refuse("That is enough notes for today.", "cap")
                    .with_field("capPerDay", json!(NOTES_PER_DAY)));
            }
        }
        let n = self
            .store
            .add_note(&item.id, "note", &by, &text, self.now())
            .map_err(store_error)?;
        Ok(json!({"note": {"n": n}}))
    }

    fn work_report(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        self.holder_or_app(caller, &item, args)?;
        let outcome = text_of(args, "outcome")
            .and_then(Outcome::parse)
            .filter(|o| matches!(o, Outcome::Pass | Outcome::Issues | Outcome::Blocked))
            .ok_or_else(|| bad(REPORT_USAGE))?;
        let summary = match text_of(args, "summary") {
            Some(text) => clean(text, NOTE_CHARS, REPORT_USAGE)?,
            None => String::new(),
        };
        let text = format!("{}\n{summary}", outcome.as_str());
        self.store
            .add_note(
                &item.id,
                "report",
                &self.author(caller, args, &item.project),
                &text,
                self.now(),
            )
            .map_err(store_error)?;
        Ok(json!({"recorded": true}))
    }

    fn work_steer(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        let text = clean(
            need(
                args,
                "text",
                "work.steer takes {\"id\": text, \"text\": text}",
            )?,
            NOTE_CHARS,
            "work.steer takes {\"id\": text, \"text\": text}",
        )?;
        let n = self
            .store
            .add_note(&item.id, "steer", "app", &text, self.now())
            .map_err(store_error)?;
        Ok(json!({"note": {"n": n}}))
    }

    fn work_priority(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        let priority = text_of(args, "priority")
            .filter(|p| PRIORITIES.contains(p))
            .ok_or_else(|| bad("work.priority.set takes {\"id\": text, \"priority\": \"high\"|\"normal\"|\"low\"}"))?;
        self.store
            .set_priority(&item.id, priority, self.now())
            .map_err(store_error)?;
        Ok(json!({"id": item.id, "priority": priority}))
    }

    fn change(
        &self,
        caller: &Caller,
        args: &Value,
        event: ItemEvent,
        gated: bool,
    ) -> Result<Value, ApiError> {
        if gated {
            self.gate()?;
        }
        let item = self.item_of(caller, args)?;
        let state = self
            .store
            .apply(&item.id, event, self.now(), None)
            .map_err(store_error)?;
        Ok(json!({"id": item.id, "state": state.as_text()}))
    }

    fn work_retry(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        let event = match item.state {
            State::Parked(_) => ItemEvent::LimitReset,
            State::Blocked(_) => ItemEvent::Answered,
            _ => ItemEvent::QueuedLabel,
        };
        self.change(caller, args, event, false)
    }
}

#[cfg(test)]
#[path = "work_ops_tests.rs"]
mod tests;
