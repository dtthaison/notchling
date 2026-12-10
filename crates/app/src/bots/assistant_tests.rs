use super::assistant::*;
use notchling_local_api::ops;
use serde_json::{json, Value};

fn listed() -> Value {
    json!({
        "bots": [{"bot": "assistant", "organization": "personal", "name": "Mai", "role": "Personal assistant",
            "colour": "teal", "paused": true, "soulVersion": 3}],
        "broken": [{"bot": "old", "organization": "personal", "reason": "bot_home_missing"}],
        "sweepErrors": ["/x: denied"],
        "reconcileError": "io"
    })
}

#[test]
fn the_list_reads_bots_broken_rows_and_problems() {
    let p = personal(&listed());
    let a = assistant(&p).expect("assistant");
    assert_eq!(a.name, "Mai");
    assert!(a.paused);
    assert_eq!(a.soul_version, 3);
    assert_eq!(p.broken[0].reason, "bot_home_missing");
    assert_eq!(p.problems, vec!["/x: denied", "io"]);
    assert!(assistant(&personal(&json!({}))).is_none());
}

#[test]
fn every_request_names_the_bot_and_its_organization() {
    let p = personal(&listed());
    let a = assistant(&p).expect("assistant");
    assert_eq!(pause_request(a).op, ops::BOTS_PERSONAL_RESUME);
    let say = say_request(a, "hi");
    assert_eq!(say.op, ops::BOTS_SAY);
    assert_eq!(
        say.args,
        json!({"bot": "assistant", "organization": "personal", "text": "hi"})
    );
    assert_eq!(soul_revert_request(a, 2).args["to"], 2);
    assert_eq!(approve_request(a, "e1").op, ops::BOTS_MEMORY_APPLY);
    assert_eq!(forget_request(a, "e1").args["forget"], "e1");
    assert_eq!(drop_request(a, "e1").args["drop"], "e1");
    assert_eq!(undo_request(a, "c1").args["change"], "c1");
    assert_eq!(clear_foreign_request(a).args["clearForeign"], true);
    assert_eq!(
        remove_broken_request(&p.broken[0]).op,
        ops::BOTS_PERSONAL_REMOVE
    );
    let skill = SkillRow {
        name: "brief".into(),
        enabled: true,
        ..SkillRow::default()
    };
    let toggle = skill_toggle_request(a, &skill);
    assert_eq!(toggle.op, ops::BOTS_SKILL_REMOVE);
    assert_eq!(toggle.args["enabled"], false);
    assert_eq!(
        journal_request(a, Some("2026-12-09")).args["day"],
        "2026-12-09"
    );
    assert!(journal_request(a, None).args.get("day").is_none());
    assert_eq!(install_request(false).op, ops::BOTS_PERSONAL_INSTALL);
}

#[test]
fn the_page_parts_parse_and_memory_fill_turns_amber() {
    let t = turns(
        &json!({"turns": [{"id": "t1", "text": "hi", "state": "answered", "reply": "Hello",
        "started": 5, "initiator": "agent"}]}),
    );
    assert!(t[0].by_agent);
    let m = memory(&json!({
        "entries": [{"id": "e1", "core": "user", "text": "x".repeat(1_100), "from": "owner"}],
        "staged": [{"id": "e2", "core": "memory", "text": "likes tea", "from": "bot"}],
        "foreign": ["planted"]
    }));
    assert_eq!(m.staged[0].id, "e2");
    assert!(fill(&m, "user", 1_375) >= MEMORY_AMBER);
    assert_eq!(fill(&m, "memory", 2_200), 0.0);
    let s =
        skills(&json!({"skills": [{"name": "brief", "enabled": false, "originChanged": true}]}));
    assert!(!s[0].enabled && s[0].origin_changed);
    let j = journal(
        &json!({"steps": [{"step": "started", "label": ""}, {"step": "failed", "label": "brain_exited"}]}),
    );
    assert_eq!(j, vec!["started", "failed: brain_exited"]);
    let v = soul_versions(&json!({"versions": [{"version": 2, "by": "owner", "at": 9}]}));
    assert_eq!(v[0].version, 2);
}

#[test]
fn fetch_reads_the_page_only_when_the_assistant_is_installed() {
    let none = fetch(&|_| Ok(json!({"bots": []}))).expect("fetch");
    assert!(none.1.is_none());
    let (_, page) = fetch(&|r| {
        Ok(match r.op {
            ops::BOTS_PERSONAL_LIST => listed(),
            ops::BOTS_SOUL_GET => json!({"text": "---\nname: Mai\n---\nHi"}),
            ops::BOTS_TURNS => json!({"turns": [{"id": "t1"}]}),
            _ => json!({}),
        })
    })
    .expect("fetch");
    let page = page.expect("page");
    assert_eq!(page.turns.len(), 1);
    assert!(page.soul_text.ends_with("Hi"));
    assert!(page.skills.is_empty());
}

#[test]
fn a_failed_read_is_an_error_not_an_empty_page() {
    let got = fetch(&|r| {
        Ok(match r.op {
            ops::BOTS_PERSONAL_LIST => listed(),
            ops::BOTS_SKILLS => return Err("daemon gone".into()),
            _ => json!({}),
        })
    });
    let e = got.map(|_| ()).expect_err("a failed read");
    assert!(
        e.contains(ops::BOTS_SKILLS) && e.contains("daemon gone"),
        "{e}"
    );
}

#[test]
fn a_late_journal_reply_is_dropped_and_today_follows_the_date() {
    let mut pick = JournalPick::default();
    let (poll, day) = pick.ask();
    assert_eq!(day, None);
    pick.pick("2026-12-01".into());
    let (picked, day) = pick.ask();
    assert_eq!(day.as_deref(), Some("2026-12-01"));
    assert_eq!(pick.answer(poll, Some("2026-12-09".into())), None);
    assert_eq!(
        pick.answer(picked, Some("2026-12-01".into())),
        Some(Some("2026-12-01".into()))
    );
    let mut pick = JournalPick::default();
    let (first, _) = pick.ask();
    assert_eq!(
        pick.answer(first, Some("2026-12-09".into())),
        Some(Some("2026-12-09".into()))
    );
    pick.pick("2026-12-09".into());
    let (next, day) = pick.ask();
    assert_eq!(day, None, "picking today keeps following the date");
    assert_eq!(
        pick.answer(next, Some("2026-12-10".into())),
        Some(Some("2026-12-10".into()))
    );
}

#[test]
fn add_skill_previews_first_and_installs_only_the_previewed_bytes() {
    let bot = personal(&listed()).bots[0].clone();
    let asked = skill_preview_request(&bot, "/x/plan");
    assert_eq!(asked.op, ops::BOTS_SKILL_INSTALL);
    assert_eq!(asked.args["preview"], true);
    let reply = json!({"preview": true, "name": "plan", "sha256": "new", "base": "old", "replaces": true,
        "dropped": ["run.sh"], "warnings": ["missing heading: Red flags"], "text": "This replaces"});
    let p = skill_preview("/x/plan", &reply).expect("preview");
    assert!(p.replaces);
    assert_eq!(p.dropped, vec!["run.sh"]);
    assert_eq!(p.warnings, vec!["missing heading: Red flags"]);
    assert_eq!(skill_preview("/x/plan", &json!({"skill": {}})), None);
    let sent = skill_confirm_request(&bot, &p);
    assert_eq!(sent.args["sha256"], "new");
    assert_eq!(sent.args["base"], "old");
    assert_eq!(sent.args["from"], "/x/plan");
    assert_eq!(sent.args.get("preview"), None);
}
