use super::command::{classify, summary, Origin};
use super::edit::{self, key, Seg};
use super::jsonc::{self, Kind, Node};
use super::render::Json;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const PROMPT_TIMEOUT: u64 = 300;
pub const PAGE_PRE_TIMEOUT: u64 = 60;
pub const PAGE_TIMEOUT: u64 = 10;
pub const FENCE_TIMEOUT: u64 = 30;
pub const FENCE_FLAG: &str = "--fence";
pub const FENCE_MATCHER: &str = "*";
pub const FENCE_EVENT: &str = "PreToolUse";
pub const GUARD_TIMEOUT: u64 = 5;
pub const GUARD_FLAG: &str = "--guard";
pub const GUARD_TOOLS: &str = "Bash|Read|Agent";
pub const GUARD_START_EVENT: &str = "SubagentStart";
pub const GUARD_STOP_EVENT: &str = "SubagentStop";
pub const GATE_FLAG: &str = "--gate";
pub const GATE_EVENT: &str = "Stop";
pub const GATE_TIMEOUT: u64 = 75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Leave,
    Install,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Prompt,
    Pages,
    Fence,
    Guard,
    Gate,
}

#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub category: Category,
    pub event: &'static str,
    pub matcher: &'static str,
    pub timeout: u64,
}

pub const SLOTS: [Slot; 10] = [
    Slot {
        category: Category::Prompt,
        event: "PreToolUse",
        matcher: "AskUserQuestion",
        timeout: PROMPT_TIMEOUT,
    },
    Slot {
        category: Category::Prompt,
        event: "PermissionRequest",
        matcher: "*",
        timeout: PROMPT_TIMEOUT,
    },
    Slot {
        category: Category::Pages,
        event: "PreToolUse",
        matcher: "Artifact",
        timeout: PAGE_PRE_TIMEOUT,
    },
    Slot {
        category: Category::Pages,
        event: "PostToolUse",
        matcher: "Artifact",
        timeout: PAGE_TIMEOUT,
    },
    Slot {
        category: Category::Pages,
        event: "PostToolUseFailure",
        matcher: "Artifact",
        timeout: PAGE_TIMEOUT,
    },
    Slot {
        category: Category::Fence,
        event: FENCE_EVENT,
        matcher: FENCE_MATCHER,
        timeout: FENCE_TIMEOUT,
    },
    Slot {
        category: Category::Guard,
        event: "PreToolUse",
        matcher: GUARD_TOOLS,
        timeout: GUARD_TIMEOUT,
    },
    Slot {
        category: Category::Guard,
        event: GUARD_START_EVENT,
        matcher: "*",
        timeout: GUARD_TIMEOUT,
    },
    Slot {
        category: Category::Guard,
        event: GUARD_STOP_EVENT,
        matcher: "*",
        timeout: GUARD_TIMEOUT,
    },
    Slot {
        category: Category::Gate,
        event: GATE_EVENT,
        matcher: "*",
        timeout: GATE_TIMEOUT,
    },
];

#[derive(Clone, Debug)]
pub struct Wanted {
    pub command: String,
    pub prompt: Want,
    pub pages: Want,
    pub fence: Want,
    pub guard: Want,
    pub gate: Want,
}

impl Wanted {
    fn want(&self, category: Category) -> Want {
        match category {
            Category::Prompt => self.prompt,
            Category::Pages => self.pages,
            Category::Fence => self.fence,
            Category::Guard => self.guard,
            Category::Gate => self.gate,
        }
    }

    fn command_for(&self, slot: &Slot) -> String {
        match slot.category {
            Category::Fence => format!("{} {FENCE_FLAG}", self.command),
            Category::Guard => format!("{} {GUARD_FLAG}", self.command),
            Category::Gate => format!("{} {GATE_FLAG}", self.command),
            _ => self.command.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub event: String,
    pub matcher: Option<String>,
    pub origin: Origin,
    pub command: String,
    pub managed: bool,
}

#[derive(Clone, Debug)]
pub struct HookPlan {
    pub text: String,
    pub changed: bool,
    pub changes: Vec<String>,
    pub updated: Vec<String>,
    pub notes: Vec<String>,
    pub found: Vec<Found>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn refuse(why: impl Into<String>) -> Refused {
    Refused(why.into())
}

struct Entry {
    found: Found,
    raw: String,
    group: usize,
    index: usize,
    kind: Option<String>,
    timeout: Option<u64>,
    canonical_shape: bool,
}

impl Entry {
    fn matches(&self, slot: &Slot) -> bool {
        self.found.managed
            && self.found.event == slot.event
            && self.found.matcher.as_deref() == Some(slot.matcher)
    }
}

fn survey(root: &Node, text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let Some(hooks) = root.get("hooks").and_then(Node::members) else {
        return out;
    };
    for member in hooks {
        let Some(groups) = member.value.items() else {
            continue;
        };
        for (group, node) in groups.iter().enumerate() {
            let matcher = node.get("matcher").and_then(Node::as_str);
            let Some(entries) = node.get("hooks").and_then(Node::items) else {
                continue;
            };
            for (index, entry) in entries.iter().enumerate() {
                let Some(command) = entry.get("command").and_then(Node::as_str) else {
                    continue;
                };
                let Some(origin) = classify(command) else {
                    continue;
                };
                let managed = origin == Origin::Notchling
                    && SLOTS
                        .iter()
                        .any(|s| s.event == member.key && Some(s.matcher) == matcher);
                out.push(Entry {
                    found: Found {
                        event: member.key.clone(),
                        matcher: matcher.map(str::to_string),
                        origin,
                        command: summary(command),
                        managed,
                    },
                    raw: command.to_string(),
                    group,
                    index,
                    canonical_shape: node.members().is_some_and(|m| m.len() == 2)
                        && entry.members().is_some_and(|m| m.len() == 3),
                    kind: entry.get("type").and_then(Node::as_str).map(str::to_string),
                    timeout: entry
                        .get("timeout")
                        .and_then(|t| text.get(t.start..t.end))
                        .and_then(|t| t.parse().ok()),
                });
            }
        }
    }
    out
}

fn open(text: &str) -> Result<(String, Node), Refused> {
    let work = if jsonc::is_blank(text) {
        "{\n}\n".to_string()
    } else {
        text.to_string()
    };
    let root = jsonc::parse(&work).map_err(|e| {
        refuse(format!(
            "settings.json is not valid JSON ({e}); it was left as it is"
        ))
    })?;
    if !matches!(root.kind, Kind::Object(_)) {
        return Err(refuse(
            "settings.json does not hold a JSON object; it was left as it is",
        ));
    }
    if root.count_key("hooks") > 1 {
        return Err(refuse(
            "settings.json has \"hooks\" twice; it was left as it is",
        ));
    }
    if root.get("hooks").is_some_and(Node::has_repeated_key) {
        return Err(refuse(
            "a key is there twice inside \"hooks\"; settings.json was left as it is",
        ));
    }
    Ok((work, root))
}

pub fn detect(text: &str) -> Result<Vec<Found>, Refused> {
    let (work, root) = open(text)?;
    Ok(survey(&root, &work).into_iter().map(|e| e.found).collect())
}

pub fn gate_slot_present(text: &str) -> bool {
    gate_slot_mark(text).is_some()
}

pub fn gate_slot_mark(text: &str) -> Option<String> {
    let (work, root) = open(text).ok()?;
    let ours: Vec<Value> = survey(&root, &work)
        .into_iter()
        .filter(|e| {
            e.found.managed
                && e.found.event == GATE_EVENT
                && e.raw.trim_end().ends_with(&format!(" {GATE_FLAG}"))
        })
        .map(|e| json!([e.found.matcher, e.raw, e.timeout]))
        .collect();
    (!ours.is_empty()).then(|| super::file::text_hash(&json!(ours).to_string()))
}

fn describe(slot: &Slot) -> String {
    format!("{} ({})", slot.event, slot.matcher)
}

fn group_json(slot: &Slot, command: &str) -> Json {
    Json::obj(vec![
        ("matcher", Json::Str(slot.matcher.to_string())),
        (
            "hooks",
            Json::Arr(vec![Json::obj(vec![
                ("type", Json::Str("command".into())),
                ("command", Json::Str(command.to_string())),
                ("timeout", Json::Num(slot.timeout)),
            ])]),
        ),
    ])
}

pub type HookMarks = BTreeMap<String, String>;

fn marks_for(entry: &Entry, slot: &Slot) -> Option<String> {
    if !entry.canonical_shape || entry.kind.as_deref() != Some("command") || !entry.matches(slot) {
        return None;
    }
    Some(super::file::text_hash(
        &json!([entry.raw, entry.timeout?]).to_string(),
    ))
}

pub fn record_hook_marks(text: &str, wanted: &Wanted, marks: &mut HookMarks, seed: bool) {
    let Ok((text, root)) = open(text) else {
        return;
    };
    let entries = survey(&root, &text);
    for slot in &SLOTS {
        let key = describe(slot);
        if seed && marks.contains_key(&key) {
            continue;
        }
        match wanted.want(slot.category) {
            Want::Install => {
                let command = wanted.command_for(slot);
                let mut matching = entries.iter().filter(|entry| entry.matches(slot));
                let hash = matching
                    .next()
                    .filter(|entry| {
                        matching.next().is_none()
                            && entry.raw == command
                            && entry.timeout == Some(slot.timeout)
                    })
                    .and_then(|entry| marks_for(entry, slot));
                if let Some(hash) = hash {
                    marks.insert(key, hash);
                } else if !seed {
                    marks.remove(&key);
                }
            }
            Want::Remove if !seed => {
                marks.remove(&key);
            }
            _ => {}
        }
    }
}

pub fn plan_hooks(text: &str, wanted: &Wanted) -> Result<HookPlan, Refused> {
    plan_hooks_using(text, wanted, None)
}

pub(crate) fn plan_hooks_using(
    text: &str,
    wanted: &Wanted,
    automatic: Option<&HookMarks>,
) -> Result<HookPlan, Refused> {
    let (work, root) = open(text)?;
    let entries = survey(&root, &work);
    let found: Vec<Found> = entries.iter().map(|e| e.found.clone()).collect();
    let mut changes = Vec::new();
    let mut updated = Vec::new();
    let mut notes = Vec::new();
    let mut removals: Vec<&Entry> = Vec::new();
    let mut appends: Vec<&Slot> = Vec::new();
    let blocked = automatic.is_some() && entries.iter().any(|e| e.found.origin == Origin::Swift);

    for slot in &SLOTS {
        let want = wanted.want(slot.category);
        let command = wanted.command_for(slot);
        if blocked || want == Want::Leave {
            continue;
        }
        let ours: Vec<&Entry> = entries.iter().filter(|e| e.matches(slot)).collect();
        let place = describe(slot);
        if let Some(marks) = automatic {
            if want != Want::Install
                || ours.len() != 1
                || marks
                    .get(&place)
                    .is_none_or(|hash| marks_for(ours[0], slot).as_ref() != Some(hash))
            {
                continue;
            }
        }
        let keep = (want == Want::Install)
            .then(|| {
                ours.iter().position(|e| {
                    e.raw == command
                        && e.kind.as_deref() == Some("command")
                        && e.timeout == Some(slot.timeout)
                })
            })
            .flatten();
        for (i, entry) in ours.iter().enumerate() {
            if Some(i) == keep {
                continue;
            }
            removals.push(entry);
            let why = match (want, keep) {
                (Want::Remove, _) => format!("remove {place}: {}", entry.found.command),
                (_, Some(_)) => format!("remove {place}: a second copy of the hook"),
                _ => format!(
                    "replace {place}: {} -> {} (timeout {} s)",
                    entry.found.command, command, slot.timeout
                ),
            };
            changes.push(why);
        }
        if want == Want::Install {
            match keep {
                Some(_) => notes.push(format!("{place}: already installed")),
                None => {
                    appends.push(slot);
                    if automatic.is_some() {
                        updated.push(place.clone());
                    }
                    if ours.is_empty() {
                        changes.push(format!(
                            "add {place}: {} (timeout {} s)",
                            command, slot.timeout
                        ));
                    }
                }
            }
        } else if ours.is_empty() && slot.category != Category::Guard {
            notes.push(format!("{place}: not installed"));
        }
    }
    for entry in &entries {
        let f = &entry.found;
        let place = format!("{} ({})", f.event, f.matcher.as_deref().unwrap_or("any"));
        match (f.origin, f.managed) {
            (Origin::Swift, _) => notes.push(format!(
                "the Swift app's hook is in {place}; it was not changed"
            )),
            (Origin::Notchling, false) => notes.push(format!(
                "a notchling hook in {place} is not one of ours to change; it was left alone"
            )),
            _ => {}
        }
    }

    if removals.is_empty() && appends.is_empty() {
        return Ok(HookPlan {
            text: text.to_string(),
            changed: false,
            changes,
            updated,
            notes,
            found,
        });
    }
    let before = check_shape(&root, &work, &appends, &removals)?;

    let mut out = work.clone();
    let mut gone: Vec<(&str, usize, usize)> = removals
        .iter()
        .map(|e| (e.found.event.as_str(), e.group, e.index))
        .collect();
    gone.sort_by_key(|e| std::cmp::Reverse((e.1, e.2)));
    for (event, group, index) in &gone {
        out = remove_entry(&out, event, *group, *index)?;
    }
    for slot in &appends {
        out = add_group(&out, slot, &group_json(slot, &wanted.command_for(slot)))?;
    }

    let after = jsonc::parse(&out)
        .map(|n| jsonc::to_value(&n, &out))
        .map_err(|_| refuse("the edit did not give valid JSON; nothing was written"))?;
    let adds: Vec<(&str, Value)> = appends
        .iter()
        .map(|s| (s.event, group_json(s, &wanted.command_for(s)).to_value()))
        .collect();
    if after != model(before, &gone, &adds) {
        return Err(refuse(
            "the edit did not give the expected result; nothing was written",
        ));
    }
    Ok(HookPlan {
        text: out,
        changed: true,
        changes,
        updated,
        notes,
        found,
    })
}

fn check_shape(
    root: &Node,
    text: &str,
    appends: &[&Slot],
    removals: &[&Entry],
) -> Result<Value, Refused> {
    if let Some(hooks) = root.get("hooks") {
        let Some(members) = hooks.members() else {
            return Err(refuse("\"hooks\" is not an object; it was left as it is"));
        };
        let events = appends
            .iter()
            .map(|s| s.event)
            .chain(removals.iter().map(|e| e.found.event.as_str()));
        for event in events {
            let value = members.iter().find(|m| m.key == event).map(|m| &m.value);
            if value.is_some_and(|v| v.items().is_none()) {
                return Err(refuse(format!(
                    "\"{event}\" is not a list; settings.json was left as it is"
                )));
            }
        }
    }
    Ok(jsonc::to_value(root, text))
}

fn member_index(node: &Node, name: &str) -> Option<usize> {
    node.members()?.iter().position(|m| m.key == name)
}

fn edit_failed(e: edit::EditError) -> Refused {
    refuse(format!("the edit failed ({e}); nothing was written"))
}

fn remove_entry(text: &str, event: &str, group: usize, index: usize) -> Result<String, Refused> {
    let root = jsonc::parse(text).map_err(|_| refuse("the edit did not give valid JSON"))?;
    let missing = || refuse("the file changed while it was being planned");
    let hooks = root.get("hooks").ok_or_else(missing)?;
    let groups = hooks.get(event).ok_or_else(missing)?;
    let node = groups
        .items()
        .and_then(|g| g.get(group))
        .ok_or_else(missing)?;
    let own = node
        .get("hooks")
        .and_then(Node::items)
        .ok_or_else(missing)?;
    let only_ours = own.len() == 1
        && node
            .members()
            .is_some_and(|m| m.iter().all(|m| m.key == "matcher" || m.key == "hooks"));
    let done = if !only_ours {
        let path = [key("hooks"), key(event), Seg::At(group), key("hooks")];
        edit::remove(text, &path, index)
    } else if groups.items().is_some_and(|g| g.len() > 1) {
        edit::remove(text, &[key("hooks"), key(event)], group)
    } else if hooks.members().is_some_and(|m| m.len() > 1) {
        let at = member_index(hooks, event).ok_or_else(missing)?;
        edit::remove(text, &[key("hooks")], at)
    } else {
        let at = member_index(&root, "hooks").ok_or_else(missing)?;
        edit::remove(text, &[], at)
    };
    done.map_err(edit_failed)
}

fn add_group(text: &str, slot: &Slot, group: &Json) -> Result<String, Refused> {
    let root = jsonc::parse(text).map_err(|_| refuse("the edit did not give valid JSON"))?;
    let done = match root.get("hooks") {
        None => edit::append(
            text,
            &[],
            Some("hooks"),
            &Json::obj(vec![(slot.event, Json::Arr(vec![group.clone()]))]),
        ),
        Some(hooks) if hooks.get(slot.event).is_none() => edit::append(
            text,
            &[key("hooks")],
            Some(slot.event),
            &Json::Arr(vec![group.clone()]),
        ),
        Some(_) => edit::append(text, &[key("hooks"), key(slot.event)], None, group),
    };
    done.map_err(edit_failed)
}

fn model(mut root: Value, removals: &[(&str, usize, usize)], adds: &[(&str, Value)]) -> Value {
    let Some(top) = root.as_object_mut() else {
        return root;
    };
    if !removals.is_empty() {
        if let Some(Value::Object(hooks)) = top.get_mut("hooks") {
            let mut events: Vec<String> = removals.iter().map(|r| r.0.to_string()).collect();
            events.sort();
            events.dedup();
            for event in events {
                let Some(Value::Array(groups)) = hooks.get_mut(&event) else {
                    continue;
                };
                let mut kept = Vec::new();
                for (g, group) in std::mem::take(groups).into_iter().enumerate() {
                    kept.extend(strip_group(group, |h| {
                        removals
                            .iter()
                            .any(|r| r.0 == event && r.1 == g && r.2 == h)
                    }));
                }
                if kept.is_empty() {
                    hooks.remove(&event);
                } else {
                    hooks.insert(event, Value::Array(kept));
                }
            }
            if hooks.is_empty() {
                top.remove("hooks");
            }
        }
    }
    for (event, group) in adds {
        let hooks = top.entry("hooks").or_insert_with(|| json!({}));
        if let Some(hooks) = hooks.as_object_mut() {
            let list = hooks.entry(event.to_string()).or_insert_with(|| json!([]));
            if let Some(list) = list.as_array_mut() {
                list.push(group.clone());
            }
        }
    }
    root
}

fn strip_group(mut group: Value, gone: impl Fn(usize) -> bool) -> Option<Value> {
    let clean = group
        .as_object()
        .is_some_and(|o| o.keys().all(|k| k == "matcher" || k == "hooks"));
    let Some(Value::Array(entries)) = group.get_mut("hooks") else {
        return Some(group);
    };
    let before = entries.len();
    let rest: Vec<Value> = std::mem::take(entries)
        .into_iter()
        .enumerate()
        .filter(|(h, _)| !gone(*h))
        .map(|(_, v)| v)
        .collect();
    let touched = rest.len() != before;
    let empty = rest.is_empty();
    *entries = rest;
    if touched && empty && clean {
        None
    } else {
        Some(group)
    }
}
