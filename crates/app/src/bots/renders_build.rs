use serde_json::{json, Value};

use super::renders::NOW_MS;
use crate::views::ViewSpec;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

pub const STEPS: [&str; 27] = [
    "writing",
    "checking_repro",
    "checking",
    "preparing",
    "fixing",
    "step_up",
    "reviewing",
    "re_reviewing",
    "publishing",
    "ci",
    "ready",
    "limit",
    "budget",
    "wip",
    "no_machine",
    "low_disk",
    "low_memory",
    "slow_here",
    "leftover",
    "vault_off",
    "needs_network",
    "unsaved",
    "ci_red",
    "too_big",
    "protected",
    "repro_unclear",
    "review_split",
];

macro_rules! step_view {
    ($name:literal) => {
        ViewSpec {
            name: $name,
            size: (620.0, 760.0),
            about:
                "the room of an item at one build step, with its progress and proof (made-up data)",
        }
    };
}

pub const VIEWS: [ViewSpec; 29] = [
    ViewSpec {
        name: "bots-work-build",
        size: (960.0, 820.0),
        about: "the work list with a row at each step of a build and of its review (made-up data)",
    },
    ViewSpec {
        name: "bots-work-stuck",
        size: (960.0, 980.0),
        about: "the work list with a row for each reason an item is parked or waits for you (made-up data)",
    },
    step_view!("bots-step-writing"),
    step_view!("bots-step-checking-repro"),
    step_view!("bots-step-checking"),
    step_view!("bots-step-preparing"),
    step_view!("bots-step-fixing"),
    step_view!("bots-step-step-up"),
    step_view!("bots-step-reviewing"),
    step_view!("bots-step-re-reviewing"),
    step_view!("bots-step-publishing"),
    step_view!("bots-step-ci"),
    step_view!("bots-step-ready"),
    step_view!("bots-step-limit"),
    step_view!("bots-step-budget"),
    step_view!("bots-step-wip"),
    step_view!("bots-step-no-machine"),
    step_view!("bots-step-low-disk"),
    step_view!("bots-step-low-memory"),
    step_view!("bots-step-slow-here"),
    step_view!("bots-step-leftover"),
    step_view!("bots-step-vault-off"),
    step_view!("bots-step-needs-network"),
    step_view!("bots-step-unsaved"),
    step_view!("bots-step-ci-red"),
    step_view!("bots-step-too-big"),
    step_view!("bots-step-protected"),
    step_view!("bots-step-repro-unclear"),
    step_view!("bots-step-review-split"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Building,
    Stuck,
    Step(&'static str),
}

pub fn page(name: &str) -> Option<Page> {
    match name {
        "bots-work-build" => Some(Page::Building),
        "bots-work-stuck" => Some(Page::Stuck),
        other => {
            let detail = other.strip_prefix("bots-step-")?.replace('-', "_");
            STEPS.iter().find(|s| **s == detail).map(|s| Page::Step(s))
        }
    }
}

pub fn shown_of(detail: &str) -> (&'static str, &'static str) {
    match detail {
        "writing" | "checking_repro" | "checking" | "preparing" | "fixing" | "step_up" => {
            ("building", "building")
        }
        "reviewing" | "re_reviewing" | "publishing" | "ci" => ("review", "review"),
        "ready" | "ci_red" | "review_split" => ("waiting_for_you", "waiting_for_you:merge"),
        "too_big" | "protected" | "repro_unclear" => ("waiting_for_you", "waiting_for_you:issue"),
        _ => ("parked", "parked:building"),
    }
}

fn row(n: usize, detail: &str) -> Value {
    let (shown, state) = shown_of(detail);
    json!({"id": format!("w{n}"), "project": "notchling", "title": format!("Item {n}"),
           "state": state, "shown": shown, "since": NOW_MS - (n as i64 + 1) * 20 * MINUTE,
           "priority": "normal", "origin": "app", "owner": "builder", "detail": detail,
           "held": false, "links": {"issue": format!("acme/notchling#{}", 400 + n)},
           "tasks": {"done": 0, "total": 0}})
}

pub fn list_of(details: &[&str]) -> Value {
    let items: Vec<Value> = details
        .iter()
        .enumerate()
        .map(|(n, detail)| row(n + 1, detail))
        .collect();
    json!({"items": items})
}

pub fn build_list() -> Value {
    list_of(&STEPS[..10])
}

pub fn stuck_list() -> Value {
    list_of(&STEPS[10..])
}

fn has_pr(detail: &str) -> bool {
    matches!(
        detail,
        "re_reviewing" | "publishing" | "ci" | "ready" | "ci_red" | "review_split"
    )
}

fn has_proof(detail: &str) -> bool {
    has_pr(detail) || detail == "reviewing"
}

pub fn progress_of(detail: &str) -> Value {
    let checks = match detail {
        "writing" | "checking_repro" | "preparing" => {
            json!({"passed": 0, "failed": 0, "running": 0})
        }
        "checking" => json!({"passed": 2, "failed": 0, "running": 2}),
        "fixing" | "step_up" | "ci_red" => json!({"passed": 3, "failed": 1, "running": 0}),
        "ci" => json!({"passed": 3, "failed": 0, "running": 1}),
        _ => json!({"passed": 4, "failed": 0, "running": 0}),
    };
    let mut progress = json!({
        "state": shown_of(detail).0, "detail": detail, "attempt": 1, "writerRuns": 1,
        "stepUps": 0, "fixRounds": 0, "reviewRounds": 0, "ciRounds": 0, "checkMs": 252_000,
        "units": 14, "head": "9f3c2ab41d7e", "checks": checks, "weekShare": 0.12
    });
    if matches!(detail, "fixing" | "step_up" | "ci_red" | "re_reviewing") {
        progress["fixRounds"] = json!(1);
        progress["writerRuns"] = json!(2);
        progress["attempt"] = json!(2);
    }
    if detail == "step_up" {
        progress["stepUps"] = json!(1);
    }
    if matches!(
        detail,
        "re_reviewing" | "publishing" | "ci" | "ready" | "ci_red" | "review_split"
    ) {
        progress["reviewRounds"] = json!(1);
    }
    if detail == "ci_red" {
        progress["ciRounds"] = json!(1);
    }
    if has_pr(detail) {
        progress["pr"] = json!({"number": 421, "url": "https://github.com/acme/notchling/pull/421",
                                "draft": detail != "ready"});
    }
    if shown_of(detail).0 == "parked" {
        progress["parkedUntil"] = json!(NOW_MS + 2 * HOUR + 5 * MINUTE);
    }
    progress
}

pub fn proof_of(detail: &str) -> Option<Value> {
    if !has_proof(detail) {
        return None;
    }
    let verdict = if detail == "review_split" {
        "changes"
    } else {
        "approve"
    };
    Some(json!({
        "item": "w1", "issue": 401, "spec": {"sha256": "5c1f0a9e3b7d2468aa01"},
        "base": "6fb813c6", "head": "9f3c2ab41d7e",
        "commits": [{"sha": "a1b2c3d4", "role": "test"}, {"sha": "e5f6a7b8", "role": "fix"},
                    {"sha": "0c9d8e7f", "role": "review_fix"}],
        "repro": {"main": {"sha": "6fb813c6", "result": "fail", "log": "repro-main.log"},
                  "branch": {"sha": "9f3c2ab41d7e", "result": "pass", "log": "repro-branch.log"}},
        "checks": [
            {"kind": "full", "node": "m1", "result": "pass", "ms": 252_000, "log": "full.log"},
            {"kind": "docs", "node": "m1", "result": "pass", "ms": 4_000, "log": "docs.log"},
            {"kind": "flutter", "node": "m1", "result": "skip", "ms": 0, "log": "flutter.log"}],
        "zone": {"result": "pass", "protected": []},
        "scope": {"files": 3, "lines": 87},
        "review": {"model": "gemini-4-carbon", "verdict": verdict, "rounds": 1,
                   "findings": {"must": 0, "should": 2}},
        "writer": {"tool": "antigravity", "model": "gemini-4-carbon", "effort": "high",
                   "runs": 2, "stepUp": false},
        "cost": {"units": 14, "tokens": 183_000}, "outputs": []
    }))
}

pub fn room_of(detail: &str) -> Value {
    let (shown, state) = shown_of(detail);
    json!({
        "id": "w1", "project": "notchling", "title": "Fix the Inbox tab count", "state": state,
        "shown": shown, "since": NOW_MS - HOUR, "origin": "app", "priority": "normal",
        "held": false, "detail": detail, "owner": "builder", "parent": null,
        "links": {"issue": "acme/notchling#401"}, "session": "claude:0b1c2d3e4f5a",
        "tasks": {"done": 2, "total": 2}, "hasMore": false, "children": [],
        "taskList": [{"n": "1", "title": "Write the test", "status": "done"},
                     {"n": "2", "title": "Fix the count", "status": "done"}],
        "events": [{"n": 1, "atMs": NOW_MS - HOUR, "kind": "step", "by": "code", "run": null,
                    "card": null, "from": null, "to": null, "count": null, "detail": detail}],
        "notes": [], "progress": progress_of(detail)
    })
}

#[cfg(target_os = "macos")]
pub fn build(name: &str, cx: &mut gpui::App) -> Option<gpui::AnyView> {
    use gpui::AppContext;

    use super::items::WorkBoard;
    use super::model::Board;
    use super::room::Room;
    use super::view::BotsView;

    let which = page(name)?;
    Some(
        cx.new(|cx| {
            let quiet = Board {
                on: true,
                ..Board::default()
            };
            let mut view = BotsView::fixed(quiet, NOW_MS, false, cx);
            match which {
                Page::Building => view.work = Some(WorkBoard::from_reply(&build_list())),
                Page::Stuck => view.work = Some(WorkBoard::from_reply(&stuck_list())),
                Page::Step(detail) => {
                    let proof = proof_of(detail);
                    if let Some(model) = Room::from_reply(&room_of(detail), None) {
                        view.set_room(model.with_proof(proof.as_ref()), cx);
                    }
                }
            }
            view
        })
        .into(),
    )
}
