use std::collections::BTreeMap;

use notchling_engine::bots::personal::media_text::from_base64;
use notchling_local_api::ops;
use notchling_locale as t;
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
    pub working: Vec<PersonalKey>,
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
    pub runs_on: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalKey {
    pub organization: String,
    pub bot: String,
}

pub fn runs_on_line(place: &Value) -> Option<String> {
    let pinned = place.get("pinned").and_then(Value::as_str)?;
    if let Some(node) = place.get("node").and_then(Value::as_str) {
        return Some(t::bots::assistant_runs_on(node));
    }
    Some(match place.get("fallback").and_then(Value::as_str) {
        Some("offline") => t::bots::assistant_runs_here_offline(pinned),
        _ => t::bots::assistant_runs_here(pinned),
    })
}

pub fn reach_line(reach: &Value) -> Option<String> {
    let mut lines = Vec::new();
    if let Some(node) = reach["fellBack"]["node"].as_str() {
        lines.push(t::bots::assistant_reach_fell_back(node));
    }
    let files = |key: &str| {
        let files = reach[key].as_array().map(Vec::as_slice).unwrap_or_default();
        files
            .last()
            .and_then(|f| f["node"].as_str())
            .map(|node| (files.len() as u64, node.to_string()))
    };
    if let Some((count, node)) = files("failed") {
        lines.push(t::bots::assistant_reach_failed(count, &node));
    }
    if let Some((count, node)) = files("dropped") {
        lines.push(t::bots::assistant_reach_dropped(count, &node));
    }
    if let Some(node) = reach["owed"].as_str() {
        lines.push(t::bots::assistant_reach_owed(node));
    }
    (!lines.is_empty()).then(|| lines.join(" · "))
}

fn runs_on_of(row: &Value) -> Option<String> {
    let lines: Vec<String> = [
        row.get("place").and_then(runs_on_line),
        row.get("reach").and_then(reach_line),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!lines.is_empty()).then(|| lines.join(" · "))
}

impl BotRow {
    pub fn key(&self) -> PersonalKey {
        PersonalKey {
            organization: self.organization.clone(),
            bot: self.bot.clone(),
        }
    }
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
    pub note: String,
    pub brain: String,
    pub moved_from: String,
    pub moved_until: Option<i64>,
    pub back: bool,
    pub media: Vec<String>,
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
    pub current_from: Option<String>,
    pub soul_text: String,
    pub soul_versions: Vec<SoulVersionRow>,
    pub memory: Memory,
    pub skills: Vec<SkillRow>,
    pub journal: Vec<String>,
    pub media: MediaShelf,
    pub thumbs: BTreeMap<String, Vec<u8>>,
    pub approvals: super::action_cards::Approvals,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaRow {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub size: u64,
    pub ai_generated: bool,
    pub pinned: bool,
    pub private: bool,
    pub thumb: bool,
}

pub const THUMBS_SHOWN: usize = 24;
pub const THUMB_SIZE: u64 = 256;

pub fn thumb_request(bot: &BotRow, id: &str) -> Request {
    let mut a = with(bot, "id", json!(id));
    a["size"] = json!(THUMB_SIZE);
    request(ops::BOTS_MEDIA_THUMB, a)
}

pub fn thumb_ids(turns: &[TurnRow], shelf: &MediaShelf) -> Vec<String> {
    let has_thumb = |id: &str| shelf.items.iter().any(|i| i.id == id && i.thumb);
    let mut out: Vec<String> = Vec::new();
    let said = turns.iter().rev().flat_map(|t| t.media.iter().cloned());
    let kept = shelf.items.iter().map(|i| i.id.clone());
    for id in said.chain(kept) {
        if out.len() >= THUMBS_SHOWN {
            break;
        }
        if has_thumb(&id) && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

pub fn thumbs(
    read: &dyn Fn(&Request) -> Result<Value, String>,
    bot: &BotRow,
    ids: &[String],
    had: &BTreeMap<String, Vec<u8>>,
) -> BTreeMap<String, Vec<u8>> {
    ids.iter()
        .take(THUMBS_SHOWN)
        .filter_map(|id| {
            if let Some(bytes) = had.get(id) {
                return Some((id.clone(), bytes.clone()));
            }
            let v = read(&thumb_request(bot, id)).ok()?;
            let bytes = v
                .get("data")
                .and_then(Value::as_str)
                .and_then(from_base64)?;
            Some((id.clone(), bytes))
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaShelf {
    pub items: Vec<MediaRow>,
    pub used: u64,
    pub max: u64,
}

pub fn media_request(bot: &BotRow) -> Request {
    request(ops::BOTS_MEDIA_LIST, args(bot))
}

pub fn media_pin_request(bot: &BotRow, row: &MediaRow) -> Request {
    let mut a = with(bot, "id", json!(row.id));
    a["pinned"] = json!(!row.pinned);
    request(ops::BOTS_MEDIA_PIN, a)
}

pub fn media_remove_request(bot: &BotRow, id: &str) -> Request {
    request(ops::BOTS_MEDIA_REMOVE, with(bot, "id", json!(id)))
}

pub fn media(v: &Value) -> MediaShelf {
    let flag = |s: &Value, k: &str| s.get(k).and_then(Value::as_bool) == Some(true);
    MediaShelf {
        items: rows(v, "items")
            .map(|s| MediaRow {
                id: text(s, "id"),
                kind: text(s, "kind"),
                name: text(s, "name"),
                size: s.get("size").and_then(Value::as_u64).unwrap_or(0),
                ai_generated: flag(s, "aiGenerated"),
                pinned: flag(s, "pinned"),
                private: flag(s, "private"),
                thumb: s.get("thumbId").is_some_and(|v| !v.is_null()),
            })
            .collect(),
        used: v.get("usedBytes").and_then(Value::as_u64).unwrap_or(0),
        max: v.get("maxBytes").and_then(Value::as_u64).unwrap_or(0),
    }
}

pub fn kind_word(kind: &str) -> &'static str {
    match kind {
        "image" => t::bots::assistant_media_kind_image(),
        "audio" => t::bots::assistant_media_kind_audio(),
        "video" => t::bots::assistant_media_kind_video(),
        _ => t::bots::assistant_media_kind_file(),
    }
}

pub fn media_tiles(turn: &TurnRow, shelf: &MediaShelf, ai: &str) -> Vec<String> {
    turn.media
        .iter()
        .map(|id| match shelf.items.iter().find(|i| &i.id == id) {
            Some(i) => {
                let name = if i.name.is_empty() { &i.id } else { &i.name };
                let mut parts = vec![
                    name.clone(),
                    kind_word(&i.kind).to_string(),
                    size_words(i.size),
                ];
                if i.ai_generated {
                    parts.push(ai.to_string());
                }
                parts.join(" · ")
            }
            None => id.clone(),
        })
        .collect()
}

pub fn size_words(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut n = bytes as f64;
    let mut unit = 0;
    while n >= 1000.0 && unit < UNITS.len() - 1 {
        n /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{n:.1} {}", UNITS[unit])
    }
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

pub fn new_chat_request(bot: &BotRow) -> Request {
    request(ops::BOTS_CHAT_NEW, args(bot))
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
            runs_on: runs_on_of(b),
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
    let working = rows(list, "bots")
        .filter(|b| b.get("working").and_then(Value::as_bool) == Some(true))
        .map(|b| PersonalKey {
            organization: text(b, "organization"),
            bot: text(b, "bot"),
        })
        .collect();
    Personal {
        bots,
        broken,
        problems,
        working,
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
            note: text(t, "note"),
            brain: text(t, "brain"),
            moved_from: text(t, "movedFrom"),
            moved_until: t.get("movedUntil").and_then(Value::as_i64),
            back: t.get("back").and_then(Value::as_bool) == Some(true),
            media: t
                .get("media")
                .and_then(Value::as_array)
                .map(|m| {
                    m.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

pub fn current_from(v: &Value) -> Option<String> {
    v.get("currentFrom")
        .and_then(Value::as_str)
        .map(str::to_string)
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
    fetch_with(read, &BTreeMap::new())
}

pub fn fetch_with(
    read: &dyn Fn(&Request) -> Result<Value, String>,
    had: &BTreeMap<String, Vec<u8>>,
) -> Result<(Personal, Option<Page>), String> {
    fetch_selected(read, had, None)
}

pub fn fetch_selected(
    read: &dyn Fn(&Request) -> Result<Value, String>,
    had: &BTreeMap<String, Vec<u8>>,
    selected: Option<&PersonalKey>,
) -> Result<(Personal, Option<Page>), String> {
    let get = |r: Request| read(&r).map_err(|e| format!("{}: {e}", r.op));
    let list = personal(&get(list_request())?);
    let picked = match selected {
        None => assistant(&list),
        Some(key) => list
            .bots
            .iter()
            .find(|b| b.bot == key.bot && b.organization == key.organization),
    };
    let Some(bot) = picked.cloned() else {
        return Ok((list, None));
    };
    let said = get(turns_request(&bot))?;
    let turned = turns(&said);
    let shelf = read(&media_request(&bot))
        .map(|v| media(&v))
        .unwrap_or_default();
    let page = Page {
        thumbs: thumbs(read, &bot, &thumb_ids(&turned, &shelf), had),
        turns: turned,
        current_from: current_from(&said),
        soul_text: text(&get(soul_request(&bot))?, "text"),
        soul_versions: soul_versions(&get(soul_history_request(&bot))?),
        memory: memory(&get(memory_request(&bot))?),
        skills: skills(&get(skills_request(&bot))?),
        journal: journal(&get(journal_request(&bot, None))?),
        media: shelf,
        approvals: read(&super::action_cards::actions_request(&bot))
            .map(|v| super::action_cards::approvals(&v))
            .unwrap_or_default(),
        bot,
    };
    Ok((list, Some(page)))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewPart {
    pub quote: bool,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillPreview {
    pub from: String,
    pub name: String,
    pub sha256: String,
    pub base: String,
    pub replaces: bool,
    pub dropped: Vec<String>,
    pub warnings: Vec<String>,
    pub parts: Vec<PreviewPart>,
}

pub const PREVIEW_LINES: usize = 40;

pub fn skill_preview_request(bot: &BotRow, from: &str) -> Request {
    request(ops::BOTS_SKILL_PREVIEW, with(bot, "from", json!(from)))
}

pub fn skill_preview(from: &str, v: &Value) -> Option<SkillPreview> {
    let sha256 = text(v, "sha256");
    let parts = v.get("parts").and_then(Value::as_array)?;
    if sha256.is_empty() {
        return None;
    }
    let list = |key: &str| {
        rows(v, key)
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    Some(SkillPreview {
        from: from.to_owned(),
        name: text(v, "name"),
        sha256,
        base: text(v, "base"),
        replaces: v.get("replaces").and_then(Value::as_bool).unwrap_or(false),
        dropped: list("dropped"),
        warnings: list("warnings"),
        parts: parts
            .iter()
            .map(|p| PreviewPart {
                quote: text(p, "kind") != "line",
                text: text(p, "text"),
            })
            .collect(),
    })
}

pub fn preview_shown(p: &SkillPreview, all: bool) -> (Vec<PreviewPart>, usize) {
    if all {
        return (p.parts.clone(), 0);
    }
    let mut left = PREVIEW_LINES;
    let mut hidden = 0;
    let mut out = Vec::new();
    for part in &p.parts {
        if !part.quote {
            out.push(part.clone());
            continue;
        }
        let lines: Vec<&str> = part.text.lines().collect();
        let kept = lines.len().min(left);
        hidden += lines.len() - kept;
        if kept == 0 {
            continue;
        }
        left -= kept;
        out.push(PreviewPart {
            quote: true,
            text: lines[..kept].join("\n"),
        });
    }
    (out, hidden)
}

pub fn skill_confirm_request(bot: &BotRow, p: &SkillPreview) -> Request {
    let mut a = with(bot, "from", json!(p.from));
    a["sha256"] = json!(p.sha256);
    a["base"] = json!(p.base);
    request(ops::BOTS_SKILL_INSTALL, a)
}

pub fn journal_steps<'a>(
    loaded: Option<&'a [String]>,
    today: &'a [String],
    picked: bool,
) -> Option<&'a [String]> {
    match loaded {
        Some(steps) => Some(steps),
        None if picked => None,
        None => Some(today),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JournalPick {
    seq: u64,
    pinned: Option<String>,
    today: Option<String>,
}

impl JournalPick {
    pub fn ask(&mut self) -> (u64, Option<String>) {
        self.seq += 1;
        (self.seq, self.pinned.clone())
    }

    pub fn picked(&self) -> bool {
        self.pinned.is_some()
    }

    pub fn pick(&mut self, day: String) {
        self.pinned = (self.today.as_deref() != Some(day.as_str())).then_some(day);
    }

    pub fn answer(&mut self, seq: u64, day: Option<String>) -> Option<Option<String>> {
        if seq != self.seq {
            return None;
        }
        if self.pinned.is_none() {
            self.today = day.clone();
        }
        Some(self.pinned.clone().or(day))
    }
}
