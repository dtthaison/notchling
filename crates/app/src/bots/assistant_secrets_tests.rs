use notchling_kit::Ink;
use serde_json::json;

use super::assistant::BotRow;
use super::assistant_secrets::{
    pending_line, revoke_request, rule_ink, rule_lines, secrets, secrets_request, who_uses,
    SecretRule,
};

fn bot() -> BotRow {
    BotRow {
        bot: "assistant".into(),
        organization: "personal".into(),
        ..BotRow::default()
    }
}

#[test]
fn the_list_reads_rules_pending_shares_and_owned_entries_without_values() {
    let v = json!({
        "organization": "personal",
        "rules": [
            {"entry": "notion-read", "connector": "notion", "until_ms": 1_800_000_000_000_i64,
             "last_use_ms": 1_700_000_000_000_i64, "uses_this_week": 3,
             "owner_turns_only": true, "tainted": false, "owner": {"kind": "personal"}},
            {"entry": "gmail-read", "connector": "gmail", "uses_this_week": 0,
             "owner_turns_only": false, "tainted": true},
            {"connector": "gmail"}
        ],
        "pending": [{"request": "share-1", "entry": "drive", "bot": "assistant",
                     "connector": "notion", "days": 30}],
        "owned": ["notion-assistant"]
    });
    let s = secrets(&v);
    assert_eq!(s.rules.len(), 2);
    assert_eq!(s.rules[0].entry, "notion-read");
    assert_eq!(s.rules[0].until, Some(1_800_000_000_000));
    assert!(s.rules[0].owner_only);
    assert!(s.rules[1].tainted);
    assert_eq!(s.owned, ["notion-assistant"]);
    assert_eq!(
        pending_line(&s.pending[0]),
        "drive through notion for 30 days"
    );
}

#[test]
fn a_rule_says_its_connector_end_uses_and_owner_only() {
    let rule = SecretRule {
        entry: "notion-read".into(),
        connector: "notion".into(),
        until: Some(5),
        uses_this_week: 1,
        owner_only: true,
        ..SecretRule::default()
    };
    let lines = rule_lines(&rule, 0, &|_| "Mar 10".to_owned());
    assert_eq!(
        lines,
        [
            "Through notion",
            "Until Mar 10",
            "1 use this week",
            "Only in your own chats"
        ]
    );
    let forever = SecretRule {
        until: None,
        uses_this_week: 4,
        ..SecretRule::default()
    };
    let lines = rule_lines(&forever, 0, &|_| String::new());
    assert_eq!(lines[1], "No end date");
    assert_eq!(lines[2], "4 uses this week");
    assert_eq!(rule_ink(&forever), Ink::Done);
    let tainted = SecretRule {
        tainted: true,
        ..SecretRule::default()
    };
    assert_eq!(rule_ink(&tainted), Ink::Expired);
}

#[test]
fn requests_name_the_bot_its_organization_and_the_entry() {
    let list = secrets_request(&bot());
    assert_eq!(list.op, "bots.secret.list");
    assert_eq!(
        list.args,
        json!({"bot": "assistant", "organization": "personal"})
    );
    let revoke = revoke_request(&bot(), "gmail-read");
    assert_eq!(revoke.op, "bots.secret.revoke");
    assert_eq!(revoke.args["entry"], "gmail-read");
}

#[test]
fn who_uses_names_each_bot_and_connector_and_the_owning_bot() {
    let v = json!({
        "entry": "notion-assistant",
        "owner": {"kind": "bot", "organization": "personal", "bot": "assistant"},
        "bots": [{"rule": "r1", "organization": "personal", "bot": "assistant",
                  "connector": "notion", "machines": [], "owner_turns_only": false,
                  "uses_this_week": 0, "tainted": false}]
    });
    let w = who_uses(&v);
    assert_eq!(w.owner_bot.as_deref(), Some("assistant"));
    assert_eq!(w.lines, ["assistant through notion"]);
    let none = who_uses(&json!({"entry": "x", "owner": {"kind": "personal"}, "bots": []}));
    assert_eq!(none.owner_bot, None);
    assert!(none.lines.is_empty());
}
