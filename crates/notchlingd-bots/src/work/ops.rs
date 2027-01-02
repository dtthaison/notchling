use crate::bots_ops::{bad, need, refuse, store_error, text_of, BotsOps, UNVERIFIED};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_work::bots::items::{parse_cursor, ItemQuery};
use notchling_work::bots::links::clean_link;
use notchling_work::bots::notes::Note;
use notchling_work::bots::outputs::{NewOutput, Trust};
use notchling_work::bots::propose::{Proposal, Proposed};
use notchling_work::bots::reports::Report;
use notchling_work::bots::requests::Request;
use notchling_work::bots::result as fields;
use notchling_work::bots::title_code::code_title;
use notchling_work::bots::{LogEvent, Outcome, State, StoreError, Task, TaskStatus, WorkItem};
use serde_json::{json, Value};

pub const NOTE_CHARS: usize = 400;
pub const NOTES_PER_DAY: u32 = 100;
pub const AGENT_NOTES_PER_ITEM: u32 = 50;
pub const TASK_TITLE_CHARS: usize = 120;
pub const MAX_TASKS: usize = 20;
const KEY_BYTES: usize = 128;
const LIST_MAX: usize = 200;
const EVENTS: usize = 50;
const LINKS_MAX: usize = 20;
pub(crate) const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const PROPOSE_USAGE: &str = "work.propose takes {\"project\": text, \"kind\": \"bug\"|\"feature\"|\"docs\"|\"chore\", \"title\": text (80), \"key\": text, \"why\": text (400)?, \"where\": [path]?, \"links\": [{\"type\": text, \"ref\": text}]?, \"subject\": {\"type\": text, \"ref\": text}?, \"parent\": id?}";
const TASK_USAGE: &str = "work.task.add takes {\"id\": text, \"title\": text, \"run\": text?}; work.task.update takes {\"id\": text, \"task\": number, \"status\": \"todo\"|\"doing\"|\"done\"|\"skipped\"?, \"title\": text?, \"run\": text?}";
const NOTE_USAGE: &str = "work.note takes {\"id\": text, \"text\": text (400)}";
const REPORT_USAGE: &str = "work.report takes {\"id\": text, \"outcome\": \"pass\"|\"issues\"|\"blocked\", \"summary\": text?, \"result\": path?, \"data\": object?, \"question\": text?, \"choices\": [text]?}";

pub(crate) fn same_org(item: &str, caller: &str) -> bool {
    let norm = |o: &'_ str| {
        if o.is_empty() {
            PERSONAL_ID.to_string()
        } else {
            o.to_string()
        }
    };
    norm(item) == norm(caller)
}

fn words_hidden(i: &WorkItem, app: bool) -> bool {
    !app && i.state == State::Proposed && i.origin == "agent" && i.issue.is_none()
}

fn subject_of(key: &Option<String>) -> Option<(String, String)> {
    let (kind, reference) = key.as_deref()?.split_once(':')?;
    (kind != "t").then(|| (kind.to_string(), reference.to_string()))
}

pub fn title_for(i: &WorkItem, app: bool) -> String {
    if !words_hidden(i, app) {
        return i.title.clone();
    }
    let subject = subject_of(&i.dedupe_key);
    code_title(
        &i.kind,
        subject.as_ref().map(|(k, r)| (k.as_str(), r.as_str())),
        &[],
    )
}

fn links_json(links: &[(String, String)]) -> Value {
    let first = |kind: &str| links.iter().find(|(k, _)| k == kind).map(|(_, r)| json!(r));
    let mut out = json!({});
    if let Some(issue) = first("issue") {
        out["issue"] = issue;
    }
    if let Some(pr) = first("pr") {
        out["pr"] = pr;
    }
    out
}

pub(crate) struct View<'a> {
    pub tasks: &'a [Task],
    pub children: &'a [(String, State, String)],
    pub links: &'a [(String, String)],
    pub bot: Option<String>,
    pub app: bool,
}

pub(crate) fn item_json(i: &WorkItem, v: &View<'_>) -> Value {
    let done = v
        .tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .count();
    json!({
        "id": i.id,
        "project": i.project,
        "parent": i.parent,
        "kind": i.kind,
        "title": title_for(i, v.app),
        "state": i.state.as_text(),
        "shown": i.state.shown(),
        "detail": i.detail,
        "owner": v.bot.clone().or_else(|| i.owner.clone()),
        "priority": i.priority,
        "origin": i.origin,
        "seen": i.seen,
        "rev": i.rev,
        "held": i.held,
        "untilMs": i.until,
        "links": links_json(v.links),
        "children": v.children.iter().map(|(id, s, title)| json!({"id": id, "shown": s.shown(), "title": title})).collect::<Vec<_>>(),
        "createdMs": i.created,
        "updatedMs": i.updated,
        "since": i.since,
        "tasks": {"done": done, "total": v.tasks.len()},
    })
}

fn event_json(e: &LogEvent) -> Value {
    let mut value = json!({
        "n": e.n,
        "atMs": e.at,
        "kind": e.kind.as_str(),
        "by": e.by,
        "card": e.card,
        "device": e.device,
        "from": e.from.map(State::as_text),
        "to": e.to.map(State::as_text),
        "run": e.run,
        "count": e.count,
    });
    if let notchling_work::bots::model::EventKind::Step(detail) = e.kind {
        value["detail"] = json!(detail);
    }
    value
}

fn note_json(n: &Note, item: &WorkItem, app: bool) -> Value {
    let hidden = !app
        && (n.kind == "steer"
            || (n.kind == "why" || n.kind == "where") && words_hidden(item, false));
    json!({"n": n.n, "kind": n.kind, "by": n.by, "atMs": n.at,
        "for": n.for_bot, "usedBy": n.used_by,
        "text": if hidden { Value::Null } else { json!(n.text) }})
}

fn task_json(t: &Task) -> Value {
    json!({"n": t.id, "title": t.title, "status": t.status.as_str()})
}

pub(crate) fn clean(text: &str, cap: usize, usage: &str) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > cap {
        return Err(bad(usage).with_reason("bad_value"));
    }
    Ok(text.to_string())
}

fn sha_of(args: &Value) -> String {
    let mut given = args.clone();
    if let Some(map) = given.as_object_mut() {
        map.remove("key");
    }
    sha256_hex(given.to_string().as_bytes())
}

impl BotsOps {
    pub fn work(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        device: Option<&str>,
    ) -> Result<Value, ApiError> {
        let reply = match op {
            ops::WORK_LIST => self.work_list(caller, args),
            ops::WORK_GET => self.work_get(caller, args),
            ops::WORK_PROOF => self.work_proof(caller, args),
            ops::WORK_PROPOSE => self.work_propose(caller, args),
            ops::WORK_TASK_ADD => self.task_add(caller, args),
            ops::WORK_TASK_UPDATE => self.task_update(caller, args),
            ops::WORK_NOTE => self.work_note(caller, args),
            ops::WORK_REPORT => self.work_report(caller, args),
            ops::WORK_STEER => self.work_steer(caller, args),
            ops::WORK_PRIORITY_SET => self.work_priority(caller, args),
            ops::WORK_APPROVE => self.work_approve(caller, args),
            ops::WORK_REJECT => self.work_reject(caller, args, device),
            ops::WORK_STOP => self.work_stop(caller, args),
            ops::WORK_PARK => self.work_park(caller, args),
            ops::WORK_RETRY => self.work_retry(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }?;
        if crate::work_tell::changes(op) {
            if let Some(id) = reply
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| text_of(args, "id"))
            {
                self.announce(id);
            }
        }
        Ok(reply)
    }

    pub(crate) fn org_of(&self, caller: &Caller) -> Option<String> {
        if caller.tier == Tier::App {
            return None;
        }
        Some(
            self.consent
                .who(caller)
                .organization
                .unwrap_or_else(|| PERSONAL_ID.to_string()),
        )
    }

    pub(crate) fn item_of(&self, caller: &Caller, args: &Value) -> Result<WorkItem, ApiError> {
        let none = || bad("There is no such item.").with_reason("no_item");
        let id = need(args, "id", "name the item with {\"id\": text}")?;
        let item = self
            .store
            .get_item(id)
            .map_err(store_error)?
            .ok_or_else(none)?;
        if let Some(org) = self.org_of(caller) {
            if !same_org(&item.organization, &org) {
                return Err(none());
            }
        }
        Ok(item)
    }

    pub(crate) fn view_of(&self, item: &WorkItem, app: bool) -> Result<Value, ApiError> {
        let tasks = self.store.list_tasks(&item.id).map_err(store_error)?;
        let mut children = Vec::new();
        for (id, state) in self.store.children_of(&item.id).map_err(store_error)? {
            let title = match self.store.get_item(&id).map_err(store_error)? {
                Some(child) => title_for(&child, app),
                None => String::new(),
            };
            children.push((id, state, title));
        }
        let links = self.store.links(&item.id).map_err(store_error)?;
        let bot = self.store.item_bot(&item.id).map_err(store_error)?;
        Ok(item_json(
            item,
            &View {
                tasks: &tasks,
                children: &children,
                links: &links,
                bot,
                app,
            },
        ))
    }

    fn work_list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.visible(caller, project)?;
        }
        let mut shown = Vec::new();
        if let Some(text) = text_of(args, "state") {
            let value = match State::parse(text) {
                Some(state) => state.shown().to_string(),
                None => text.to_string(),
            };
            if ![
                "proposed",
                "queued",
                "planning",
                "building",
                "review",
                "waiting_for_you",
                "blocked",
                "parked",
                "done",
                "closed",
            ]
            .contains(&value.as_str())
            {
                return Err(bad("That is not a state.").with_reason("bad_value"));
            }
            shown.push(value);
        }
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(LIST_MAX, |n| (n as usize).clamp(1, LIST_MAX));
        let before = match text_of(args, "before") {
            Some(text) => Some(
                parse_cursor(text)
                    .ok_or_else(|| bad("That is not a cursor.").with_reason("bad_value"))?,
            ),
            None => None,
        };
        let mine = args
            .get("mine")
            .and_then(Value::as_bool)
            .filter(|m| *m)
            .map(|_| {
                if caller.tier == Tier::App {
                    "app".to_string()
                } else {
                    self.caller_key(caller)
                }
            });
        let organization = self.org_of(caller);
        let query = ItemQuery {
            project: project.map(str::to_string),
            organization: organization.clone(),
            shown,
            mine,
            parent: text_of(args, "parent").map(str::to_string),
            limit,
            before,
        };
        let (items, next) = self.store.page_items(&query).map_err(store_error)?;
        let app = caller.tier == Tier::App;
        let mut out = Vec::new();
        for item in &items {
            out.push(self.view_of(item, app)?);
        }
        Ok(json!({"items": out, "next": next,
            "organization": organization.unwrap_or_else(|| PERSONAL_ID.to_string())}))
    }

    fn work_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        let app = caller.tier == Tier::App;
        let tasks = self.store.list_tasks(&item.id).map_err(store_error)?;
        let notes: Vec<Value> = self
            .store
            .notes(&item.id, None)
            .map_err(store_error)?
            .iter()
            .map(|n| note_json(n, &item, app))
            .collect();
        let after = args.get("after").and_then(Value::as_i64).unwrap_or(0);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(EVENTS, |n| (n as usize).clamp(1, 200));
        let all: Vec<LogEvent> = self
            .store
            .events(&item.id)
            .map_err(store_error)?
            .into_iter()
            .filter(|e| e.n > after)
            .collect();
        let cut = all.len().saturating_sub(limit);
        let has_more = args.get("after").is_some() && all.len() > limit;
        let shown: Vec<Value> = if args.get("events").and_then(Value::as_bool) == Some(false) {
            Vec::new()
        } else if args.get("after").is_some() {
            all.iter().take(limit).map(event_json).collect()
        } else {
            all.iter().skip(cut).map(event_json).collect()
        };
        let lease = self.store.lease(&item.id).map_err(store_error)?;
        let mut out = self.view_of(&item, app)?;
        let step = tasks
            .iter()
            .find(|t| t.status == TaskStatus::Doing)
            .map(|t| json!(t.title));
        out["step"] = step.unwrap_or(Value::Null);
        if let Some(progress) = self.progress_json(&item)? {
            out["progress"] = progress;
        }
        if let Some(w) = self.dispatcher().and_then(|d| d.wait_of(&item.id)) {
            out["heldSinceMs"] = json!(w.since);
            out["heldReason"] = json!(w.text);
            if let Some(until) = w.until {
                out["heldUntilMs"] = json!(until);
            }
        }
        out["taskList"] = json!(tasks.iter().map(task_json).collect::<Vec<_>>());
        out["notes"] = json!(notes);
        out["events"] = json!(shown);
        out["hasMore"] = json!(has_more || (args.get("after").is_none() && cut > 0));
        if app {
            if let Some(l) = lease.as_ref() {
                let bound = self.store.run_sessions(&l.holder).map_err(store_error)?;
                out["session"] = json!(bound.first().map(|s| format!("{}:{}", s.tool, s.session)));
            }
            if matches!(item.state, State::Blocked(_)) {
                let asked = self
                    .store
                    .reports(&item.id)
                    .map_err(store_error)?
                    .into_iter()
                    .rev()
                    .find(|r| r.question.is_some());
                if let Some(r) = asked {
                    out["question"] = json!(r.question);
                    out["choices"] = r
                        .choices
                        .as_deref()
                        .and_then(|c| serde_json::from_str::<Value>(c).ok())
                        .unwrap_or(Value::Null);
                }
            }
        }
        out["lease"] = json!(lease.map(|l| json!({"holder": l.holder, "expiresMs": l.expires})));
        Ok(out)
    }

    pub(crate) fn replayed(
        &self,
        who: &str,
        op: &str,
        key: &str,
        sha: &str,
    ) -> Result<Option<Value>, ApiError> {
        match self.store.request(who, op, key).map_err(store_error)? {
            Some(r) if r.args_sha == sha => {
                Ok(Some(serde_json::from_str(&r.reply).unwrap_or(Value::Null)))
            }
            Some(_) => Err(bad(KEY_REUSED).with_reason("key_reused")),
            None => Ok(None),
        }
    }

    pub(crate) fn remember(&self, who: &str, op: &str, key: &str, sha: &str, reply: &Value) {
        let _ = self.store.put_request(
            who,
            op,
            key,
            &Request {
                args_sha: sha.to_string(),
                reply: reply.to_string(),
            },
            self.now(),
        );
    }

    fn links_of(args: &Value) -> Result<Vec<(String, String)>, ApiError> {
        let Some(list) = args.get("links").filter(|l| !l.is_null()) else {
            return Ok(Vec::new());
        };
        let list = list
            .as_array()
            .filter(|l| l.len() <= LINKS_MAX)
            .ok_or_else(|| bad(PROPOSE_USAGE).with_reason("bad_value"))?;
        let mut out = Vec::new();
        for one in list {
            let kind = one
                .get("type")
                .or_else(|| one.get("kind"))
                .and_then(Value::as_str);
            let reference = one.get("ref").and_then(Value::as_str);
            let pair = kind
                .zip(reference)
                .and_then(|(k, r)| clean_link(k, r))
                .ok_or_else(|| bad(PROPOSE_USAGE).with_reason("bad_value"))?;
            out.push(pair);
        }
        Ok(out)
    }

    fn work_propose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let project = need(args, "project", PROPOSE_USAGE)?;
        let key = need(args, "key", PROPOSE_USAGE)?;
        if key.len() > KEY_BYTES {
            return Err(bad(PROPOSE_USAGE).with_reason("bad_value"));
        }
        let one = fields::clean_proposal(args).map_err(|field| {
            bad(PROPOSE_USAGE)
                .with_reason("bad_value")
                .with_field("field", json!(field))
        })?;
        let links = Self::links_of(args)?;
        let instances = self
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?;
        if instances.is_empty() {
            return Err(bad("There is no such project.").with_reason("no_project"));
        }
        self.visible(caller, project)?;
        let organization = self
            .org_of(caller)
            .or_else(|| instances.first().map(|i| i.organization.clone()))
            .unwrap_or_else(|| PERSONAL_ID.to_string());
        let parent = match text_of(args, "parent") {
            Some(id) => {
                let found = self.store.get_item(id).map_err(store_error)?;
                if found.as_ref().is_none_or(|p| {
                    p.project != project || !same_org(&p.organization, &organization)
                }) {
                    return Err(bad("There is no such parent.").with_reason("no_item"));
                }
                Some(id.to_string())
            }
            None => None,
        };
        let who = self.caller_key(caller);
        let by = if caller.tier == Tier::App {
            "app".to_string()
        } else {
            who.clone()
        };
        let sha = sha_of(args);
        if let Some(first) = self.replayed(&by, ops::WORK_PROPOSE, key, &sha)? {
            return Ok(first);
        }
        let run = self.bound_run(caller);
        let bot = run
            .as_deref()
            .and_then(|r| self.store.get_run(r).ok().flatten())
            .and_then(|r| r.trigger)
            .and_then(|t| self.store.trigger_owner(&t).ok().flatten())
            .map(|(bot, _)| bot);
        let session = who.strip_prefix("session:");
        let subject = one.subject.as_ref().map(|(k, r)| (k.as_str(), r.as_str()));
        let origin = if caller.tier == Tier::App {
            "app"
        } else {
            "agent"
        };
        let proposal = Proposal {
            project,
            organization: &organization,
            kind: &one.kind,
            title: &one.title,
            why: one.why.as_deref(),
            paths: &one.paths,
            links: &links,
            subject,
            parent: parent.as_deref(),
            by: &by,
            origin,
            run: run.as_deref(),
            bot: bot.as_deref(),
            session,
            unverified: who == UNVERIFIED && caller.tier != Tier::App,
            now: self.now(),
        };
        let reply = match self.store.propose(&proposal) {
            Ok(Proposed::Created { id, key: dedupe }) => {
                if !one.paths.is_empty() {
                    let _ =
                        self.store
                            .add_note(&id, "where", &by, &one.paths.join("\n"), self.now());
                }
                json!({"id": id, "state": "proposed", "shown": "proposed", "created": true,
                    "dedupeKey": dedupe})
            }
            Ok(Proposed::Duplicate {
                id,
                key: dedupe,
                seen,
            }) => {
                json!({"id": id, "state": "proposed", "shown": "proposed", "created": false,
                    "dedupeKey": dedupe, "duplicateOf": id, "seen": seen})
            }
            Ok(Proposed::Quiet { id, key: dedupe }) => {
                json!({"created": false, "quiet": true, "dedupeKey": dedupe, "rejectedId": id})
            }
            Ok(Proposed::Counted { key: dedupe }) => {
                json!({"created": false, "counted": true, "dedupeKey": dedupe})
            }
            Ok(Proposed::Capped { reason }) => {
                return Err(refuse("That is enough proposals for now.", "cap")
                    .with_field("capReason", json!(reason)))
            }
            Err(StoreError::Missing) => {
                return Err(bad("There is no such parent.").with_reason("no_item"))
            }
            Err(e) => return Err(store_error(e)),
        };
        self.remember(&by, ops::WORK_PROPOSE, key, &sha, &reply);
        Ok(reply)
    }

    fn keep_spec(&self, item: &WorkItem, run: &str, spec: &Value, now: i64) -> Option<String> {
        let outputs = self.outputs.get()?;
        let bot = self
            .store
            .get_run(run)
            .ok()
            .flatten()
            .and_then(|r| r.trigger)
            .and_then(|t| self.store.trigger_owner(&t).ok().flatten())
            .map(|(bot, _)| bot)
            .unwrap_or_default();
        let new = NewOutput {
            kind: "spec",
            mime: "application/json",
            run,
            item: Some(&item.id),
            bot: &bot,
            project: &item.project,
            trust: Trust::Bot,
            created_ms: now,
        };
        outputs
            .put(&self.store, &new, spec.to_string().as_bytes())
            .ok()
    }

    pub(crate) fn holding_run(&self, caller: &Caller, item: &str) -> Option<String> {
        let live = self.live.get()?;
        let identity = self.consent.who(caller);
        let system = crate::vault_caller::SystemProcesses;
        let processes: &dyn crate::vault_caller::Processes = match self.processes.get() {
            Some(p) => p.as_ref(),
            None => &system,
        };
        crate::bots_bind::run_holding(
            live.as_ref(),
            processes,
            &self.store,
            &identity,
            caller.pid,
            item,
            self.now(),
        )
    }

    pub(crate) fn bound_run(&self, caller: &Caller) -> Option<String> {
        if caller.tier == Tier::App {
            return None;
        }
        let live = self.live.get()?;
        let identity = self.consent.who(caller);
        let system = crate::vault_caller::SystemProcesses;
        let processes: &dyn crate::vault_caller::Processes = match self.processes.get() {
            Some(p) => p.as_ref(),
            None => &system,
        };
        live.live()
            .into_iter()
            .find(|(_, bindings)| {
                crate::bots_bind::is_bound(processes, &identity, caller.pid, bindings)
            })
            .map(|(run, _)| run)
    }

    fn holder_or_app(&self, caller: &Caller, item: &WorkItem) -> Result<(), ApiError> {
        if self.holds_lease(caller, &item.id) {
            return Ok(());
        }
        Err(refuse(
            "Only the run that holds the item may do that.",
            "no_lease",
        ))
    }

    fn task_add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        self.holder_or_app(caller, &item)?;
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
        self.holder_or_app(caller, &item)?;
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

    pub(crate) fn author(&self, caller: &Caller) -> String {
        if caller.tier == Tier::App {
            return "app".to_string();
        }
        self.caller_key(caller)
    }

    fn work_note(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        let text = clean(need(args, "text", NOTE_USAGE)?, NOTE_CHARS, NOTE_USAGE)?;
        let by = self.author(caller);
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
        self.holder_or_app(caller, &item)?;
        let outcome = text_of(args, "outcome")
            .and_then(Outcome::parse)
            .filter(|o| matches!(o, Outcome::Pass | Outcome::Issues | Outcome::Blocked))
            .ok_or_else(|| bad(REPORT_USAGE))?;
        let summary = match text_of(args, "summary") {
            Some(text) => clean(text, NOTE_CHARS, REPORT_USAGE)?,
            None => String::new(),
        };
        let question = match text_of(args, "question") {
            Some(text) => Some(clean(text, NOTE_CHARS, REPORT_USAGE)?),
            None => None,
        };
        let choices = match args.get("choices").filter(|c| !c.is_null()) {
            Some(list) => {
                let list = list
                    .as_array()
                    .filter(|l| l.len() <= 6)
                    .ok_or_else(|| bad(REPORT_USAGE))?;
                let mut texts = Vec::new();
                for one in list {
                    texts.push(clean(
                        one.as_str().ok_or_else(|| bad(REPORT_USAGE))?,
                        100,
                        REPORT_USAGE,
                    )?);
                }
                Some(json!(texts).to_string())
            }
            None => None,
        };
        let parsed = match args.get("data").filter(|d| !d.is_null()) {
            Some(data) => Some(fields::parse(data).map_err(|field| {
                bad(REPORT_USAGE)
                    .with_reason("bad_value")
                    .with_field("field", json!(field))
            })?),
            None => None,
        };
        let now = self.now();
        let run = if caller.tier == Tier::App {
            format!("app-{now}")
        } else {
            self.holding_run(caller, &item.id).ok_or_else(|| {
                refuse("Only the run that holds the item may do that.", "no_lease")
            })?
        };
        let by = self.author(caller);
        let kept_spec = parsed
            .as_ref()
            .and_then(|p| p.spec.as_ref())
            .and_then(|spec| self.keep_spec(&item, &run, spec, now));
        let report = Report {
            run: run.clone(),
            item: item.id.clone(),
            outcome: outcome.as_str().to_string(),
            summary,
            result_sha: kept_spec
                .or_else(|| text_of(args, "result").map(|p| sha256_hex(p.as_bytes()))),
            question,
            choices,
            at: now,
        };
        let (kept, fresh) = self.store.put_report(&report, &by).map_err(store_error)?;
        let mut applied = json!(null);
        if fresh {
            if let Some(parsed) = parsed {
                let bot = self
                    .store
                    .get_run(&run)
                    .ok()
                    .flatten()
                    .and_then(|r| r.trigger)
                    .and_then(|t| self.store.trigger_owner(&t).ok().flatten())
                    .map(|(bot, _)| bot);
                let ctx = fields::Context {
                    item: &item,
                    run: Some(&run),
                    bot: bot.as_deref(),
                    by: &by,
                    now,
                };
                let done = self
                    .store
                    .apply_result(&ctx, &parsed)
                    .map_err(store_error)?;
                applied = json!({"tasks": done.tasks, "notes": done.notes,
                    "proposals": done.proposals.len()});
            }
        }
        Ok(
            json!({"recorded": true, "repeat": !fresh, "outcome": kept.outcome,
            "applied": applied}),
        )
    }
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
