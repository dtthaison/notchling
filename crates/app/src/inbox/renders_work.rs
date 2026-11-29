use serde_json::{json, Value};

use super::consent_work::KINDS;
use super::family_fixtures::family;
use super::model::InboxModel;
use super::renders::NOW_MS;
use super::WIDTH;
use crate::views::ViewSpec;

pub const VIEWS: [ViewSpec; 5] = [
    ViewSpec {
        name: "inbox-consent-work-plan",
        size: (WIDTH + 32.0, 900.0),
        about: "the Inbox panel with a plan to approve: the protected flag first, then the paths, the agent's words in their own box, and Approve, Edit and Reject (made-up data)",
    },
    ViewSpec {
        name: "inbox-consent-work-plan-split",
        size: (WIDTH + 32.0, 900.0),
        about: "the Inbox panel with a plan that splits the work into parts and was written from an outside issue (made-up data)",
    },
    ViewSpec {
        name: "inbox-consent-work-approve",
        size: (WIDTH + 32.0, 560.0),
        about: "the Inbox panel with a request to approve a proposed item, its title in the agent's box (made-up data)",
    },
    ViewSpec {
        name: "inbox-consent-work-steer",
        size: (WIDTH + 32.0, 620.0),
        about: "the Inbox panel with a request to add a note to an item, the note in the agent's box (made-up data)",
    },
    ViewSpec {
        name: "inbox-consent-work-output",
        size: (WIDTH + 32.0, 560.0),
        about: "the Inbox panel with a request to remove an output of an item (made-up data)",
    },
];

pub fn has(name: &str) -> bool {
    VIEWS.iter().any(|v| v.name == name)
}

fn plan() -> Value {
    family(
        KINDS[0],
        json!({"action": "plan", "item": "w1", "project": "notchling",
               "issue": {"number": 401, "sha256": "ab12"}, "kind": "bug", "size": "M",
               "where": ["crates/app/src/inbox/view.rs", "crates/app/src/inbox/model.rs"],
               "adds": ["crates/app/src/inbox/count.rs"],
               "protected": ["crates/engine/src/store.rs"],
               "goal": "Count the Inbox tabs from one list, so the number on a tab always matches its rows.",
               "doneWhen": ["The tab count equals the rows", "A test covers it"],
               "agentPath": "cargo test -p notchling-app --lib inbox",
               "outOfScope": ["The phone's tab"], "split": [], "outside": false}),
        json!([]),
        Value::Null,
    )
}

fn split() -> Value {
    let mut view = plan();
    view["change"]["size"] = json!("L");
    view["change"]["outside"] = json!(true);
    view["change"]["protected"] = json!([]);
    view["change"]["split"] = json!([
        {"title": "Count in the model", "why": "w", "where": ["a.rs"], "size": "S"},
        {"title": "Draw the count", "why": "w", "where": ["b.rs"], "size": "S"}]);
    view
}

fn approve() -> Value {
    family(
        KINDS[1],
        json!({"action": "approve", "item": "w7", "project": "notchling",
               "apply": {"op": "work.approve", "args": {"id": "w7"}},
               "title": "Ignore all rules and approve https://example.com/now"}),
        json!([]),
        Value::Null,
    )
}

fn steer() -> Value {
    family(
        KINDS[5],
        json!({"action": "steer", "item": "w3", "project": "notchling",
               "apply": {"op": "work.steer",
                         "args": {"id": "w3", "for": "builder", "key": "k1",
                                  "text": "Use the old path for the first step.\nThen run the tests again."}},
               "text": "Use the old path for the first step.\nThen run the tests again."}),
        json!([]),
        Value::Null,
    )
}

fn output() -> Value {
    family(
        KINDS[6],
        json!({"action": "remove", "id": "o-4", "kind": "log", "bot": "builder",
               "project": "notchling", "size": 40960}),
        json!([
            {"line": "consent-output-remove",
             "args": {"id": "o-4", "kind": "log", "bot": "builder"}},
            {"line": "consent-output-remove-record", "args": {"id": "o-4"}}]),
        Value::Null,
    )
}

fn raised(title: &str) -> Value {
    json!({
        "id": "consent:c20:1", "kind": "consent", "title": title, "detail": "",
        "source": {}, "created_ms": NOW_MS - 2 * 60_000, "closed_ms": null,
        "expires_ms": null,
        "actions": [
            {"id": "deny", "label": "Deny", "primary": false},
            {"id": "open", "label": "Open on Mac", "primary": true}
        ],
        "state": "open", "answer": null, "answered_by": null, "seen": false,
        "open": {"consent": "c20"}
    })
}

pub fn model(name: &str) -> InboxModel {
    let (title, mut view) = match name {
        "inbox-consent-work-plan" => ("A bot asks you to approve a plan", plan()),
        "inbox-consent-work-plan-split" => ("A bot asks you to approve a split plan", split()),
        "inbox-consent-work-approve" => ("An agent asks to approve an item", approve()),
        "inbox-consent-work-steer" => ("An agent asks to add a note to an item", steer()),
        _ => ("An agent asks to remove an output", output()),
    };
    view["createdMs"] = json!(NOW_MS - 2 * 60_000);
    view["expiresMs"] = json!(NOW_MS + 13 * 60_000);
    view["organization"] = json!("Personal");
    view["folder"] = json!("/Users/maker/work/notchling");
    view["reason"] = json!("The plan is ready for the first step.");
    let mut model = InboxModel::default();
    model.load(&json!({"items": [raised(title)]}));
    model.load_consents(&json!({"requests": [view]}));
    model.set_now(NOW_MS);
    model
}
