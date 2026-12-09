use notchling_local_api::ops;
use serde_json::{json, Value};

use crate::acting::Request;

pub const ASSISTANT: &str = "assistant";
pub const TURNS_SHOWN: u64 = 50;
pub const MEMORY_AMBER: f32 = 0.8;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Personal {
    pub bots: Vec<BotRow>,
    pub broken: Vec<Broken>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BotRow {
    pub bot: String,
    pub organization: String,
    pub name: String,
    pub role: String,
    pub colour: String,
    pub paused: bool,
    pub soul_version: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Broken {
    pub bot: String,
    pub organization: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnRow {
    pub id: String,
    pub text: String,
    pub state: String,
    pub reply: String,
    pub started: i64,
    pub reason: String,
    pub by_agent: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fact {
    pub id: String,
    pub core: String,
    pub text: String,
    pub from: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub entries: Vec<Fact>,
    pub staged: Vec<Fact>,
    pub foreign: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillRow {
    pub name: String,
    pub description: String,
    pub source: String,
    pub enabled: bool,
    pub origin_changed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoulVersionRow {
    pub version: u64,
    pub by: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub bot: BotRow,
    pub turns: Vec<TurnRow>,
    pub soul_text: String,
    pub soul_versions: Vec<SoulVersionRow>,
    pub memory: Memory,
    pub skills: Vec<SkillRow>,
    pub journal: Vec<String>,
}

fn args(bot: &BotRow) -> Value {
    json!({"bot": bot.bot, "organization": bot.organization})
}

fn with(bot: &BotRow, key: &str, value: Value) -> Value {
    let mut a = args(bot);
    a[key] = value;
    a
}

fn request(op: &'static str, args: Value) -> Request {
    Request { op, args }
}

pub fn list_request() -> Request {
    request(ops::BOTS_PERSONAL_LIST, json!({}))
}

pub fn install_request(adopt: bool) -> Request {
    request(
        ops::BOTS_PERSONAL_INSTALL,
        json!({"template": ASSISTANT, "adopt": adopt}),
    )
}

pub fn say_request(bot: &BotRow, text: &str) -> Request {
    request(ops::BOTS_SAY, with(bot, "text", json!(text)))
}

pub fn turns_request(bot: &BotRow) -> Request {
    request(ops::BOTS_TURNS, with(bot, "limit", json!(TURNS_SHOWN)))
}

pub fn stop_request(bot: &BotRow) -> Request {
    request(ops::BOTS_PERSONAL_STOP, args(bot))
}

pub fn pause_request(bot: &BotRow) -> Request {
    let op = if bot.paused {
        ops::BOTS_PERSONAL_RESUME
    } else {
        ops::BOTS_PERSONAL_PAUSE
    };
    request(op, args(bot))
}

pub fn remove_broken_request(b: &Broken) -> Request {
    request(
        ops::BOTS_PERSONAL_REMOVE,
        json!({"bot": b.bot, "organization": b.organization}),
    )
}

pub fn soul_request(bot: &BotRow) -> Request {
    request(ops::BOTS_SOUL_GET, args(bot))
}

pub fn soul_history_request(bot: &BotRow) -> Request {
    request(ops::BOTS_SOUL_HISTORY, args(bot))
}

pub fn soul_save_request(bot: &BotRow, text: &str) -> Request {
    request(ops::BOTS_SOUL_APPLY, with(bot, "text", json!(text)))
}

pub fn soul_revert_request(bot: &BotRow, to: u64) -> Request {
    request(ops::BOTS_SOUL_APPLY, with(bot, "to", json!(to)))
}

pub fn memory_request(bot: &BotRow) -> Request {
    request(ops::BOTS_MEMORY_GET, args(bot))
}

pub fn remember_request(bot: &BotRow, core: &str, text: &str) -> Request {
    let mut a = with(bot, "text", json!(text));
    a["core"] = json!(core);
    request(ops::BOTS_MEMORY_APPLY, a)
}

pub fn approve_request(bot: &BotRow, entry: &str) -> Request {
    request(ops::BOTS_MEMORY_APPLY, with(bot, "approve", json!(entry)))
}

pub fn forget_request(bot: &BotRow, entry: &str) -> Request {
    request(ops::BOTS_MEMORY_UNDO, with(bot, "forget", json!(entry)))
}

pub fn drop_request(bot: &BotRow, entry: &str) -> Request {
    request(ops::BOTS_MEMORY_UNDO, with(bot, "drop", json!(entry)))
}

pub fn undo_request(bot: &BotRow, change: &str) -> Request {
    request(ops::BOTS_MEMORY_UNDO, with(bot, "change", json!(change)))
}

pub fn clear_foreign_request(bot: &BotRow) -> Request {
    request(
        ops::BOTS_MEMORY_UNDO,
        with(bot, "clearForeign", json!(true)),
    )
}

pub fn skills_request(bot: &BotRow) -> Request {
    request(ops::BOTS_SKILLS, args(bot))
}

pub fn skill_add_request(bot: &BotRow, from: &str) -> Request {
    request(ops::BOTS_SKILL_INSTALL, with(bot, "from", json!(from)))
}

pub fn skill_toggle_request(bot: &BotRow, skill: &SkillRow) -> Request {
    let mut a = with(bot, "name", json!(skill.name));
    a["enabled"] = json!(!skill.enabled);
    request(ops::BOTS_SKILL_REMOVE, a)
}

pub fn skill_remove_request(bot: &BotRow, name: &str) -> Request {
    request(ops::BOTS_SKILL_REMOVE, with(bot, "name", json!(name)))
}

pub fn journal_request(bot: &BotRow, day: Option<&str>) -> Request {
    let mut a = args(bot);
    if let Some(d) = day {
        a["day"] = json!(d);
    }
    request(ops::BOTS_JOURNAL, a)
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn rows<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

pub fn personal(list: &Value) -> Personal {
    let bots = rows(list, "bots")
        .map(|b| BotRow {
            bot: text(b, "bot"),
            organization: text(b, "organization"),
            name: b
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_else(|| b.get("bot").and_then(Value::as_str).unwrap_or(""))
                .to_owned(),
            role: text(b, "role"),
            colour: text(b, "colour"),
            paused: b.get("paused").and_then(Value::as_bool) == Some(true),
            soul_version: b.get("soulVersion").and_then(Value::as_u64).unwrap_or(0),
        })
        .collect();
    let broken = rows(list, "broken")
        .map(|b| Broken {
            bot: text(b, "bot"),
            organization: text(b, "organization"),
            reason: text(b, "reason"),
        })
        .collect();
    let mut problems: Vec<String> = rows(list, "sweepErrors")
        .filter_map(|e| e.as_str().map(str::to_owned))
        .collect();
    if let Some(e) = list.get("reconcileError").and_then(Value::as_str) {
        problems.push(e.to_owned());
    }
    Personal {
        bots,
        broken,
        problems,
    }
}

pub fn assistant(p: &Personal) -> Option<&BotRow> {
    p.bots.iter().find(|b| b.bot == ASSISTANT)
}

pub fn turns(v: &Value) -> Vec<TurnRow> {
    rows(v, "turns")
        .map(|t| TurnRow {
            id: text(t, "id"),
            text: text(t, "text"),
            state: text(t, "state"),
            reply: text(t, "reply"),
            started: t.get("started").and_then(Value::as_i64).unwrap_or(0),
            reason: text(t, "reason"),
            by_agent: t.get("initiator").and_then(Value::as_str) == Some("agent"),
        })
        .collect()
}

fn facts(v: &Value, key: &str) -> Vec<Fact> {
    rows(v, key)
        .map(|f| Fact {
            id: text(f, "id"),
            core: text(f, "core"),
            text: text(f, "text"),
            from: text(f, "from"),
        })
        .collect()
}

pub fn memory(v: &Value) -> Memory {
    Memory {
        entries: facts(v, "entries"),
        staged: facts(v, "staged"),
        foreign: rows(v, "foreign")
            .filter_map(|l| l.as_str().map(str::to_owned))
            .collect(),
    }
}

pub fn fill(memory: &Memory, core: &str, cap: usize) -> f32 {
    if cap == 0 {
        return 0.0;
    }
    let used: usize = memory
        .entries
        .iter()
        .filter(|f| f.core == core)
        .map(|f| f.text.chars().count() + 3)
        .sum();
    (used as f32 / cap as f32).min(1.0)
}

pub fn skills(v: &Value) -> Vec<SkillRow> {
    rows(v, "skills")
        .map(|s| SkillRow {
            name: text(s, "name"),
            description: text(s, "description"),
            source: text(s, "source"),
            enabled: s.get("enabled").and_then(Value::as_bool) != Some(false),
            origin_changed: s.get("originChanged").and_then(Value::as_bool) == Some(true),
        })
        .collect()
}

pub fn soul_versions(v: &Value) -> Vec<SoulVersionRow> {
    rows(v, "versions")
        .map(|s| SoulVersionRow {
            version: s.get("version").and_then(Value::as_u64).unwrap_or(0),
            by: text(s, "by"),
            at: s.get("at").and_then(Value::as_i64).unwrap_or(0),
        })
        .collect()
}

pub fn journal(v: &Value) -> Vec<String> {
    rows(v, "steps")
        .map(|s| {
            let label = text(s, "label");
            if label.is_empty() {
                text(s, "step")
            } else {
                format!("{}: {label}", text(s, "step"))
            }
        })
        .collect()
}

pub fn fetch(
    read: &dyn Fn(&Request) -> Result<Value, String>,
) -> Result<(Personal, Option<Page>), String> {
    let list = personal(&read(&list_request())?);
    let Some(bot) = assistant(&list).cloned() else {
        return Ok((list, None));
    };
    let page = Page {
        turns: read(&turns_request(&bot))
            .map(|v| turns(&v))
            .unwrap_or_default(),
        soul_text: read(&soul_request(&bot))
            .map(|v| text(&v, "text"))
            .unwrap_or_default(),
        soul_versions: read(&soul_history_request(&bot))
            .map(|v| soul_versions(&v))
            .unwrap_or_default(),
        memory: read(&memory_request(&bot))
            .map(|v| memory(&v))
            .unwrap_or_default(),
        skills: read(&skills_request(&bot))
            .map(|v| skills(&v))
            .unwrap_or_default(),
        journal: read(&journal_request(&bot, None))
            .map(|v| journal(&v))
            .unwrap_or_default(),
        bot,
    };
    Ok((list, Some(page)))
}
