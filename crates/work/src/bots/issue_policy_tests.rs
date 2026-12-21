use super::*;
use crate::bots::{Follow, Instance, Level, TemplateRef};

fn seeded() -> BotStore {
    let s = BotStore::in_memory_for_tests();
    s.upsert_instance(&Instance {
        bot: "planner".into(),
        project: "p".into(),
        organization: "personal".into(),
        level: Level::Active,
        follow: Follow::Follow,
        template: TemplateRef {
            id: "maintainer".into(),
            version: 1,
            hash: "h".into(),
        },
    })
    .unwrap();
    s
}

fn row(number: u64, title: &str, decision: &str) -> IssueRow {
    IssueRow {
        repo: "Acme/App".into(),
        number,
        organization: "personal".into(),
        project: "p".into(),
        title: title.into(),
        filer: "session:s1".into(),
        decision: decision.into(),
        why: "w".into(),
        created_ms: 1_000,
        decided_ms: 1_000,
    }
}

#[test]
fn the_policy_defaults_to_ask_and_survives_a_second_bot() {
    let s = seeded();
    assert_eq!(s.issue_policy("p").unwrap(), Policy::Ask);
    assert!(s.set_issue_policy("p", Policy::Small).unwrap());
    assert_eq!(s.issue_policy("p").unwrap(), Policy::Small);
    s.upsert_instance(&Instance {
        bot: "builder".into(),
        project: "p".into(),
        organization: "personal".into(),
        level: Level::Active,
        follow: Follow::Follow,
        template: TemplateRef {
            id: "maintainer".into(),
            version: 1,
            hash: "h".into(),
        },
    })
    .unwrap();
    assert_eq!(s.issue_policy("p").unwrap(), Policy::Small);
    assert!(s.set_issue_policy("p", Policy::Off).unwrap());
    assert_eq!(s.issue_policy("p").unwrap(), Policy::Off);
}

#[test]
fn an_unknown_project_has_no_policy_to_set() {
    let s = seeded();
    assert!(!s.set_issue_policy("nope", Policy::Off).unwrap());
    assert_eq!(s.issue_policy("nope").unwrap(), Policy::Ask);
}

#[test]
fn the_policy_words_parse_back() {
    for policy in Policy::ALL {
        assert_eq!(Policy::parse(policy.as_str()), Some(policy));
    }
    assert_eq!(Policy::parse("always"), None);
    assert_eq!(Policy::parse(""), None);
}

#[test]
fn a_decision_is_recorded_once_and_found_by_repo_in_any_case() {
    let s = seeded();
    s.note_issue(&row(7, "Fix it", SMALL)).unwrap();
    s.note_issue(&row(7, "Other", CARD)).unwrap();
    let got = s.issue_row("acme/APP", 7).unwrap().unwrap();
    assert_eq!(got.title, "Fix it");
    assert_eq!(got.decision, SMALL);
    assert!(s.issue_queued_by_policy("ACME/app", 7).unwrap());
    assert!(!s.issue_queued_by_policy("acme/app", 8).unwrap());
    assert!(!s.issue_queued_by_policy("acme/other", 7).unwrap());
}

#[test]
fn a_card_queues_only_after_it_is_allowed() {
    let s = seeded();
    s.note_issue(&row(3, "Wait", CARD)).unwrap();
    assert!(!s.issue_queued_by_policy("acme/app", 3).unwrap());
    assert_eq!(s.pending_issue_cards().unwrap().len(), 1);
    assert!(s.decide_issue("acme/app", 3, CARD, ALLOWED, 2_000).unwrap());
    assert!(!s
        .decide_issue("acme/app", 3, CARD, DECLINED, 3_000)
        .unwrap());
    assert!(s.issue_queued_by_policy("acme/app", 3).unwrap());
    assert!(s.pending_issue_cards().unwrap().is_empty());
    assert_eq!(
        s.issue_row("acme/app", 3).unwrap().unwrap().decided_ms,
        2_000
    );
}

#[test]
fn a_declined_card_never_queues() {
    let s = seeded();
    s.note_issue(&row(4, "No", CARD)).unwrap();
    assert!(s
        .decide_issue("acme/app", 4, CARD, DECLINED, 2_000)
        .unwrap());
    assert!(!s.issue_queued_by_policy("acme/app", 4).unwrap());
}

#[test]
fn a_title_repeats_when_only_case_and_spaces_differ_and_it_is_recent() {
    let s = seeded();
    s.note_issue(&row(1, "Fix  the Thing", CARD)).unwrap();
    assert!(s.issue_is_duplicate("p", "fix the thing", 0).unwrap());
    assert!(!s.issue_is_duplicate("p", "fix the thing", 1_001).unwrap());
    assert!(!s.issue_is_duplicate("q", "fix the thing", 0).unwrap());
    assert!(!s.issue_is_duplicate("p", "fix another thing", 0).unwrap());
}

#[test]
fn paths_the_user_guards_are_found_in_prose() {
    let yes = [
        "Update AGENTS.md to say more",
        "the CLAUDE.md file is stale",
        "edit .claude/skills/x/SKILL.md",
        "see docs/notes/chat.md",
        "crates/engine/src/accounts/store.rs leaks",
        "crates/engine/src/settings/keys.rs",
        "fix ~/.claude/settings.json handling",
        "look at `crates/notchlingd/src/settings_ops.rs`.",
        "the repro is in crates/app/src/accounts_view.rs.",
        "docs/notes/hook.md, then more",
    ];
    for text in yes {
        assert!(touches_protected(&[text]), "{text}");
    }
    let no = [
        "The retry loop in crates/app/src/acting.rs never ends",
        "docs/local-api-ops.md lists the op twice",
        "cargo test -p notchling-engine bots::preflight fails",
        "the account switcher text is wrong",
        "Fix the settings page title",
        "",
    ];
    for text in no {
        assert!(!touches_protected(&[text]), "{text}");
    }
    assert!(touches_protected(&["fine", "but see AGENTS.md"]));
}
