use serde_json::{json, Value};

use super::*;
use crate::inbox::consent_family::{capped, family_apply, PURPOSE_CHARS};
use crate::inbox::family_fixtures::*;

fn bots_view(only: Value, reason: Option<&str>) -> Value {
    let args = json!({"template": "maintainer", "project": "notchling", "organization": "personal",
                      "only": only, "schedule": {"expr": "0 9 * * 1-5", "tz": "UTC"}});
    let mut view = family(
        "bot_change",
        json!({"action": "install", "apply": {"op": "bots.install", "args": args}}),
        json!([{"line": "consent-bots-install", "args": {"template": "maintainer", "count": 4}}]),
        Value::Null,
    );
    if let Some(reason) = reason {
        view["reason"] = json!(reason);
    }
    view
}

#[test]
fn a_bot_card_names_the_template_the_project_and_what_the_bots_may_do() {
    let card = ConsentCard::build(&bots_view(json!([]), None), &env()).expect("card");
    assert_eq!(card.facts[0], "Sets up 4 bots from the maintainer template");
    assert_eq!(card.facts[1], "For the project notchling");
    assert_eq!(
        card.facts[2],
        "They may use Read, Grep, Glob, Edit, Write and run git log, rg, notchling work task, notchling work note, notchling work report, notchling work propose. This lasts 14 days."
    );
    assert_eq!(
        card.facts[3],
        "Runs on the schedule 0 9 * * 1-5 in the time zone UTC"
    );
    assert!(card.allow.enabled() && card.app_applied && card.parts.is_empty());
}

#[test]
fn only_the_chosen_bots_count_towards_the_grant() {
    let card = ConsentCard::build(&bots_view(json!(["reviewer"]), None), &env()).expect("card");
    assert_eq!(
        card.facts[2],
        "They use no tools and run no commands. This lasts 14 days."
    );
}

#[test]
fn allow_calls_bots_install_with_the_card_id() {
    let view = bots_view(json!([]), None);
    let apply = family_apply(&view).expect("apply");
    assert_eq!(apply.op, "bots.install");
    let request = apply.request("c20", &[], None);
    assert_eq!(request["consentId"], "c20");
    assert_eq!(request["template"], "maintainer");
    assert_eq!(request["project"], "notchling");
    assert!(request.get("parts").is_none());
}

#[test]
fn the_purpose_is_capped_and_shown_as_the_agents_words() {
    let long = "x".repeat(PURPOSE_CHARS + 50);
    let card = ConsentCard::build(&bots_view(json!([]), Some(&long)), &env()).expect("card");
    let says = card.says.expect("says");
    assert_eq!(says.text.chars().count(), PURPOSE_CHARS + 1);
    assert!(says.text.ends_with('\u{2026}'));
    assert_eq!(capped("short <b>"), "short <b>");
}

#[test]
fn the_schedule_line_shows_the_time_zone_it_is_read_in() {
    let mut view = bots_view(json!([]), None);
    view["change"]["apply"]["args"]["schedule"] =
        json!({"expr": "0 9 * * 1-5", "tz": "Asia/Ho_Chi_Minh"});
    let card = ConsentCard::build(&view, &env()).expect("card");
    assert_eq!(
        card.facts[3],
        "Runs on the schedule 0 9 * * 1-5 in the time zone Asia/Ho_Chi_Minh"
    );
    view["change"]["apply"]["args"]["schedule"] = json!("0 9 * * 1-5");
    let card = ConsentCard::build(&view, &env()).expect("card");
    assert_eq!(
        card.facts[3],
        "Runs on the schedule 0 9 * * 1-5 in the time zone UTC"
    );
}

#[test]
fn a_skill_card_shows_the_whole_skill_text_uncut() {
    let body: String = (0..2_000).map(|i| format!("line {i}\n")).collect();
    let view = family(
        "bot_change",
        json!({"action": "skill", "apply": {"op": "bots.skill.install",
                "args": {"bot": "assistant", "staged": "ab"}}}),
        json!([{"line": "consent-bots-skill", "args": {"bot": "assistant", "text": body}}]),
        Value::Null,
    );
    let card = ConsentCard::build(&view, &env()).expect("card");
    let shown = card
        .facts
        .iter()
        .find(|f| f.contains("line 0"))
        .expect("the skill text");
    assert!(shown.ends_with("line 1999\n"), "cut");
    assert!(shown.chars().count() > body.chars().count());
}

#[test]
fn a_skill_card_with_parts_draws_the_text_inside_a_rule_not_in_its_lines() {
    let view = family(
        "bot_change",
        json!({"action": "skill", "apply": {"op": "bots.skill.install",
                "args": {"bot": "assistant", "staged": "ab"}}}),
        json!([{"line": "consent-bots-skill", "args": {"bot": "assistant",
            "parts": [{"kind": "line", "text": "SKILL.md"}, {"kind": "quote", "text": "Plan it."}]}}]),
        Value::Null,
    );
    let card = ConsentCard::build(&view, &env()).expect("card");
    assert!(
        card.facts.iter().all(|f| !f.contains('\u{2502}')),
        "{:?}",
        card.facts
    );
    assert!(
        card.facts[0].starts_with("Give assistant this skill"),
        "{:?}",
        card.facts
    );
    assert_eq!(
        card.ruled,
        vec![
            crate::inbox::consent_ruled::RuledPart {
                quote: false,
                text: "SKILL.md".into()
            },
            crate::inbox::consent_ruled::RuledPart {
                quote: true,
                text: "Plan it.".into()
            },
        ]
    );
    assert!(card.blocked.is_none());
    for parts in [json!([{"kind": "other", "text": "x"}]), json!([])] {
        let mut newer = view.clone();
        newer["facts"][0]["args"]["parts"] = parts;
        let card = ConsentCard::build(&newer, &env()).expect("card");
        assert!(card.ruled.is_empty());
        assert_eq!(
            card.blocked.as_deref(),
            Some(notchling_locale::consent::bots_unreadable())
        );
        assert_eq!(card.allow, Allow::Off);
    }
}

#[test]
fn an_agents_cut_text_holds_allow_until_show_all() {
    use crate::inbox::consent_ruled::{holds_allow, RuledPart, RULED_LINES};
    let long: String = (0..=RULED_LINES).map(|i| format!("line {i}\n")).collect();
    let cut = vec![RuledPart {
        quote: true,
        text: long,
    }];
    assert!(holds_allow(&cut, false));
    assert!(!holds_allow(&cut, true));
    let short = vec![RuledPart {
        quote: true,
        text: "Plan it.".into(),
    }];
    assert!(!holds_allow(&short, false));
}

#[test]
fn a_long_ruled_text_is_cut_by_lines_and_by_characters_until_show_all() {
    use crate::inbox::consent_ruled::{capped, RuledPart, RULED_CHARS, RULED_LINES};
    let many: String = (0..500).map(|i| format!("line {i}\n")).collect();
    let parts = vec![
        RuledPart {
            quote: false,
            text: "SKILL.md".into(),
        },
        RuledPart {
            quote: true,
            text: many,
        },
    ];
    let (shown, hidden) = capped(&parts, false);
    assert_eq!(shown[1].text.lines().count(), RULED_LINES);
    assert_eq!(hidden, 500 - RULED_LINES);
    let (all, hidden) = capped(&parts, true);
    assert_eq!((all[1].text.lines().count(), hidden), (500, 0));
    let wide = vec![RuledPart {
        quote: true,
        text: "x".repeat(200_000),
    }];
    let (shown, hidden) = capped(&wide, false);
    assert_eq!(hidden, 1);
    assert!(shown[0].text.chars().count() <= RULED_CHARS + 1);
}

#[test]
fn a_skill_card_with_parts_and_no_text_still_shows_its_heading() {
    let view = family(
        "bot_change",
        json!({"action": "skill", "apply": {"op": "bots.skill.install",
                "args": {"bot": "assistant", "staged": "ab"}}}),
        json!([{"line": "consent-bots-skill", "args": {"bot": "assistant",
            "parts": [{"kind": "quote", "text": "Plan it."}]}}]),
        Value::Null,
    );
    let card = ConsentCard::build(&view, &env()).expect("card");
    assert!(
        card.facts[0].starts_with("Give assistant this skill"),
        "{:?}",
        card.facts
    );
    assert_eq!(card.ruled.len(), 1);
}

#[test]
fn a_share_card_names_the_bot_the_entry_the_connector_and_the_days() {
    let view = family(
        "bot_change",
        json!({"action": "secret_share", "apply": {"op": "bots.secret.share",
                "args": {"request": "share-1"}}}),
        json!([{"line": "consent-bots-secret-share",
                "args": {"bot": "assistant", "text": "notion-read · notion · 30 d"}}]),
        Value::Null,
    );
    let card = ConsentCard::build(&view, &env()).expect("card");
    let shown = card
        .facts
        .iter()
        .find(|f| f.contains("notion-read"))
        .expect("the share line");
    assert!(shown.contains("assistant"));
    assert!(shown.contains("notion · 30 d"));
}

fn share_view(owner_only: bool) -> Value {
    family(
        "bot_change",
        json!({"action": "secret_share", "apply": {"op": "bots.secret.share",
                "args": {"request": "share-1", "ownerTurnsOnly": owner_only}}}),
        json!([{"line": "consent-bots-secret-share",
                "args": {"bot": "assistant", "text": "notion-read through notion"}}]),
        Value::Null,
    )
}

#[test]
fn a_share_card_offers_only_my_own_chats_and_allow_sends_it() {
    let view = share_view(false);
    let card = ConsentCard::build(&view, &env()).expect("card");
    assert_eq!(card.owner_only, Some(false));
    let apply = card.family_apply.as_ref().expect("apply");
    assert_eq!(apply.request("c1", &[], None)["ownerTurnsOnly"], false);
    let mut ticked = env();
    ticked
        .unticked
        .insert(crate::inbox::consent_family::OWNER_ONLY.to_string());
    let card = ConsentCard::build(&view, &ticked).expect("card");
    assert_eq!(card.owner_only, Some(true));
    let apply = card.family_apply.as_ref().expect("apply");
    let sent = apply.request("c1", &[], None);
    assert_eq!(sent["ownerTurnsOnly"], true);
    assert_eq!(sent["request"], "share-1");
    let asked = ConsentCard::build(&share_view(true), &env()).expect("card");
    assert_eq!(asked.owner_only, None);
}
