use crate::bots_ops::tests::{reason, rig, rig_over, run_apply, Rig};
use crate::bots_ports::ProjectStop;
use crate::consent_testkit::{agent_caller, item_for};
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::BOT_CHANGE;
use notchling_local_api::{ops, ErrorCode};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::{BotStore, Level};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};

fn mapped(r: &Rig, project: &str) {
    r.store
        .set_project_repo(&ProjectRepo {
            project: project.to_string(),
            repo: format!("owner/{project}"),
            root: format!("/work/{project}"),
            trusted: Vec::new(),
        })
        .unwrap();
}

fn working_in(r: &Rig, project: &str) {
    r.c.who.lock().unwrap().folder = Some(format!("/work/{project}/src"));
}

fn own(tag: &str) -> Rig {
    owned(rig(tag, true))
}

fn owned(r: Rig) -> Rig {
    r.install("maintainer", "p");
    r.install("maintainer", "q");
    mapped(&r, "p");
    mapped(&r, "q");
    working_in(&r, "p");
    r
}

fn level_of(r: &Rig, bot: &str, project: &str) -> String {
    r.agent(ops::BOTS_GET, json!({"bot": bot, "project": project}))
        .unwrap()["level"]
        .as_str()
        .unwrap()
        .to_string()
}

fn card_id(reply: &Value) -> String {
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(reply["request"]["kind"], "bot_change", "{reply}");
    reply["request"]["id"].as_str().unwrap().to_string()
}

fn manual(r: &Rig, project: &str, recipe: &str) -> String {
    r.app(
        ops::BOTS_TRIGGER_ADD,
        json!({"bot": "reviewer", "project": project, "recipe": recipe, "kind": "manual"}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn on_of(r: &Rig, project: &str, id: &str) -> Option<bool> {
    r.store
        .list_triggers("reviewer", project)
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .map(|t| t.on)
}

fn waiting(r: &Rig, op: &str, project: &str, bot: &str) -> usize {
    r.c.consent
        .waiting_for(BOT_CHANGE, &format!("{op}:{project}/{bot}"))
        .len()
}

#[test]
fn lowering_a_level_in_its_own_project_is_free() {
    let r = own("change-level-free");
    let out = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "watch"}),
        )
        .unwrap();
    assert_eq!(out["level"], "watch");
    assert_eq!(level_of(&r, "builder", "p"), "watch");
    assert_eq!(waiting(&r, ops::BOTS_LEVEL_SET, "p", "builder"), 0);
}

#[derive(Default)]
struct Stops {
    store: OnceLock<Arc<BotStore>>,
    told: Mutex<Vec<(String, Level)>>,
}

impl ProjectStop for Stops {
    fn stop_project(&self, _project: &str) -> usize {
        0
    }

    fn stop_lowered(&self, project: &str) -> usize {
        let store = self.store.get().unwrap();
        let found = store.list_instances(Some(project), None).unwrap();
        let last = found.last().unwrap();
        let mut told = self.told.lock().unwrap();
        told.push((project.to_string(), last.level));
        0
    }
}

#[test]
fn every_way_to_lower_a_level_stops_the_work_at_once_and_after_it_is_saved() {
    let r = own("lowered-stops");
    r.store.set_level(None, "p", Level::Active).unwrap();
    let stops = Arc::new(Stops::default());
    let _ = stops.store.set(r.store.clone());
    r.ops.bind_stopper(stops.clone());
    let lower = |level: &str| json!({"project": "p", "level": level});
    r.agent(ops::BOTS_LEVEL_SET, lower("review_only")).unwrap();
    r.app(ops::BOTS_LEVEL_SET, lower("watch")).unwrap();
    r.app(ops::PROJECTS_SET, lower("off")).unwrap();
    let seen = [Level::ReviewOnly, Level::Watch, Level::Off];
    assert_eq!(
        *stops.told.lock().unwrap(),
        seen.map(|level| ("p".to_string(), level))
    );
}

#[test]
fn a_level_that_cannot_be_saved_keeps_no_other_bot_at_work() {
    for (op, by_agent) in [(ops::BOTS_LEVEL_SET, true), (ops::PROJECTS_SET, false)] {
        let dir = TempDir::new("level-unsaved");
        let store = BotStore::open(&dir.path("db")).unwrap();
        let r = owned(rig_over("level-unsaved", true, store));
        r.store.set_level(None, "p", Level::Active).unwrap();
        let levels = || -> Vec<(String, Level)> {
            let found = r.store.list_instances(Some("p"), None).unwrap();
            found.into_iter().map(|i| (i.bot, i.level)).collect()
        };
        let mut wanted = levels();
        assert!(wanted.len() > 2, "{wanted:?}");
        let file = dir.path("db").join(notchling_engine::store::DB_NAME);
        let fails = format!(
            "CREATE TRIGGER no_room BEFORE UPDATE OF level ON bot_instances
             WHEN NEW.bot = '{}' BEGIN SELECT RAISE(FAIL, 'no room'); END;",
            wanted[1].0
        );
        let db = rusqlite::Connection::open(file).unwrap();
        db.execute_batch(&fails).unwrap();
        let stops = Arc::new(Stops::default());
        let _ = stops.store.set(r.store.clone());
        r.ops.bind_stopper(stops.clone());

        let lower = json!({"project": "p", "level": "watch"});
        let asked = if by_agent {
            r.agent(op, lower)
        } else {
            r.app(op, lower)
        };
        assert_eq!(asked.unwrap_err().code, ErrorCode::Internal, "{op}");
        for (n, (_, level)) in wanted.iter_mut().enumerate() {
            *level = if n == 1 { Level::Active } else { Level::Watch };
        }
        assert_eq!(levels(), wanted, "{op}");
        let told = stops.told.lock().unwrap().clone();
        assert_eq!(told, [("p".to_string(), Level::Watch)], "{op}");
    }
}

#[test]
fn raising_a_level_opens_one_card_and_changes_nothing_until_yes() {
    let r = own("change-level-raise");
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "watch"}),
    )
    .unwrap();
    let asked = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "active", "reason": "ship it"}),
        )
        .unwrap();
    let id = card_id(&asked);
    assert_eq!(waiting(&r, ops::BOTS_LEVEL_SET, "p", "builder"), 1);
    assert_eq!(level_of(&r, "builder", "p"), "watch");
    let row = r.c.consent.get_row(&id).unwrap();
    assert_eq!(row.change["apply"]["op"], ops::BOTS_LEVEL_SET);
    assert_eq!(row.change["project"], "p");
    assert_eq!(row.change["apply"]["args"]["was"]["builder"], "watch");
    let text = row.facts[0]["args"]["text"].as_str().unwrap_or_default();
    assert!(text.contains("builder: watch → active"), "{}", row.facts);
    if let Some(inbox) = r.c.consent.inbox.as_ref() {
        assert!(!item_for(inbox, &id).is_null());
    }
    run_apply(&r, &id, |_| {}).unwrap();
    assert_eq!(level_of(&r, "builder", "p"), "active");
}

#[test]
fn a_no_leaves_the_level_as_it_was() {
    let r = own("change-level-no");
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "off"}),
    )
    .unwrap();
    let id = card_id(
        &r.agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "active"}),
        )
        .unwrap(),
    );
    r.c.consent.decide(&id, false, None, "mac", None).unwrap();
    assert!(run_apply(&r, &id, |_| {}).is_err());
    assert_eq!(level_of(&r, "builder", "p"), "off");
}

#[test]
fn a_card_that_went_stale_changes_nothing() {
    let r = own("change-level-stale");
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "off"}),
    )
    .unwrap();
    let id = card_id(
        &r.agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "active"}),
        )
        .unwrap(),
    );
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "watch"}),
    )
    .unwrap();
    let e = run_apply(&r, &id, |_| {}).unwrap_err();
    assert_eq!(reason(e), "settings_changed");
    assert_eq!(level_of(&r, "builder", "p"), "watch");
}

#[test]
fn another_projects_bot_asks_even_to_narrow() {
    let r = own("change-other");
    let asked = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "q", "bot": "builder", "level": "off"}),
        )
        .unwrap();
    let id = card_id(&asked);
    assert_eq!(level_of(&r, "builder", "q"), "active");
    assert_eq!(r.c.consent.get_row(&id).unwrap().change["project"], "q");
    let trigger = manual(&r, "q", "other");
    let removed = r
        .agent(ops::BOTS_TRIGGER_REMOVE, json!({"id": trigger}))
        .unwrap();
    card_id(&removed);
    assert_eq!(on_of(&r, "q", &trigger), Some(true));
}

#[test]
fn an_agent_with_no_project_folder_asks() {
    let r = own("change-no-folder");
    r.c.who.lock().unwrap().folder = None;
    let asked = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "watch"}),
        )
        .unwrap();
    card_id(&asked);
    assert_eq!(level_of(&r, "builder", "p"), "active");
}

#[test]
fn another_organizations_project_is_not_there() {
    let r = own("change-org");
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    let e = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "watch"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "no_project");
    assert_eq!(waiting(&r, ops::BOTS_LEVEL_SET, "p", "builder"), 0);
}

#[test]
fn turning_a_trigger_off_or_removing_it_is_free_and_on_asks() {
    let r = own("change-trigger");
    let id = manual(&r, "p", "mine");
    let off = r
        .agent(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": false}))
        .unwrap();
    assert_eq!(off["on"], false);
    assert_eq!(on_of(&r, "p", &id), Some(false));
    let asked = r
        .agent(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": true}))
        .unwrap();
    let card = card_id(&asked);
    assert_eq!(waiting(&r, ops::BOTS_TRIGGER_UPDATE, "p", "reviewer"), 1);
    assert_eq!(on_of(&r, "p", &id), Some(false));
    run_apply(&r, &card, |_| {}).unwrap();
    assert_eq!(on_of(&r, "p", &id), Some(true));
    let gone = r
        .agent(ops::BOTS_TRIGGER_REMOVE, json!({"id": id}))
        .unwrap();
    assert_eq!(gone["removed"], true);
    assert_eq!(on_of(&r, "p", &id), None);
}

#[test]
fn a_stale_trigger_card_changes_nothing() {
    let r = own("change-trigger-stale");
    let id = manual(&r, "p", "mine");
    r.app(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": false}))
        .unwrap();
    let card = card_id(
        &r.agent(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": true}))
            .unwrap(),
    );
    let e = run_apply(&r, &card, |a| a["on"] = json!(false)).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    r.app(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": true}))
        .unwrap();
    let e = run_apply(&r, &card, |_| {}).unwrap_err();
    assert_eq!(reason(e), "settings_changed");
}

#[test]
fn adding_a_trigger_asks_and_adds_only_on_yes() {
    let r = own("change-trigger-add");
    let before = r.store.list_triggers("reviewer", "p").unwrap().len();
    let asked = r
        .agent(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "reviewer", "project": "p", "recipe": "more", "kind": "cron", "expr": "0 * * * *"}),
        )
        .unwrap();
    let card = card_id(&asked);
    assert_eq!(waiting(&r, ops::BOTS_TRIGGER_ADD, "p", "reviewer"), 1);
    assert_eq!(
        r.store.list_triggers("reviewer", "p").unwrap().len(),
        before
    );
    let done = run_apply(&r, &card, |_| {}).unwrap();
    assert!(done["id"].is_string(), "{done}");
    assert_eq!(
        r.store.list_triggers("reviewer", "p").unwrap().len(),
        before + 1
    );
}

#[test]
fn a_trigger_card_is_stale_when_the_triggers_changed() {
    let r = own("change-trigger-add-stale");
    let card = card_id(
        &r.agent(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "reviewer", "project": "p", "recipe": "more", "kind": "manual"}),
        )
        .unwrap(),
    );
    manual(&r, "p", "meanwhile");
    let e = run_apply(&r, &card, |_| {}).unwrap_err();
    assert_eq!(reason(e), "settings_changed");
}

#[test]
fn the_checks_probe_is_an_agent_op_behind_the_switch() {
    let r = rig("change-checks-probe", false);
    assert_eq!(
        r.ops.spec(ops::BOTS_CHECKS_PROBE),
        Some(notchling_local_api::OpSpec::AGENT_ACTS)
    );
    let e = r
        .ops
        .call(
            &agent_caller(),
            ops::BOTS_CHECKS_PROBE,
            &json!({"node": "m1"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "switch_off");
}

fn assert_free(reply: &Value) {
    assert!(crate::jobs_cli::free_reply(reply), "{reply}");
    assert_eq!(reply["state"], "applied", "{reply}");
}

#[test]
fn every_free_reply_says_free_so_the_command_line_ends_at_once() {
    let r = own("change-free-replies");
    assert_free(
        &r.agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "watch"}),
        )
        .unwrap(),
    );
    let id = manual(&r, "p", "mine");
    assert_free(
        &r.agent(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": false}))
            .unwrap(),
    );
    assert_free(
        &r.agent(ops::BOTS_TRIGGER_REMOVE, json!({"id": id}))
            .unwrap(),
    );
    let asked = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "active"}),
        )
        .unwrap();
    assert!(!crate::jobs_cli::free_reply(&asked), "{asked}");
    let app = r
        .app(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "off"}),
        )
        .unwrap();
    assert!(app.get("free").is_none(), "{app}");
}

#[test]
fn the_trigger_card_shows_the_share_and_the_hours() {
    let r = own("change-trigger-words");
    let asked = r
        .agent(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "reviewer", "project": "p", "recipe": "more", "kind": "cron",
                "expr": "0 * * * *", "share": 20, "hours": {"start": 9, "end": 17}}),
        )
        .unwrap();
    let row = r.c.consent.get_row(&card_id(&asked)).unwrap();
    let text = row.facts[0]["args"]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(text.contains("share 20%"), "{text}");
    assert!(text.contains("hours 09–17"), "{text}");
}

#[test]
fn a_dry_run_opens_no_card_and_changes_nothing() {
    let r = own("change-dry");
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "watch"}),
    )
    .unwrap();
    let asked = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "active", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(asked["dryRun"], true, "{asked}");
    assert_eq!(asked["would"], "ask", "{asked}");
    assert_eq!(waiting(&r, ops::BOTS_LEVEL_SET, "p", "builder"), 0);
    let lowered = r
        .agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "off", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(lowered["would"], "apply", "{lowered}");
    assert!(crate::jobs_cli::free_reply(&lowered), "{lowered}");
    assert_eq!(level_of(&r, "builder", "p"), "watch");
}

#[test]
fn the_same_key_returns_the_card_and_takes_no_quota() {
    let r = own("change-key");
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "off"}),
    )
    .unwrap();
    let ask = || {
        r.agent(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "bot": "builder", "level": "active", "consent": {"key": "k"}}),
        )
        .unwrap()
    };
    let first = card_id(&ask());
    for _ in 0..25 {
        assert_eq!(card_id(&ask()), first);
    }
    assert_eq!(waiting(&r, ops::BOTS_LEVEL_SET, "p", "builder"), 1);
}

#[test]
fn an_unverified_shell_cannot_run_the_checks_probe() {
    let r = rig("change-checks-unverified", true);
    *r.c.who.lock().unwrap() = crate::consent_testkit::shell("/tmp");
    let e = r
        .ops
        .call(
            &agent_caller(),
            ops::BOTS_CHECKS_PROBE,
            &json!({"node": "m1"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "unverified");
}
