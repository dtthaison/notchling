use serde_json::{json, Value};

use super::*;
use crate::inbox::consent_card::ConsentCard;
use crate::inbox::family_fixtures::*;

const DAY: i64 = 86_400_000;

fn grant() -> Value {
    json!({"action": "grant", "bot": "builder", "project": "notchling",
           "tools": ["Read", "Grep", "Edit"], "paths": ["crates/", "docs/"],
           "commands": ["cargo test", "git diff"], "network": false,
           "powers": {"publish": ["push", "draft_pr", "ready", "comment"], "checks": true,
                      "writer": {"tool": "antigravity", "model": "gemini-4-carbon", "effort": "high"},
                      "stepUp": {"tool": "claude", "model": "opus", "effort": "xhigh"}},
           "expiresAt": NOW + 14 * DAY})
}

fn card_of(change: Value, key: &str) -> ConsentCard {
    let view = family(
        "bot_change",
        change,
        json!([{"line": key, "args": {}}]),
        Value::Null,
    );
    ConsentCard::build(&view, &env()).expect("card")
}

#[test]
fn the_grant_card_says_what_the_builder_may_do() {
    let lines = lines(&grant(), NOW);
    assert_eq!(lines[0], "For the project notchling");
    assert_eq!(lines[1], "For the bot builder");
    assert_eq!(lines[2], "It may use Read, Grep, Edit");
    assert_eq!(lines[3], "It may change files in crates/, docs/");
    assert_eq!(lines[4], "It may run cargo test, git diff");
    assert_eq!(lines[5], "It has no network");
    assert_eq!(
        lines[6],
        "Notchling may push its branch, open a draft pull request, mark the pull request ready, write a status comment for it on GitHub"
    );
    assert_eq!(
        lines[7],
        "Its checks run on a machine marked for checks, else on this Mac"
    );
    assert_eq!(
        lines[8],
        "It writes with gemini-4-carbon in antigravity at high"
    );
    assert_eq!(
        lines[9],
        "When that fails, it steps up to opus in claude at xhigh"
    );
    assert!(lines[10].starts_with("This lasts until "));
    assert_eq!(lines.len(), 11);
}

#[test]
fn a_grant_of_nothing_says_so() {
    let change = json!({"action": "grant", "bot": "builder", "project": "notchling",
                        "tools": [], "paths": [], "commands": [], "network": false,
                        "powers": {"publish": [], "checks": false}, "expiresAt": 0});
    let lines = lines(&change, NOW);
    assert_eq!(
        lines,
        [
            "For the project notchling",
            "For the bot builder",
            "It uses no tools",
            "It changes no files",
            "It runs no commands",
            "It has no network",
            "Notchling publishes nothing for it",
            "No checks run for it",
        ]
    );
}

#[test]
fn the_network_is_named_when_the_grant_has_it() {
    let mut change = grant();
    change["network"] = json!(true);
    assert_eq!(lines(&change, NOW)[5], "It may use the network");
}

#[test]
fn a_long_list_is_cut_and_counted() {
    let mut change = grant();
    let many: Vec<String> = (0..11).map(|n| format!("tool{n}")).collect();
    change["tools"] = json!(many);
    let line = lines(&change, NOW)[2].clone();
    assert!(line.starts_with("It may use tool0, tool1"));
    assert!(line.ends_with("tool7 and 3 more"));
    assert!(!line.contains("tool8"));
}

#[test]
fn names_are_cut_and_cleaned() {
    let mut change = grant();
    change["bot"] = json!(format!("bu\u{202e}ilder{}", "x".repeat(200)));
    let line = lines(&change, NOW)[1].clone();
    assert!(!line.contains('\u{202e}'));
    assert!(line.chars().count() < 100);
}

#[test]
fn an_unknown_publish_action_shows_its_own_name() {
    let mut change = grant();
    change["powers"]["publish"] = json!(["merge"]);
    assert_eq!(
        lines(&change, NOW)[6],
        "Notchling may merge for it on GitHub"
    );
}

#[test]
fn a_mark_names_the_machine_and_the_work() {
    let on = json!({"action": "mark", "node": "m1", "kind": "checks", "on": true, "atOnce": 2});
    assert_eq!(
        lines(&on, NOW),
        [
            "Marks the machine m1 to run the Builder's checks",
            "It takes 2 jobs at once"
        ]
    );
    let one = json!({"action": "mark", "node": "m1", "kind": "model", "on": true, "atOnce": 1});
    assert_eq!(lines(&one, NOW)[1], "It takes 1 job at once");
    let off = json!({"action": "mark", "node": "m1", "kind": "publish", "on": false, "atOnce": 3});
    assert_eq!(
        lines(&off, NOW),
        ["Stops the machine m1 from publishing to GitHub"]
    );
}

#[test]
fn a_mark_of_an_unknown_kind_says_nothing() {
    let change = json!({"action": "mark", "node": "m1", "kind": "coffee", "on": true});
    assert!(lines(&change, NOW).is_empty());
}

#[test]
fn a_mark_reads_its_request_arguments_too() {
    let change = json!({"action": "mark",
                        "apply": {"op": "bots.mark.set",
                                  "args": {"node": "m1", "kind": "checks", "on": true}}});
    assert_eq!(
        lines(&change, NOW),
        ["Marks the machine m1 to run the Builder's checks"]
    );
}

#[test]
fn a_shortcut_card_says_which_way_it_goes() {
    let on = json!({"action": "shortcut", "project": "notchling", "on": true});
    assert_eq!(
        lines(&on, NOW),
        [
            "For the project notchling",
            "Small plans in notchling go to the Builder without your approval"
        ]
    );
    let off = json!({"action": "shortcut", "project": "notchling", "on": false});
    assert_eq!(
        lines(&off, NOW)[1],
        "Every plan in notchling waits for your approval"
    );
}

#[test]
fn a_replay_card_says_nothing_is_published() {
    let change = json!({"action": "replay", "set": "march", "items": [1, 2, 3]});
    assert_eq!(
        lines(&change, NOW),
        [
            "Runs the Builder on the set march of past issues. Nothing is published.",
            "It covers 3 issues"
        ]
    );
    let none = json!({"action": "replay", "set": "march"});
    assert_eq!(lines(&none, NOW).len(), 1);
}

#[test]
fn only_the_build_actions_are_taken() {
    assert!(is_build(&grant()));
    assert!(!is_build(&json!({"action": "install"})));
    assert!(!is_build(&json!({"action": "repository"})));
    assert!(!is_build(&Value::Null));
    assert!(lines(&json!({"action": "install"}), NOW).is_empty());
}

#[test]
fn the_card_carries_the_grant_lines() {
    let card = card_of(grant(), "consent-bots-build-grant");
    assert!(card.facts.contains(&"For the bot builder".to_owned()));
    assert!(card
        .facts
        .iter()
        .any(|f| f.starts_with("This lasts until ")));
    assert!(card.allow.enabled());
}

#[test]
fn the_card_carries_the_mark_lines() {
    let change = json!({"action": "mark", "node": "m1", "kind": "checks", "on": true});
    let card = card_of(change, "consent-bots-mark");
    assert!(card
        .facts
        .contains(&"Marks the machine m1 to run the Builder's checks".to_owned()));
}
