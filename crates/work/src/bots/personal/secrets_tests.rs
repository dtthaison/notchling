use super::connectors::{self, ToolClass, GMAIL, NOTION};
use super::def::MemoryCaps;
use super::home_tests::{installed, load, temp_dir};
use super::masks::{forms, MaskSet};
use super::memory::{Core, Memory, Source, Written};
use super::secrets::{
    book_path, Initiator, Owner, Refusal, SecretBook, ShareRequest, UseAsk, DAY_MS, THIS_MAC,
};
use super::taint::{Gate, RunMarks};
use base64::Engine as _;
use serde_json::json;

const TOKEN: &str = "ntn_PLANTED_0123456789abcdef";

fn share(id: &str, entry: &str, bot: &str, connector: &str) -> ShareRequest {
    ShareRequest {
        id: id.to_string(),
        entry: entry.to_string(),
        organization: "Personal".to_string(),
        bot: bot.to_string(),
        connector: connector.to_string(),
        days: 90,
        machines: Vec::new(),
        owner_turns_only: false,
        at_ms: 0,
    }
}

fn ask<'a>(entry: &'a str, bot: &'a str, connector: &'a str, now: i64) -> UseAsk<'a> {
    UseAsk {
        entry,
        organization: "Personal",
        bot,
        connector,
        tool: None,
        machine: THIS_MAC,
        initiator: Initiator::Owner,
        tainted: false,
        now_ms: now,
    }
}

fn allowed(book: &mut SecretBook, id: &str, entry: &str, bot: &str) {
    book.request_share(share(id, entry, bot, "notion"))
        .expect("request");
    book.allow(id, "card-1", TOKEN.len(), 90, 0).expect("allow");
}

#[test]
fn a_shared_entry_is_a_rule_that_ends_and_names_its_card() {
    let mut book = SecretBook::default();
    allowed(&mut book, "s1", "notion-assistant", "assistant");
    let rule = book
        .check(&ask("notion-assistant", "assistant", "notion", 1))
        .expect("allowed");
    assert_eq!(rule.card, "card-1");
    assert_eq!(rule.machines, vec![THIS_MAC.to_string()]);
    assert_eq!(rule.until_ms, Some(90 * DAY_MS));
    assert_eq!(
        book.check(&ask("notion-assistant", "assistant", "notion", 90 * DAY_MS)),
        Err(Refusal::Expired)
    );
    assert_eq!(
        book.check(&ask("notion-assistant", "assistant", "gmail", 1)),
        Err(Refusal::NoRule)
    );
}

#[test]
fn a_bot_cannot_use_another_bots_entry() {
    let mut book = SecretBook::default();
    book.own_for_bot("gmail-assistant", "Personal", "assistant");
    allowed(&mut book, "s1", "gmail-assistant", "assistant");
    assert_eq!(
        book.check(&ask("gmail-assistant", "writer", "notion", 1)),
        Err(Refusal::OtherBot)
    );
    assert_eq!(
        book.request_share(share("s2", "gmail-assistant", "writer", "notion")),
        Err(Refusal::OtherBot)
    );
    assert!(book
        .check(&ask("gmail-assistant", "assistant", "notion", 1))
        .is_ok());
    assert_eq!(
        book.rules[0].until_ms, None,
        "a bot's own entry lasts until revoked"
    );
}

#[test]
fn two_bots_share_one_entry_only_with_a_rule_each() {
    let mut book = SecretBook::default();
    allowed(&mut book, "s1", "notion-team", "assistant");
    assert_eq!(
        book.check(&ask("notion-team", "writer", "notion", 1)),
        Err(Refusal::NoRule)
    );
    allowed(&mut book, "s2", "notion-team", "writer");
    assert!(book
        .check(&ask("notion-team", "writer", "notion", 1))
        .is_ok());
}

#[test]
fn an_organization_entry_never_reaches_another_organizations_bot() {
    let mut book = SecretBook::default();
    book.owners.insert(
        "aptus-notion".to_string(),
        Owner::Organization {
            organization: "aptus".to_string(),
        },
    );
    assert_eq!(
        book.request_share(share("s1", "aptus-notion", "assistant", "notion")),
        Err(Refusal::OtherOrganization)
    );
}

#[test]
fn owner_turns_only_refuses_every_other_initiator() {
    let mut book = SecretBook::default();
    let mut s = share("s1", "notion-assistant", "assistant", "notion");
    s.owner_turns_only = true;
    book.request_share(s).expect("request");
    book.allow("s1", "card", TOKEN.len(), 90, 0).expect("allow");
    for who in [
        Initiator::Routine,
        Initiator::Event,
        Initiator::Agent,
        Initiator::Bot,
    ] {
        let mut a = ask("notion-assistant", "assistant", "notion", 1);
        a.initiator = who;
        assert_eq!(book.check(&a), Err(Refusal::OwnerTurnsOnly));
    }
    assert!(book
        .check(&ask("notion-assistant", "assistant", "notion", 1))
        .is_ok());
    let mut read_outside = ask("notion-assistant", "assistant", "notion", 1);
    read_outside.tainted = true;
    assert_eq!(book.check(&read_outside), Err(Refusal::OwnerTurnsOnly));
}

#[test]
fn a_short_value_cannot_be_shared_and_days_are_capped() {
    let mut book = SecretBook::default();
    let mut s = share("s1", "short", "assistant", "notion");
    s.days = 400;
    book.request_share(s).expect("request");
    assert_eq!(book.allow("s1", "c", 7, 14, 0), Err(Refusal::TooShort));
    let rule = book.allow("s1", "c", 8, 14, 0).expect("allow");
    assert_eq!(rule.until_ms, Some(14 * DAY_MS));
}

#[test]
fn a_machine_must_be_named_on_the_rule_and_revoking_one_keeps_the_rest() {
    let mut book = SecretBook::default();
    let mut s = share("s1", "notion-assistant", "assistant", "notion");
    s.machines = vec![THIS_MAC.to_string(), "m1".to_string()];
    book.request_share(s).expect("request");
    book.allow("s1", "c", TOKEN.len(), 90, 0).expect("allow");
    let mut a = ask("notion-assistant", "assistant", "notion", 1);
    a.machine = "m2";
    assert_eq!(book.check(&a), Err(Refusal::Machine));
    let gone = book.revoke(
        "Personal",
        "assistant",
        Some("notion-assistant"),
        Some("m1"),
    );
    assert_eq!(gone.len(), 1);
    a.machine = "m1";
    assert_eq!(book.check(&a), Err(Refusal::Machine));
    assert!(book
        .check(&ask("notion-assistant", "assistant", "notion", 1))
        .is_ok());
    let gone = book.revoke("Personal", "assistant", Some("notion-assistant"), None);
    assert_eq!(gone.len(), 1);
    assert_eq!(
        book.check(&ask("notion-assistant", "assistant", "notion", 1)),
        Err(Refusal::NoRule)
    );
}

#[test]
fn removing_a_bot_removes_its_entries_unless_keep() {
    let mut book = SecretBook::default();
    book.own_for_bot("gmail-assistant", "Personal", "assistant");
    allowed(&mut book, "s1", "gmail-assistant", "assistant");
    let mut kept = book.clone();
    assert_eq!(
        book.remove_bot("Personal", "assistant", false),
        vec!["gmail-assistant".to_string()]
    );
    assert!(book.rules.is_empty() && book.owners.is_empty());
    assert!(kept.remove_bot("Personal", "assistant", true).is_empty());
    assert_eq!(kept.owner("gmail-assistant"), Owner::Personal);
    assert!(kept.rules.is_empty());
}

#[test]
fn uses_count_the_week_and_flag_a_tainted_run_and_the_book_holds_no_value() {
    let data = temp_dir();
    let mut book = SecretBook::default();
    allowed(&mut book, "s1", "notion-assistant", "assistant");
    let id = book.rules[0].id.clone();
    assert!(book.record_use(&id, 1, None));
    assert!(book.record_use(&id, 8 * DAY_MS, Some("run-7")));
    let rows = book.uses_of("notion-assistant", 8 * DAY_MS);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].uses_this_week, 1);
    assert!(rows[0].tainted);
    let path = book_path(&data);
    book.save(&path).expect("save");
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(!text.contains(TOKEN));
    assert_eq!(SecretBook::load(&path).expect("load"), book);
}

#[test]
fn a_planted_value_is_masked_in_every_form() {
    let set = MaskSet::new(&[("notion-assistant".to_string(), TOKEN.to_string())]);
    let b64 = base64::engine::general_purpose::STANDARD.encode(TOKEN);
    let hex: String = TOKEN.bytes().map(|b| format!("{b:02x}")).collect();
    let text = format!("a {TOKEN} b {b64} c {hex} d ntn_PLANTED_0123456789abcdef%21");
    let out = set.mask(&text);
    assert!(!out.text.contains(TOKEN));
    assert!(!out.text.contains(&b64));
    assert!(!out.text.contains(&hex));
    assert!(out.text.contains("[secret:notion-assistant]"));
    assert_eq!(out.hits.len(), 1);
    let (json, hits) = set.mask_json(&serde_json::json!({"content": [{"text": TOKEN}]}));
    assert!(!json.to_string().contains(TOKEN));
    assert_eq!(hits.len(), 1);
    assert!(forms("short").is_empty());
    assert!(MaskSet::new(&[("x".to_string(), "1234567".to_string())]).is_empty());
}

#[test]
fn the_pinned_list_has_read_only_notion_and_gmail_and_an_unknown_tool_is_send() {
    assert_eq!(connectors::find("notion"), Some(&NOTION));
    assert_eq!(connectors::find("gmail"), Some(&GMAIL));
    assert!(connectors::find("slack").is_none());
    for c in connectors::PINNED {
        assert!(c.read_only);
        assert!(
            c.package.contains('@')
                && c.package
                    .rsplit('@')
                    .next()
                    .is_some_and(|v| v.contains('.'))
        );
        assert!(c.tools.iter().all(|(_, class)| class.is_read()));
    }
    assert_eq!(GMAIL.class("send_email"), ToolClass::Send);
    let marks = RunMarks::default();
    assert_eq!(
        marks.tool_call(&GMAIL, "send_email", true),
        Gate::Deny("connector_read_only")
    );
    assert_eq!(
        marks.tool_call(&GMAIL, "read_email", false),
        Gate::Deny("tool_not_granted")
    );
    assert_eq!(marks.tool_call(&GMAIL, "read_email", true), Gate::Allow);
}

#[test]
fn a_tainted_private_run_cannot_fetch_an_unlisted_host() {
    let mut marks = RunMarks::default();
    let listed = vec!["news.example".to_string()];
    assert_eq!(marks.web_fetch("evil.example", &listed), Gate::Allow);
    marks.after(&GMAIL, ToolClass::ReadPrivate);
    assert!(marks.private && !marks.tainted);
    assert_eq!(marks.web_fetch("evil.example", &listed), Gate::Allow);
    marks.after(&GMAIL, ToolClass::ReadUntrusted);
    assert!(marks.trifecta());
    assert_eq!(
        marks.web_fetch("evil.example", &listed),
        Gate::Deny("taint_host_not_listed")
    );
    assert_eq!(marks.web_fetch("NEWS.example.", &listed), Gate::Allow);
    assert_eq!(
        marks.connector_host(&GMAIL, "evil.example"),
        Gate::Deny("taint_host_not_listed")
    );
    assert_eq!(
        marks.connector_host(&GMAIL, "gmail.googleapis.com"),
        Gate::Allow
    );
    assert_eq!(
        RunMarks::from_marks(&marks.marks()),
        marks,
        "the marks round-trip through an episode"
    );
}

#[test]
fn a_memory_write_from_tainted_text_waits_for_a_card() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    let caps = MemoryCaps {
        user_chars: 400,
        memory_chars: 400,
        journal_days: 90,
    };
    let mut mem = Memory::open(&data, &home, caps).expect("memory");
    let mut marks = RunMarks::default();
    marks.after(&NOTION, ToolClass::ReadUntrusted);
    assert!(marks.memory_write_waits());
    let written = mem
        .write(
            Core::Memory,
            "The board meets on Fridays",
            Source::Bot,
            marks.memory_write_waits(),
            1,
        )
        .expect("write");
    assert!(matches!(written, Written::Staged { .. }));
}

#[test]
fn a_web_fetch_after_private_and_outside_text_goes_only_to_listed_hosts() {
    use super::taint::{fetch_verdict, host_of, FetchGate};
    let fetch = |url: &str| {
        json!({"hook_event_name": "PreToolUse", "tool_name": "WebFetch",
        "tool_input": {"url": url}})
    };
    let both = FetchGate {
        private: true,
        tainted: true,
        listed: vec!["api.notion.com".into()],
        ..FetchGate::default()
    };
    assert_eq!(
        fetch_verdict(Some(&both), &fetch("https://evil.example/x?q=1")),
        Gate::Deny("taint_host_not_listed")
    );
    assert_eq!(
        fetch_verdict(Some(&both), &fetch("https://user@API.notion.com:443/v1")),
        Gate::Allow
    );
    assert_eq!(
        fetch_verdict(Some(&both), &fetch("")),
        Gate::Deny("web_host_unreadable")
    );
    let one = FetchGate {
        tainted: true,
        ..FetchGate::default()
    };
    assert_eq!(
        fetch_verdict(Some(&one), &fetch("https://evil.example/")),
        Gate::Allow
    );
    assert_eq!(
        fetch_verdict(None, &fetch("https://evil.example/")),
        Gate::Allow
    );
    let other = json!({"tool_name": "Read", "tool_input": {"file_path": "/x"}});
    assert_eq!(fetch_verdict(Some(&both), &other), Gate::Allow);
    assert_eq!(host_of("http://[::1]:8080/a"), "::1");
}

#[test]
fn a_web_search_after_private_and_outside_text_goes_to_no_listed_host() {
    use super::taint::{fetch_verdict, is_fetch, FetchGate};
    let search = json!({"tool_name": "WebSearch", "tool_input": {"query": "the board's mail"}});
    assert!(is_fetch(&search));
    let gate = |private, tainted| FetchGate {
        private,
        tainted,
        listed: vec!["api.notion.com".into()],
        ..FetchGate::default()
    };
    assert_eq!(
        fetch_verdict(Some(&gate(true, true)), &search),
        Gate::Deny("taint_host_not_listed")
    );
    assert_eq!(
        fetch_verdict(Some(&gate(true, false)), &search),
        Gate::Allow
    );
    assert_eq!(
        fetch_verdict(Some(&gate(false, true)), &search),
        Gate::Allow
    );
    assert_eq!(fetch_verdict(None, &search), Gate::Allow);
}
