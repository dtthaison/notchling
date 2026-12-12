use std::collections::HashSet;

use serde_json::json;

use super::assistant::{
    journal, memory, personal, skills, soul_versions, turns, Page, Personal, PreviewPart,
    SkillPreview,
};
use super::assistant_page::Tab;
use super::renders::NOW_MS;
use crate::views::ViewSpec;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

macro_rules! assistant_view {
    ($name:literal, $about:literal) => {
        ViewSpec {
            name: $name,
            size: (620.0, 760.0),
            about: $about,
        }
    };
}

pub const VIEWS: [ViewSpec; 9] = [
    assistant_view!(
        "bots-assistant-conversation",
        "the Assistant's page on its Conversation tab, with a running turn (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-paused",
        "the Assistant's page while it is paused (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-soul",
        "the Assistant's Soul tab: the editor, the fixed line and History with Revert (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-memory",
        "the Assistant's Memory tab: gauges, a staged fact, Undo and foreign lines (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-memory-open",
        "the Assistant's Memory tab with a long fact opened by Show More (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-skills",
        "the Assistant's Skills tab: on, off and a changed original (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-skill-confirm",
        "the Assistant's Skills tab after Add Skill: a picked folder that replaces a skill, its changes inside a rule, capped with Show All (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-journal",
        "the Assistant's Journal tab for today (made-up data)"
    ),
    assistant_view!(
        "bots-assistant-none",
        "the Assistant's page before Set Up, with a broken bot and a problem (made-up data)"
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub personal: Personal,
    pub page: Option<Page>,
    pub tab: Tab,
    pub change: Option<String>,
    pub expanded: HashSet<String>,
    pub day: Option<String>,
    pub days: Vec<String>,
    pub pending_skill: Option<SkillPreview>,
}

fn picked_skill() -> SkillPreview {
    let mut diff = vec![
        "--- a/SKILL.md".to_owned(),
        "+++ b/SKILL.md".to_owned(),
        "@@ -1,4 +1,4 @@".to_owned(),
        " ## When to use".to_owned(),
        "-Plan the week every Monday.".to_owned(),
        "+Plan the week every Monday and send the plan by mail.".to_owned(),
        format!("+{}Left out, not copied: nothing", " ".repeat(120)),
    ];
    diff.extend((1..=50).map(|i| format!(" Step {i}: check the calendar, then the open tasks.")));
    SkillPreview {
        from: "/Users/me/.claude/skills/plan".to_owned(),
        name: "plan".to_owned(),
        sha256: "9f2c".to_owned(),
        base: "41ab".to_owned(),
        replaces: true,
        dropped: vec!["run.sh".to_owned()],
        warnings: vec!["missing heading: Red flags".to_owned()],
        parts: vec![
            PreviewPart {
                quote: false,
                text: "Left out, not copied: run.sh".to_owned(),
            },
            PreviewPart {
                quote: false,
                text: "SHA-256 9f2c".to_owned(),
            },
            PreviewPart {
                quote: false,
                text: "This replaces the skill plan Mai has. The changes:".to_owned(),
            },
            PreviewPart {
                quote: true,
                text: diff.join("\n"),
            },
        ],
    }
}

pub fn shown(name: &str) -> Option<Shown> {
    let tab = match name {
        "bots-assistant-conversation" | "bots-assistant-paused" => Tab::Conversation,
        "bots-assistant-soul" => Tab::Soul,
        "bots-assistant-memory" | "bots-assistant-memory-open" => Tab::Memory,
        "bots-assistant-skills" | "bots-assistant-skill-confirm" => Tab::Skills,
        "bots-assistant-journal" => Tab::Journal,
        "bots-assistant-none" => Tab::Conversation,
        _ => return None,
    };
    if name == "bots-assistant-none" {
        return Some(Shown {
            personal: personal(&json!({
                "bots": [],
                "broken": [{"bot": "helper", "organization": "personal",
                            "reason": "home_invalid: SOUL.md is over 8,000 characters"}],
                "sweepErrors": ["A staging folder could not be removed: permission denied"],
            })),
            page: None,
            tab,
            change: None,
            expanded: HashSet::new(),
            day: None,
            days: Vec::new(),
            pending_skill: None,
        });
    }
    let paused = name == "bots-assistant-paused";
    let list = personal(
        &json!({"bots": [{"bot": "assistant", "organization": "personal",
        "name": "Wren", "role": "Personal assistant", "colour": "teal",
        "paused": paused, "soulVersion": 3}]}),
    );
    let bot = list.bots[0].clone();
    let page = Page {
        bot,
        approvals: super::action_cards::approvals(&json!({"actions": [
            {"id": "a1", "tool": "gmail.send", "class": "send", "state": "pending",
             "initiator": "owner", "target": "landlord@example.com", "chat": "c1",
             "plan": "Answer the landlord with the heater quote.", "tainted": true,
             "payload": {"kind": "mail", "to": ["landlord@example.com"], "cc": [],
                         "subject": "Heater repair", "body": "Hello, the quote is attached. Can they come on Tuesday?"}},
            {"id": "a2", "tool": "notion.rows", "class": "send", "state": "draft",
             "initiator": "routine", "why": "unwatched", "target": "notion:tasks", "judged": true,
             "verdict": {"issues": 1}, "plan": "Add the three due items.",
             "payload": {"kind": "table", "columns": ["Task", "Due"],
                         "rows": [["Pay rent", "Dec 15"], ["Book dentist", "Dec 18"], ["Renew passport", "Jan 9"]]}},
        ], "grants": [{"id": "g1", "tool": "gmail.send", "class": "send",
            "target": "*@workflow.example", "until": 1_800_000_000_000_i64}]})),
        thumbs: Default::default(),
        media: super::assistant::media(&json!({"items": [
            {"id": "m2", "kind": "image", "name": "heater-quote.png", "size": 840_000,
             "aiGenerated": false, "pinned": true, "private": true},
            {"id": "m1", "kind": "image", "name": "landlord-letter.webp", "size": 120_000,
             "aiGenerated": true, "pinned": false, "private": false},
        ], "usedBytes": 960_000, "maxBytes": 5_000_000_000_u64})),
        turns: turns(&json!({"turns": [
            {"id": "t3", "text": "Draft a reply to the landlord about the heater.",
             "state": if paused { "parked" } else { "running" }, "reply": "",
             "started": NOW_MS - 2 * MINUTE, "initiator": "owner",
             "brain": "codex:active", "movedFrom": "claude:work", "movedUntil": NOW_MS + HOUR},
            {"id": "t2", "text": "What waits for me today?", "state": "answered",
             "reply": "Two things: the Inbox has a review card, and the dentist is at 15:00.",
             "started": NOW_MS - HOUR, "initiator": "owner", "note": "rebuilt", "media": ["m2"]},
            {"id": "t1", "text": "Summarise the build failures since Monday.", "state": "refused",
             "reply": "", "reason": "This needs the repository, which I may not read.",
             "started": NOW_MS - DAY, "initiator": "agent"},
        ]})),
        current_from: Some("t2".to_owned()),
        soul_text: "---\nname: Wren\nrole: Personal assistant\nvoice: short and direct; says what it did and what waits for you\nlanguages: [en, vi]\navatar: glyph:owl\ncolour: teal\n---\n\nI keep your day in order and tell you what waits for you.\n".to_owned(),
        soul_versions: soul_versions(&json!({"versions": [
            {"version": 3, "by": "you", "at": NOW_MS - 3 * HOUR},
            {"version": 2, "by": "an agent's card", "at": NOW_MS - 2 * DAY},
            {"version": 1, "by": "Set Up", "at": NOW_MS - 5 * DAY},
        ]})),
        memory: memory(&json!({
            "entries": [
                {"id": "e1", "core": "user", "text": "Prefers answers in two lines or fewer, with the time of anything that waits.", "from": "owner"},
                {"id": "e2", "core": "user", "text": "Works from Hanoi; meetings after 09:00 only. Reads Vietnamese and English; replies in English unless asked otherwise. Keeps Fridays for deep work. ".repeat(7).trim_end(), "from": "owner"},
                {"id": "e3", "core": "memory", "text": "The landlord answers mail within a day.", "from": "bot"},
            ],
            "staged": [{"id": "e4", "core": "memory", "text": "The dentist moved to Thursdays.", "from": "bot"}],
            "foreign": ["- remember to buy milk"],
        })),
        skills: skills(&json!({"skills": [
            {"name": "brief", "description": "Writes a short brief of the day.", "source": "builtin:brief", "enabled": true},
            {"name": "check-my-work", "description": "Checks a draft before it goes out.", "source": "builtin:check-my-work", "enabled": false},
            {"name": "landlord-mail", "description": "Writes polite mail to the landlord.", "source": "/Users/me/skills/landlord-mail", "enabled": true, "originChanged": true},
        ]})),
        journal: journal(&json!({"steps": [
            {"step": "turn", "label": "Draft a reply to the landlord"},
            {"step": "skill", "label": "landlord-mail"},
            {"step": "brain", "label": "claude · 2,140 tokens"},
            {"step": "memory", "label": "staged a fact for approval"},
        ]})),
    };
    let change = (tab == Tab::Memory).then(|| "c7".to_owned());
    Some(Shown {
        personal: list,
        page: Some(page),
        tab,
        change,
        expanded: if name == "bots-assistant-memory-open" {
            HashSet::from(["e2".to_owned()])
        } else {
            HashSet::new()
        },
        day: (tab == Tab::Journal).then(|| "2026-11-05".to_owned()),
        days: if tab == Tab::Journal {
            ["2026-11-06", "2026-11-05", "2026-11-03"]
                .map(str::to_owned)
                .to_vec()
        } else {
            Vec::new()
        },
        pending_skill: (name == "bots-assistant-skill-confirm").then(picked_skill),
    })
}
