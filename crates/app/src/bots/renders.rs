use serde_json::{json, Value};

use super::model::{Board, Raw};
use crate::views::ViewSpec;

pub const NOW_MS: i64 = 1_794_096_000_000;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub const VIEWS: [ViewSpec; 5] = [
    ViewSpec {
        name: "bots-board",
        size: (960.0, 640.0),
        about: "the Bots board: a busy project, a parked one and a quiet fold (made-up data)",
    },
    ViewSpec {
        name: "bots-board-quiet",
        size: (960.0, 640.0),
        about: "the Bots board with the quiet fold open (made-up data)",
    },
    ViewSpec {
        name: "bots-board-empty",
        size: (960.0, 560.0),
        about: "the Bots board when no bot is installed (made-up data)",
    },
    ViewSpec {
        name: "bots-board-narrow",
        size: (620.0, 640.0),
        about: "the Bots board in a narrow window: the Sidebar folds behind its button and the details sit above the page (made-up data)",
    },
    ViewSpec {
        name: "bots-board-search",
        size: (960.0, 640.0),
        about: "the Bots board with a search in the Sidebar that matches bots by name, role and project (made-up data)",
    },
];

pub const SEARCH: &str = "review";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Busy,
    QuietOpen,
    Empty,
}

impl Shown {
    pub fn quiet_open(self) -> bool {
        self == Shown::QuietOpen
    }
}

pub fn shown(name: &str) -> Option<Shown> {
    match name {
        "bots-board" | "bots-board-narrow" | "bots-board-search" => Some(Shown::Busy),
        "bots-board-quiet" => Some(Shown::QuietOpen),
        "bots-board-empty" => Some(Shown::Empty),
        _ => None,
    }
}

fn bot(project: &str, bot: &str, level: &str, paused: bool) -> Value {
    json!({"bot": bot, "project": project, "organization": "personal",
           "level": level, "follow": "pin", "paused": paused, "hasRepository": project != "notchling",
           "issuePolicy": if project == "notchling" { "small" } else { "ask" }})
}

fn run(ago_ms: i64, outcome: Option<&str>, machine: &str, tool: &str) -> Value {
    json!({"id": format!("r{ago_ms}"), "startedMs": NOW_MS - ago_ms, "machine": machine,
           "tool": tool, "model": "m", "outcome": outcome})
}

fn item(id: &str, title: &str, state: &str) -> Value {
    json!({"id": id, "title": title, "state": state})
}

pub fn raw(which: Shown) -> Raw {
    if which == Shown::Empty {
        return Raw {
            on: true,
            bots: json!({"bots": [], "on": true}),
            ..Raw::default()
        };
    }
    Raw {
        on: true,
        bots: json!({"on": true, "bots": [
            bot("notchling", "planner", "active", false),
            bot("notchling", "builder", "active", false),
            bot("notchling", "reviewer", "active", false),
            bot("docs", "reviewer", "review_only", false),
            bot("website", "reviewer", "review_only", true),
            bot("sandbox", "scout", "watch", false),
        ]}),
        builders: vec![("notchling".into(), json!({"checksRun": {"at": "this_mac"}}))],
        triggers: [
            (
                ("notchling".into(), "reviewer".into()),
                json!({"triggers": [
                    {"id": "heads", "recipe": "review_heads", "on": true,
                     "when": {"kind": "cron", "expr": "0 * * * *", "tz": "UTC"},
                     "nextMs": NOW_MS + 42 * MINUTE, "lastSkipMs": NOW_MS - 18 * MINUTE,
                     "lastSkipWhy": "five_hour"},
                    {"id": "digest", "recipe": "review_digest", "on": false,
                     "when": {"kind": "cron", "expr": "0 9 * * 1-5", "tz": "UTC"},
                     "lastRun": {"startedMs": NOW_MS - 2 * HOUR, "outcome": "pass"}},
                ]}),
            ),
            (
                ("notchling".into(), "planner".into()),
                json!({"triggers": []}),
            ),
            (
                ("notchling".into(), "builder".into()),
                json!({"triggers": []}),
            ),
            (("docs".into(), "reviewer".into()), json!({"triggers": []})),
            (
                ("website".into(), "reviewer".into()),
                json!({"triggers": []}),
            ),
            (("sandbox".into(), "scout".into()), json!({"triggers": []})),
        ]
        .into_iter()
        .collect(),
        runs: vec![
            (
                "notchling".into(),
                json!({"runs": [
                    run(5 * MINUTE, None, "m1", "claude"),
                    run(2 * HOUR, Some("pass"), "m1", "claude"),
                    run(3 * HOUR, Some("issues"), "vps-sing-1", "codex"),
                    run(5 * HOUR, Some("failed"), "m1", "claude"),
                ]}),
            ),
            (
                "docs".into(),
                json!({"runs": [run(DAY + 3 * HOUR, Some("pass"), "m1", "agy")]}),
            ),
            (
                "website".into(),
                json!({"runs": [run(4 * DAY, Some("interrupted"), "m1", "claude")]}),
            ),
        ],
        items: vec![
            (
                "notchling".into(),
                json!({"items": [
                    item("w1", "Fix the Inbox tab count", "waiting_for_you:issue"),
                    item("w2", "Review the bots ops", "parked:review"),
                ]}),
            ),
            ("docs".into(), json!({"items": []})),
        ],
        details: vec![(
            "w2".into(),
            json!({"events": [{"atMs": NOW_MS - HOUR, "kind": "transitioned",
                               "to": "parked:review", "count": NOW_MS + 2 * HOUR + 5 * MINUTE}]}),
        )],
        reviews: vec![(
            "notchling".into(),
            json!({"reviews": [
                {"repo": "acme/notchling", "pull": 412, "head": "9f3c2ab41d", "verdict": "changes",
                 "total": 2, "feedback": null, "findingsCut": false, "findings": [
                    {"claim": "The retry loop never ends when the daemon is down.",
                     "severity": "high", "file": "crates/app/src/acting.rs", "line": 88},
                    {"claim": "The error text is shown without a limit.",
                     "severity": "low", "file": "crates/app/src/bots/view.rs", "line": 14}]},
                {"repo": "acme/notchling", "pull": 409, "head": "17aa09c3e2", "verdict": "approve",
                 "total": 0, "feedback": null, "findings": []}],
                "precision": {"useful": 5, "notUseful": 2}}),
        )],
        verdicts: vec![(
            "notchling".into(),
            json!({"project": "notchling", "verdicts": [
                {"project": "notchling", "repo": "acme/notchling", "number": 431, "class": "bug",
                 "outcome": "reproduced", "detail": "The Inbox count stays at 2 after an answer.",
                 "duplicateOf": null, "missing": [], "test": "inbox::count_drops_after_answer",
                 "createdMs": NOW_MS - 3 * HOUR, "trust": "model"},
                {"project": "notchling", "repo": "acme/notchling", "number": 428, "class": "bug",
                 "outcome": "duplicate", "detail": "", "duplicateOf": 402, "missing": [],
                 "test": null, "createdMs": NOW_MS - 5 * HOUR, "trust": "model"},
                {"project": "notchling", "repo": "acme/notchling", "number": 425, "class": "bug",
                 "outcome": "needs_details", "detail": "No steps are given.", "duplicateOf": null,
                 "missing": ["version", "steps"], "test": null,
                 "createdMs": NOW_MS - 8 * HOUR, "trust": "model"},
                {"project": "notchling", "repo": "acme/notchling", "number": 420, "class": "feature",
                 "outcome": "fits", "detail": "It follows the agents-first goal.", "duplicateOf": null,
                 "missing": [], "test": null, "createdMs": NOW_MS - DAY, "trust": "model"}]}),
        )],
        work: None,
    }
}

pub fn board(which: Shown) -> Board {
    Board::from_raw(&raw(which), NOW_MS)
}
