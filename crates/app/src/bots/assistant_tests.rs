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
fn add_skill_previews_through_its_own_read_and_installs_only_the_previewed_bytes() {
    let bot = personal(&listed()).bots[0].clone();
    let asked = skill_preview_request(&bot, "/x/plan");
    assert_eq!(asked.op, ops::BOTS_SKILL_PREVIEW);
    let reply = json!({"name": "plan", "sha256": "new", "base": "old", "replaces": true,
        "dropped": ["run.sh"], "warnings": ["missing heading: Red flags"],
        "parts": [{"kind": "line", "text": "This replaces"}, {"kind": "quote", "text": "-a\n+b"}]});
    let p = skill_preview("/x/plan", &reply).expect("preview");
    assert!(p.replaces);
    assert_eq!(p.dropped, vec!["run.sh"]);
    assert_eq!(p.warnings, vec!["missing heading: Red flags"]);
    assert_eq!(p.parts.len(), 2);
    assert!(!p.parts[0].quote && p.parts[1].quote);
    assert_eq!(
        skill_preview("/x/plan", &json!({"skill": {"name": "plan"}})),
        None
    );
    let sent = skill_confirm_request(&bot, &p);
    assert_eq!(sent.op, ops::BOTS_SKILL_INSTALL);
    assert_eq!(sent.args["sha256"], "new");
    assert_eq!(sent.args["base"], "old");
    assert_eq!(sent.args.get("preview"), None);
}

#[test]
fn a_long_preview_is_capped_until_show_all() {
    let long: Vec<String> = (0..20_000).map(|i| format!("Step {i}.")).collect();
    let p = SkillPreview {
        parts: vec![
            PreviewPart {
                quote: false,
                text: "File SKILL.md:".into(),
            },
            PreviewPart {
                quote: true,
                text: long.join("\n"),
            },
            PreviewPart {
                quote: false,
                text: "File references/x.md:".into(),
            },
            PreviewPart {
                quote: true,
                text: "more".into(),
            },
        ],
        ..SkillPreview::default()
    };
    let (shown, hidden) = preview_shown(&p, false);
    assert_eq!(hidden, 20_000 + 1 - PREVIEW_LINES);
    let lines: usize = shown
        .iter()
        .filter(|x| x.quote)
        .map(|x| x.text.lines().count())
        .sum();
    assert_eq!(lines, PREVIEW_LINES);
    let (all, hidden) = preview_shown(&p, true);
    assert_eq!(hidden, 0);
    assert_eq!(all[1].text.lines().count(), 20_000);
}

#[test]
fn a_picked_day_shows_no_steps_of_today_while_it_loads() {
    let today = vec!["today: ran".to_string()];
    assert_eq!(journal_steps(None, &today, true), None);
    assert_eq!(journal_steps(None, &today, false), Some(&today[..]));
    let other = vec!["then".to_string()];
    assert_eq!(journal_steps(Some(&other), &today, true), Some(&other[..]));
}

#[test]
fn the_media_shelf_reads_its_items_and_the_pin_request_flips_the_pin() {
    let shelf = media(
        &json!({"items": [{"id": "m1", "kind": "image", "name": "cat.png", "size": 2_500_000,
        "aiGenerated": true, "pinned": false, "private": true}], "usedBytes": 2_500_000, "maxBytes": 5_000_000_000_u64}),
    );
    assert_eq!(shelf.items.len(), 1);
    assert!(shelf.items[0].ai_generated && shelf.items[0].private);
    assert_eq!(size_words(shelf.used), "2.5 MB");
    assert_eq!(size_words(shelf.max), "5.0 GB");
    assert_eq!(size_words(12), "12 B");
    let bot = BotRow {
        bot: "assistant".into(),
        organization: "personal".into(),
        ..BotRow::default()
    };
    let pin = media_pin_request(&bot, &shelf.items[0]);
    assert_eq!(pin.op, ops::BOTS_MEDIA_PIN);
    assert_eq!(pin.args["pinned"], true);
    assert_eq!(media_remove_request(&bot, "m1").args["id"], "m1");
    assert_eq!(media(&json!({})), MediaShelf::default());
}

#[test]
fn a_turn_shows_a_tile_per_media_id_and_a_gone_one_by_its_id() {
    let rows = turns(
        &json!({"turns": [{"id": "t1", "text": "look", "state": "answered", "media": ["m1", "m9"]}]}),
    );
    assert_eq!(rows[0].media, vec!["m1".to_string(), "m9".to_string()]);
    let shelf = media(
        &json!({"items": [{"id": "m1", "kind": "image", "name": "cat.png", "size": 1500, "aiGenerated": true}]}),
    );
    assert_eq!(
        media_tiles(&rows[0], &shelf, "AI-generated"),
        vec![
            "cat.png · Picture · 1.5 KB · AI-generated".to_string(),
            "m9".to_string()
        ]
    );
}

#[test]
fn the_page_reads_thumbnails_for_media_in_turns_first_and_skips_ones_without() {
    let (_, page) = fetch(&|r| {
        Ok(match r.op {
            ops::BOTS_PERSONAL_LIST => listed(),
            ops::BOTS_TURNS => json!({"turns": [
                {"id": "t1", "media": ["m3"]},
                {"id": "t2", "media": ["m1", "m2"]},
            ]}),
            ops::BOTS_MEDIA_LIST => json!({"items": [
                {"id": "m1", "kind": "image", "thumbId": "m1"},
                {"id": "m2", "kind": "audio"},
                {"id": "m3", "kind": "image", "thumbId": "m3"},
                {"id": "m4", "kind": "image", "thumbId": "m4"},
            ]}),
            ops::BOTS_MEDIA_THUMB if r.args["id"] == "m4" => return Err("gone".into()),
            ops::BOTS_MEDIA_THUMB => {
                assert_eq!(r.args["size"], THUMB_SIZE);
                json!({"data": "AQID"})
            }
            _ => json!({}),
        })
    })
    .expect("fetch");
    let page = page.expect("page");
    assert!(page.media.items[0].thumb && !page.media.items[1].thumb);
    assert_eq!(
        thumb_ids(&page.turns, &page.media),
        vec!["m1".to_string(), "m3".to_string(), "m4".to_string()]
    );
    assert_eq!(page.thumbs.get("m1"), Some(&vec![1, 2, 3]));
    assert!(page.thumbs.contains_key("m3"));
    assert!(!page.thumbs.contains_key("m2") && !page.thumbs.contains_key("m4"));
}

#[test]
fn a_refresh_reuses_held_thumbnails_and_keeps_at_most_the_shown_ones() {
    let asked = std::cell::RefCell::new(Vec::<String>::new());
    let many: Vec<Value> = (0..40)
        .map(|n| json!({"id": format!("m{n}"), "kind": "image", "thumbId": format!("m{n}")}))
        .collect();
    let read = |r: &crate::acting::Request| {
        Ok(match r.op {
            ops::BOTS_PERSONAL_LIST => listed(),
            ops::BOTS_TURNS => json!({"turns": []}),
            ops::BOTS_MEDIA_LIST => json!({"items": many}),
            ops::BOTS_MEDIA_THUMB => {
                asked
                    .borrow_mut()
                    .push(r.args["id"].as_str().unwrap_or("").to_string());
                json!({"data": "AQID"})
            }
            _ => json!({}),
        })
    };
    let had: std::collections::BTreeMap<String, Vec<u8>> =
        [("m0".to_string(), vec![9]), ("gone".to_string(), vec![8])]
            .into_iter()
            .collect();
    let (_, page) = fetch_with(&read, &had).expect("fetch");
    let page = page.expect("page");
    assert_eq!(page.thumbs.len(), THUMBS_SHOWN);
    assert_eq!(page.thumbs.get("m0"), Some(&vec![9]));
    assert!(!page.thumbs.contains_key("gone"));
    assert_eq!(asked.borrow().len(), THUMBS_SHOWN - 1);
    assert!(!asked.borrow().contains(&"m0".to_string()));
}

#[test]
fn personal_pages_read_only_the_selected_bot_and_organization() {
    let list = json!({"bots": [
        {"bot": "assistant", "organization": "personal"},
        {"bot": "helper", "organization": "one"},
        {"bot": "helper", "organization": "two"}
    ]});
    let key = personal(&list).bots[2].key();
    let read = |r: &crate::acting::Request| {
        if r.op == ops::BOTS_PERSONAL_LIST {
            return Ok(list.clone());
        }
        assert_eq!(r.args["bot"], "helper");
        assert_eq!(r.args["organization"], "two");
        Ok(json!({}))
    };
    let (_, page) = fetch_selected(&read, &Default::default(), Some(&key)).expect("page");
    assert_eq!(page.expect("helper").bot.key(), key);
    let (_, gone) = fetch_selected(
        &|r| {
            assert_eq!(r.op, ops::BOTS_PERSONAL_LIST);
            Ok(listed())
        },
        &Default::default(),
        Some(&key),
    )
    .expect("gone");
    assert!(gone.is_none());
}

#[test]
fn a_pinned_bot_row_says_where_it_runs_and_why_it_fell_back() {
    assert_eq!(runs_on_line(&json!({})), None);
    assert_eq!(
        runs_on_line(&json!({"pinned": "m1", "node": "m1"})).as_deref(),
        Some("Runs on m1")
    );
    assert_eq!(
        runs_on_line(&json!({"pinned": "m1", "fallback": "offline"})).as_deref(),
        Some("m1 is offline: runs on this Mac")
    );
    assert_eq!(
        runs_on_line(&json!({"pinned": "m1", "fallback": "not_marked"})).as_deref(),
        Some("Can't run on m1: runs on this Mac")
    );
    let list = json!({"bots": [{"bot": "assistant", "organization": "personal",
        "place": {"pinned": "m1", "node": null, "fallback": "offline"}}]});
    assert_eq!(
        personal(&list).bots[0].runs_on.as_deref(),
        Some("m1 is offline: runs on this Mac")
    );
}

#[test]
fn a_pinned_bot_row_tells_what_happened_to_its_files() {
    assert_eq!(reach_line(&json!({})), None);
    let reach = json!({
        "fellBack": {"node": "m1", "reason": "unreachable", "atMs": 1},
        "failed": [{"name": "a", "sha256": "x", "reason": "refused", "node": "m1", "atMs": 1}],
        "dropped": [{"name": "b", "node": "m1", "atMs": 1}, {"name": "c", "node": "m1", "atMs": 1}],
        "owed": "m1"
    });
    assert_eq!(
        reach_line(&reach).as_deref(),
        Some(
            "m1 couldn't start the last run: it ran on this Mac · 1 file from m1 couldn't be saved \
             · 2 files from m1 were dropped after a day · Files from m1 are still on the way"
        )
    );
    let list = json!({"bots": [{"bot": "assistant", "organization": "personal",
        "place": {"pinned": "m1", "node": "m1"}, "reach": {"owed": "m1"}}]});
    assert_eq!(
        personal(&list).bots[0].runs_on.as_deref(),
        Some("Runs on m1 · Files from m1 are still on the way")
    );
}
