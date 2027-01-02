use notchling_locale as t;
use serde_json::json;

use super::model::*;
use super::renders;

#[test]
fn rows_follow_the_seven_layers_with_titles_and_dots() {
    let model = renders::model();
    let card = model.card().cloned().unwrap_or_else(|| panic!("no card"));
    let rows = rows(&card);
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0].id, "L1-shape");
    assert_eq!(rows[0].title, "Codebase Shape");
    let lint = rows[1].items.iter().find(|i| i.id == "lint").cloned();
    let lint = lint.unwrap_or_else(|| panic!("no lint"));
    assert_eq!(lint.dot, Dot::Good);
    assert_eq!(lint.title, "Lint");
    assert_eq!(lint.note.as_deref(), Some("3 of 3 packages"));
    assert!(lint.evidence[0].starts_with(".github/workflows/ci.yml:6  - run: cargo clippy"));
    let formal = &rows[3].items[0];
    assert_eq!(formal.dot, Dot::Muted);
    assert_eq!(formal.note.as_deref(), Some("Could add"));
}

#[test]
fn every_catalogue_item_has_a_title() {
    for def in notchling_engine::checks::catalogue::CATALOGUE {
        assert!(item_title(def.id).is_some(), "{}", def.id);
    }
}

#[test]
fn a_missing_core_item_is_a_red_dot() {
    let card: notchling_engine::checks::model::Scorecard =
        serde_json::from_str(include_str!("fixtures/scorecard-empty.json")).expect("fixture");
    let rows = rows(&card);
    assert_eq!(rows[0].dot, Dot::Missing);
    assert_eq!(rows[0].items[1].dot, Dot::Missing);
    assert_eq!(rows[1].items[0].note.as_deref(), Some("Doesn't apply"));
    assert_eq!(stacks(&card), "No known stack found");
}

#[test]
fn an_unknown_language_names_the_files_seen() {
    let mut card: notchling_engine::checks::model::Scorecard =
        serde_json::from_str(include_str!("fixtures/scorecard-empty.json")).expect("fixture");
    card.seen = vec![notchling_engine::checks::model::FileKind {
        kind: ".zig".to_string(),
        files: 12,
    }];
    let line = stacks(&card);
    assert!(line.contains(".zig 12"), "{line}");
    assert!(line.contains(".notchling/checks.json"), "{line}");
}

#[test]
fn a_rescan_replaces_the_kept_card_and_keeps_the_choice() {
    let mut model = renders::model();
    let project = model.begin_scan();
    assert_eq!(project.as_deref(), Some("/Users/me/src/app"));
    assert!(model.begin_scan().is_none());
    let mut card = serde_json::to_value(model.card().cloned()).unwrap_or_default();
    card["summary"]["good"] = json!(7);
    model.scanned(Ok(json!({"scorecard": card})));
    assert!(!model.scanning);
    assert_eq!(model.cards.len(), 1);
    assert_eq!(model.card().map(|c| c.summary.good), Some(7));
    assert_eq!(
        summary(model.card().unwrap_or_else(|| panic!("card")))
            .split(' ')
            .next(),
        Some("7")
    );
}

#[test]
fn a_failed_scan_says_why_and_an_empty_reply_chooses_nothing() {
    let mut model = renders::model();
    model.begin_scan();
    model.scanned(Err("gone".to_owned()));
    assert_eq!(model.load, Load::Failed("gone".to_owned()));
    let mut empty = ChecksModel::default();
    empty.set_cards(&json!({"scorecards": []}));
    assert_eq!(empty.load, Load::Ready);
    assert!(empty.chosen.is_none());
    assert!(empty.begin_scan().is_none());
}

#[test]
fn the_gate_card_names_each_tool_and_its_mode_from_the_status_rows() {
    let tools = json!({"claude": "blocking", "codex": "none", "antigravity": "after_turn",
        "notchling": "blocking"});
    assert_eq!(
        ChecksModel::gate_tool_lines(&tools),
        vec![
            t::settings::checks_gate_tool_holds("Claude Code"),
            t::settings::checks_gate_tool_holds("Notchling Agent"),
            t::settings::checks_gate_tool_off("Codex"),
            t::settings::checks_gate_tool_after("Antigravity"),
        ]
    );
    assert_eq!(
        t::settings::checks_gate_tool_after("Codex"),
        "Codex: feedback after the turn"
    );
    assert!(ChecksModel::gate_tool_lines(&json!({})).is_empty());
    let mut model = renders::model();
    model.set_gate(&json!({
        "tools": {"claude": "blocking", "codex": "after_turn"},
        "projects": [{"project": "/a", "on": true, "tools": {"codex": "none"}}],
    }));
    assert_eq!(
        model.gate_tools("/a"),
        vec![t::settings::checks_gate_tool_off("Codex")]
    );
    assert_eq!(
        model.gate_tools("/other"),
        vec![
            t::settings::checks_gate_tool_holds("Claude Code"),
            t::settings::checks_gate_tool_after("Codex"),
        ]
    );
}

#[test]
fn the_gate_is_off_until_turned_on_and_one_flip_at_a_time() {
    let mut model = renders::model();
    let project = model.chosen.clone().unwrap_or_default();
    model.set_gate(&json!({"projects": [], "slot": false}));
    assert!(!model.gate_is_on(&project));
    assert!(!model.needs_slot());
    assert_eq!(model.begin_gate(), Some((project.clone(), true)));
    assert!(model.begin_gate().is_none());
    model.gated(Ok(
        json!({"project": {"project": project, "on": true}, "slot": false}),
    ));
    assert!(model.gate_is_on(&project));
    assert!(model.needs_slot());
    assert_eq!(model.begin_gate(), Some((project.clone(), false)));
    model.gated(Ok(json!({"project": {"project": project, "on": false}})));
    assert!(!model.gate_is_on(&project));
    assert!(!model.needs_slot());
}

#[test]
fn warm_start_is_off_until_turned_on_and_its_rate_shows_once_given() {
    let mut model = renders::model();
    let project = model.chosen.clone().unwrap_or_default();
    model.set_gate(&json!({"projects": [{"project": project, "on": true}]}));
    assert!(!model.warm_is_on(&project));
    assert_eq!(model.warm_rate_note(&project), None);
    assert_eq!(model.begin_warm(), Some((project.clone(), true)));
    assert!(model.begin_warm().is_none());
    assert!(model.begin_gate().is_none());
    model.gated(Ok(json!({"project": {"project": project, "on": true,
        "warmStart": true, "warm": {"ready": 4, "hitRate": 80}}})));
    assert!(model.warm_is_on(&project));
    assert_eq!(
        model.warm_rate_note(&project),
        Some(t::settings::checks_gate_warm_rate(80u32))
    );
    assert_eq!(model.begin_warm(), Some((project.clone(), false)));
    model.gated(Ok(
        json!({"project": {"project": project, "on": true, "warmStart": false}}),
    ));
    assert!(!model.warm_is_on(&project));
    assert_eq!(model.warm_rate_note(&project), None);
}

#[test]
fn the_gate_card_says_why_a_gate_has_no_hook() {
    let mut model = ChecksModel::default();
    model.set_gate(&json!({"slot": false, "projects": [
        {"project": "/kept", "on": false, "why": "hook_missing", "note": "Still off"},
        {"project": "/on", "on": true},
        {"project": "/off", "on": false}]}));
    assert_eq!(model.gate_hook_note("/kept"), Some("Still off"));
    let needs = t::settings::checks_gate_needs_hook();
    assert_eq!(model.gate_hook_note("/on"), Some(needs));
    assert_eq!(model.gate_hook_note("/off"), None);
    model.gated(Ok(
        json!({"slot": true, "project": {"project": "/kept", "on": true}}),
    ));
    assert_eq!(model.gate_hook_note("/kept"), None);
}

#[test]
fn off_unix_the_gate_card_says_it_works_on_macos_and_linux_only() {
    assert_eq!(ChecksModel::gate_platform_note(true), None);
    assert_eq!(
        ChecksModel::gate_platform_note(false),
        Some(t::settings::checks_gate_unix_only())
    );
}

#[test]
fn the_gate_intro_names_the_projects_own_retries() {
    let mut model = renders::model();
    model.chosen = Some("/a".into());
    assert_eq!(
        model.gate_intro(),
        t::settings::checks_gate_intro(notchling_engine::checks::gate_limits::MAX_RETRIES)
    );
    model.set_gate(&json!({"projects": [{"project": "/a", "on": true, "maxRetries": 5}]}));
    assert_eq!(model.gate_intro(), t::settings::checks_gate_intro(5u32));
    assert!(model.gate_intro().contains('5'));
}

#[test]
fn gate_status_lists_projects_and_a_failed_flip_frees_the_button() {
    let mut model = renders::model();
    model.set_gate(&json!({
        "projects": [{"project": "/a", "on": true}, {"project": "/b", "on": false}],
        "slot": true,
    }));
    assert!(model.gate_is_on("/a"));
    assert!(!model.gate_is_on("/b"));
    assert!(!model.needs_slot());
    assert!(model.begin_gate().is_some());
    model.gated(Err("no".into()));
    assert!(!model.gate_busy);
    assert_eq!(model.load, Load::Failed("no".into()));
}

#[test]
fn mistakes_list_per_project_with_count_and_state() {
    let model = renders::model();
    let rows = model.mistakes_of("/Users/me/src/app");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].fingerprint, "clippy:needless_borrow");
    assert_eq!(rows[0].dot, Dot::Partial);
    assert!(rows[0]
        .line
        .contains(t::settings::checks_mistakes_proposed()));
    assert!(rows[0].line.contains('5'));
    assert_eq!(rows[1].dot, Dot::Muted);
    assert!(model.mistakes_of("/elsewhere").is_empty());
    let mut empty = ChecksModel::default();
    empty.set_mistakes(&json!({"mistakes": [{"fingerprint": "x"}]}));
    assert!(empty.mistakes.is_empty());
}

#[test]
fn eval_rows_show_the_last_verdict_arms_and_tokens() {
    let reply = json!({
        "evals": [
            {"id": "no-comments", "eval": {"subject": ".claude/rules/no-comments.md"}},
            {"id": "broken", "error": "task is required"},
            {"id": "fresh", "eval": {"subject": "CLAUDE.md"}}
        ],
        "runs": [
            {"eval": "no-comments", "state": "done", "verdict": "keep", "checked": true,
             "results": {"with": {"pass": 5, "trials": 5}, "without": {"pass": 2, "trials": 5}},
             "cost": {"tokens": 1200}},
            {"eval": "no-comments", "state": "done", "verdict": "drop"}
        ]
    });
    let rows = eval_rows(&reply);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].dot, Dot::Good);
    assert!(rows[0].line.starts_with(t::settings::checks_evals_keep()));
    assert!(rows[0]
        .line
        .contains(&t::settings::checks_evals_arms("5/5", "2/5")));
    assert!(rows[0]
        .line
        .contains(&t::settings::checks_evals_tokens(1200u64)));
    assert!(rows[0].runnable);
    assert_eq!(rows[1].dot, Dot::Missing);
    assert!(!rows[1].runnable);
    assert_eq!(rows[1].line, t::settings::checks_evals_bad());
    assert!(!rows[1].line.contains("task is required"));
    assert_eq!(rows[2].line, "");
    let running = json!({"evals": [{"id": "x", "eval": {"subject": "a"}}],
        "runs": [{"eval": "x", "state": "running"}]});
    let rows = eval_rows(&running);
    assert!(!rows[0].runnable);
    assert_eq!(rows[0].line, t::settings::checks_evals_running());
    let judged = json!({"eval": "x", "state": "done", "verdict": "unclear", "checked": false, "judged": true});
    assert!(eval_line(&judged)
        .0
        .contains(t::settings::checks_evals_judged()));
    let harmful = json!({"eval": "x", "state": "done", "verdict": "harmful", "checked": true});
    let (line, dot) = eval_line(&harmful);
    assert!(line.starts_with(t::settings::checks_evals_harmful()));
    assert_eq!(dot, Dot::Missing);
    let drop = json!({"eval": "x", "state": "done", "verdict": "drop", "checked": true});
    assert_eq!(eval_line(&drop).1, Dot::Muted);
}

#[test]
fn evals_belong_to_the_project_they_were_loaded_for() {
    let mut model = ChecksModel::default();
    model.set_evals(
        "/a",
        Ok(json!({"evals": [{"id": "x", "eval": {"subject": "a"}}]})),
    );
    assert_eq!(model.evals_of("/a").len(), 1);
    assert!(model.evals_of("/b").is_empty());
    model.set_evals("/b", Err("down".to_string()));
    assert!(model.evals_of("/a").is_empty());
    assert!(model.begin_eval());
    assert!(!model.begin_eval());
    model.eval_started(Err("no pool".to_string()));
    assert_eq!(model.eval_error.as_deref(), Some("no pool"));
    assert!(model.begin_eval());
}

#[test]
fn eval_start_failures_show_words_from_the_locale() {
    assert_eq!(
        eval_failure("x", Some(&json!({"reason": "busy"}))),
        t::settings::checks_evals_busy()
    );
    assert_eq!(
        eval_failure("x", Some(&json!({"reason": "not_approved", "set": "fast"}))),
        t::settings::checks_evals_not_approved("fast")
    );
    assert_eq!(
        eval_failure("x", None),
        t::settings::checks_evals_not_started("x")
    );
}

#[test]
fn a_waiting_upgrade_shows_as_waiting_and_cannot_be_started_again() {
    let rows = upgrade_rows(&json!({
        "jobs": [
            {"id": "rust.rustfmt", "item": "format", "size": "S"},
            {"id": "rust.cargo-deny", "item": "dependency-policy", "size": "S"}
        ],
        "runs": [{"job": "rust.rustfmt", "item": "format", "state": "failed", "error": "old"}],
        "waiting": [
            {"job": "rust.rustfmt", "item": "format", "state": "waiting", "waitsFor": "sessions"},
            {"job": "rust.insta-golden", "item": "golden", "state": "waiting"}
        ]
    }));
    let seen: Vec<_> = rows
        .iter()
        .map(|r| (r.job.as_str(), r.state, r.startable, r.waiting))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("rust.rustfmt", Some("Waiting"), false, true),
            ("rust.cargo-deny", None, true, false),
            ("rust.insta-golden", Some("Waiting"), false, true),
        ]
    );
    assert_eq!(rows[0].error.as_deref(), Some(t::chat::acting_off()));
    assert_eq!(rows[2].error, None);
    assert_eq!(rows[2].line, t::settings::checks_item_golden());
}

#[test]
fn upgrade_rows_merge_fitting_jobs_with_their_runs() {
    let reply = json!({
        "jobs": [
            {"id": "rust.cargo-deny", "item": "dependency-policy", "size": "S"},
            {"id": "rust.rustfmt", "item": "format", "size": "S"}
        ],
        "runs": [
            {"job": "rust.cargo-deny", "item": "dependency-policy", "state": "running"},
            {"job": "rust.insta-golden", "item": "golden", "state": "filled"}
        ]
    });
    let rows = upgrade_rows(&reply);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].job, "rust.cargo-deny");
    assert_eq!(
        rows[0].line,
        t::settings::checks_upgrades_line(t::settings::checks_item_dependency_policy(), "S")
    );
    assert_eq!(rows[0].state, Some(t::settings::checks_upgrades_running()));
    assert!(!rows[0].startable);
    assert!(rows[1].startable);
    assert_eq!(rows[1].state, None);
    assert_eq!(rows[2].job, "rust.insta-golden");
    assert_eq!(rows[2].line, t::settings::checks_item_golden());
    assert_eq!(rows[2].state, Some(t::settings::checks_upgrades_filled()));
    assert!(!rows[2].startable);
    assert!(rows[2].pullable);
    assert!(!rows[0].pullable && !rows[1].pullable);
    assert_eq!(rows[2].pull, None);
    let opened = upgrade_rows(&json!({
        "runs": [{"job": "rust.insta-golden", "item": "golden", "state": "filled", "builder": {"pull": 12}}]
    }));
    assert!(!opened[0].pullable);
    assert!(opened[0].declinable, "its pull request may be closed");
    assert!(rows.iter().all(|row| !row.declinable));
    assert_eq!(
        opened[0].pull,
        Some(t::settings::checks_upgrades_pull("12"))
    );
    let put_off = json!({"job": "rust.insta-golden", "state": "declined", "builder": {"pull": 12}});
    let stays = Some(t::settings::checks_upgrades_pull_stays("12"));
    let fits = json!([{"id": "rust.insta-golden", "item": "golden", "size": "S"}]);
    for jobs in [fits, json!([])] {
        let rows = upgrade_rows(&json!({"jobs": jobs, "runs": [put_off]}));
        assert_eq!(rows[0].pull, stays, "Not Now closes nothing on GitHub");
    }
    let again = |state: &str| {
        let reply = json!({
            "jobs": [{"id": "rust.cargo-deny", "item": "dependency-policy", "size": "S"}],
            "runs": [{"job": "rust.cargo-deny", "state": state, "error": "why"}]
        });
        upgrade_rows(&reply)[0].clone()
    };
    assert!(!again("filled").startable);
    assert!(again("asked").startable);
    assert!(!again("asked").waiting);
    let carded = upgrade_rows(&json!({
        "jobs": [{"id": "rust.cargo-deny", "item": "dependency-policy", "size": "S"}],
        "runs": [{"job": "rust.cargo-deny", "state": "asked", "card": "checks-upgrade:1"}]
    }))[0]
        .clone();
    assert!(!carded.startable);
    assert!(carded.waiting);
    let mut polled = ChecksModel {
        upgrades: vec![again("asked")],
        ..Default::default()
    };
    assert!(!polled.upgrades_moving());
    polled.upgrades = vec![carded, again("failed")];
    assert!(polled.upgrades_moving());
    polled.upgrades = vec![again("running")];
    assert!(polled.upgrades_moving());
    assert!(!again("landed").startable);
    assert!(again("failed").startable);
    assert!(again("unfilled").startable);
    assert_eq!(again("failed").error.as_deref(), Some("why"));
    let mut model = ChecksModel::default();
    model.set_upgrades("/p", &reply);
    assert_eq!(model.upgrades_for.as_deref(), Some("/p"));
    assert_eq!(model.upgrades.len(), 3);
}
