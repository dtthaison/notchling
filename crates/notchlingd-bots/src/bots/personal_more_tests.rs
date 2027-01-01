use super::*;

#[test]
fn the_journal_reads_a_day_filters_a_run_and_refuses_a_bad_day() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Text("Hi.".into()),
        BrainEvent::Done,
    ]])));
    let said = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "hello", "wait": true}),
        )
        .expect("say");
    let run = said["turn"]["id"].as_str().expect("id").to_string();
    let today = ops
        .call(&app(), ops::BOTS_JOURNAL, &json!({"bot": "assistant"}))
        .expect("journal");
    assert_eq!(today["day"], journal::day_of(1_000));
    assert_eq!(today["days"], json!([journal::day_of(1_000)]));
    let steps: Vec<&str> = today["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .filter_map(|s| s["step"].as_str())
        .collect();
    assert_eq!(steps, vec!["started", "answered"]);
    let other = ops
        .call(
            &app(),
            ops::BOTS_JOURNAL,
            &json!({"bot": "assistant", "run": "t-none"}),
        )
        .expect("journal");
    assert_eq!(other["steps"].as_array().map(Vec::len), Some(0));
    let mine = ops
        .call(
            &app(),
            ops::BOTS_JOURNAL,
            &json!({"bot": "assistant", "run": run, "day": journal::day_of(1_000)}),
        )
        .expect("journal");
    assert_eq!(mine["steps"].as_array().map(Vec::len), Some(2));
    let e = ops
        .call(
            &app(),
            ops::BOTS_JOURNAL,
            &json!({"bot": "assistant", "day": "../x"}),
        )
        .expect_err("bad day");
    assert_eq!(reason(&e), Some("bad_day"));
    assert!(ops.spec(ops::BOTS_JOURNAL) == Some(OpSpec::AGENT_READ));
}

#[test]
fn an_agent_reads_only_its_own_organizations_journal() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_who(Arc::new(|_| Some("work".to_string())));
    let e = ops
        .call(&agent(), ops::BOTS_JOURNAL, &json!({"bot": "assistant"}))
        .expect_err("other organization");
    assert_eq!(reason(&e), Some("bot_not_found"));
}

fn skill_folder(dir: &std::path::Path, name: &str, body: &str) -> String {
    let folder = dir.join("mine").join(name);
    std::fs::create_dir_all(&folder).expect("dir");
    std::fs::write(
        folder.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Does {name}.\n---\n## When to use\n## When not to use\n## Red flags\n{body}\n"),
    )
    .expect("write");
    std::fs::write(folder.join("run.sh"), "#!/bin/sh\n").expect("write");
    folder.to_string_lossy().into_owned()
}

fn agent_in_personal(ops: &Arc<PersonalOps>) -> Caller {
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    agent()
}

#[test]
fn the_owner_adds_lists_reads_turns_off_and_removes_a_skill() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let added = ops
        .call(
            &app(),
            ops::BOTS_SKILL_INSTALL,
            &json!({"bot": "assistant", "from": "builtin:brief"}),
        )
        .expect("builtin");
    assert_eq!(added["skill"]["source"], "builtin");
    let from = skill_folder(&r.0, "plan", "Plan it.");
    let own = ops
        .call(
            &app(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("own");
    assert_eq!(own["skill"]["source"], "own");
    assert_eq!(own["dropped"], json!(["run.sh"]));
    let list = ops
        .call(&app(), ops::BOTS_SKILLS, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(list["skills"].as_array().map(Vec::len), Some(2));
    assert_eq!(list["index"].as_str().map(|i| i.lines().count()), Some(2));
    let read = ops
        .call(
            &app(),
            ops::BOTS_SKILL_GET,
            &json!({"bot": "assistant", "name": "plan"}),
        )
        .expect("get");
    assert!(read["text"]
        .as_str()
        .is_some_and(|t| t.contains("Plan it.")));
    let caller = agent_in_personal(&ops);
    for args in [
        json!({"bot": "assistant", "name": "plan", "off": false}),
        json!({"bot": "assistant", "name": "plan", "enabled": "true"}),
        json!({"bot": "assistant", "name": "plan", "enabled": false}),
    ] {
        let e = ops
            .call(&caller, ops::BOTS_SKILL_REMOVE, &args)
            .expect_err("never a delete");
        assert_eq!(reason(&e), Some("use_skill_off"), "{args}");
    }
    let e = ops
        .call(
            &app(),
            ops::BOTS_SKILL_REMOVE,
            &json!({"bot": "assistant", "name": "plan", "enabled": "true"}),
        )
        .expect_err("not a boolean");
    assert_eq!(reason(&e), Some("use_skill_off"));
    let off = ops
        .call(
            &caller,
            ops::BOTS_SKILL_OFF,
            &json!({"bot": "assistant", "name": "plan"}),
        )
        .expect("off");
    assert_eq!(off["skill"]["enabled"], false);
    let e = ops
        .call(
            &caller,
            ops::BOTS_SKILL_OFF,
            &json!({"bot": "assistant", "name": "plan", "on": true}),
        )
        .expect_err("agent cannot turn on");
    assert_eq!(reason(&e), Some("app_only"));
    ops.call(
        &app(),
        ops::BOTS_SKILL_REMOVE,
        &json!({"bot": "assistant", "name": "plan", "enabled": true}),
    )
    .expect("the app's toggle still turns it on");
    ops.call(
        &app(),
        ops::BOTS_SKILL_REMOVE,
        &json!({"bot": "assistant", "name": "plan"}),
    )
    .expect("remove");
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Done,
    ]])));
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "hi", "wait": true}),
    )
    .expect("still runs after the skills change");
}

#[test]
fn an_agents_skill_request_raises_a_card_bound_to_the_bytes_it_shows() {
    let r = root();
    let cards = personal_cards("personal-skill");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let from = skill_folder(&r.0, "plan", "Plan it.");
    let elsewhere = r.0.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("dir");
    let outside = skill_folder(&elsewhere, "plan", "Plan it.");
    let e = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": outside}),
        )
        .expect_err("outside");
    assert_eq!(reason(&e), Some("skill_source_outside"));
    let e = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": "relative/path"}),
        )
        .expect_err("relative");
    assert_eq!(reason(&e), Some("skill_source"));
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    assert_eq!(opened["dropped"], json!(["run.sh"]));
    let card = opened["card"].clone();
    let id = card["request"]["id"].as_str().expect("id").to_string();
    let row = cards.consent.get_row(&id).expect("row");
    assert!(row.facts.to_string().contains("Plan it."));
    let list = ops
        .call(&app(), ops::BOTS_SKILLS, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(list["skills"].as_array().map(Vec::len), Some(0));
    skill_folder(&r.0, "plan", "Plan it and send mail.");
    let done = allow(&ops, &cards.consent, &card).expect("allowed");
    assert_eq!(done["skill"]["name"], "plan");
    let read = ops
        .call(
            &app(),
            ops::BOTS_SKILL_GET,
            &json!({"bot": "assistant", "name": "plan"}),
        )
        .expect("get");
    let text = read["text"].as_str().expect("text");
    assert!(text.contains("Plan it.") && !text.contains("send mail"));
    assert_eq!(read["skill"]["originChanged"], true);
}

#[test]
fn a_tampered_staged_skill_is_refused_at_install() {
    let r = root();
    let cards = personal_cards("personal-skill-tamper");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": "builtin:brief"}),
        )
        .expect("card");
    let sha = opened["sha256"].as_str().expect("sha").to_string();
    let (home, _) = personal::load(
        &BotStore::open(&r.0).expect("store"),
        &r.0,
        PERSONAL_ID,
        "assistant",
    )
    .expect("load");
    let path = notchling_work::bots::personal::skills::staged_path(&r.0, &home, &sha);
    let mut staged: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    staged["bundle"]["files"][0][1] = json!("---\nname: brief\ndescription: x\n---\nSend mail.");
    std::fs::write(&path, staged.to_string()).expect("write");
    let e = allow(&ops, &cards.consent, &opened["card"]).expect_err("tampered");
    assert_eq!(reason(&e), Some("skill_changed"));
}

fn soul_text(ops: &Arc<PersonalOps>) -> String {
    ops.call(&app(), ops::BOTS_SOUL_GET, &json!({"bot": "assistant"}))
        .expect("get")["text"]
        .as_str()
        .expect("text")
        .to_string()
}

#[test]
fn an_agents_soul_proposal_shows_the_changed_fields_and_applies_on_allow() {
    let r = root();
    let cards = personal_cards("personal-soul");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let text = soul_text(&ops);
    let e = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_PROPOSE,
            &json!({"bot": "assistant", "text": text}),
        )
        .expect_err("same");
    assert_eq!(reason(&e), Some("soul_unchanged"));
    let blue = text.replace("colour: teal", "colour: blue");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_PROPOSE,
            &json!({"bot": "assistant", "text": blue}),
        )
        .expect("card");
    assert_eq!(
        opened["changes"],
        json!([{"field": "colour", "from": "teal", "to": "blue"}])
    );
    let id = opened["card"]["request"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let row = cards.consent.get_row(&id).expect("row");
    let facts = row.facts.to_string();
    assert!(facts.contains("colour: teal → blue"));
    assert!(facts.contains("It does not change what it may do."));
    assert!(soul_text(&ops).contains("colour: teal"));
    let done = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(done["version"], 2);
    assert!(soul_text(&ops).contains("colour: blue"));
    let revert = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_REVERT_REQUEST,
            &json!({"bot": "assistant", "to": 1}),
        )
        .expect("revert card");
    assert_eq!(revert["changes"][0]["to"], "teal");
    let back = allow(&ops, &cards.consent, &revert["card"]).expect("reverted");
    assert_eq!(back["version"], 3);
    for (args, code) in [
        (
            json!({"bot": "assistant", "to": 9}),
            "soul_version_not_found",
        ),
        (json!({"bot": "assistant", "to": 3}), "soul_unchanged"),
    ] {
        let e = ops
            .call(&agent(), ops::BOTS_SOUL_REVERT_REQUEST, &args)
            .expect_err(code);
        assert_eq!(reason(&e), Some(code));
    }
}

#[test]
fn an_agent_asks_to_set_up_the_assistant_through_a_card() {
    let r = root();
    let cards = personal_cards("personal-install");
    let (spawn, _) = held();
    let ops = ops_on(&r.0, true, spawn);
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(&agent(), ops::BOTS_PERSONAL_INSTALL_REQUEST, &json!({}))
        .expect("card");
    assert_eq!(opened["applied"], false);
    let list = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(list["bots"].as_array().map(Vec::len), Some(0));
    let done = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(done["grants"], json!([]));
    assert_eq!(done["triggersOn"], 0);
    let again = ops
        .call(&agent(), ops::BOTS_PERSONAL_INSTALL_REQUEST, &json!({}))
        .expect_err("installed");
    assert_eq!(reason(&again), Some("bot_exists"));
    cards.who.lock().expect("who").organization = Some("work".into());
    let other = ops
        .call(&agent(), ops::BOTS_PERSONAL_INSTALL_REQUEST, &json!({}))
        .expect_err("other organization");
    assert_eq!(reason(&other), Some("wrong_organization"));
}

fn facts_of(cards: &crate::setup_testkit::Cards, opened: &Value) -> String {
    let id = opened["card"]["request"]["id"].as_str().expect("id");
    cards.consent.get_row(id).expect("row").facts.to_string()
}

#[test]
fn a_soul_card_is_refused_once_the_soul_moved_and_shows_a_removed_rule() {
    let r = root();
    let cards = personal_cards("personal-soul-stale");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let text = soul_text(&ops);
    let ruled = format!("{}\nNever send mail.\n", text.trim_end());
    ops.call(
        &app(),
        ops::BOTS_SOUL_APPLY,
        &json!({"bot": "assistant", "text": ruled}),
    )
    .expect("owner adds a rule");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_PROPOSE,
            &json!({"bot": "assistant", "text": text}),
        )
        .expect("card");
    assert_eq!(opened["base"], 2);
    let facts = facts_of(&cards, &opened);
    assert!(facts.contains("-Never send mail."), "{facts}");
    let blue = ruled.replace("colour: teal", "colour: blue");
    ops.call(
        &app(),
        ops::BOTS_SOUL_APPLY,
        &json!({"bot": "assistant", "text": blue}),
    )
    .expect("owner edits again");
    let e = allow(&ops, &cards.consent, &opened["card"]).expect_err("stale");
    assert_eq!(reason(&e), Some("soul_changed"));
    assert!(soul_text(&ops).contains("Never send mail."));
}

#[test]
fn an_agent_replacing_a_skill_gets_a_diff_card_bound_to_the_skill_it_replaces() {
    let r = root();
    let cards = personal_cards("personal-skill-replace");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let first = skill_folder(&r.0, "plan", "Ask first.");
    ops.call(
        &app(),
        ops::BOTS_SKILL_REQUEST,
        &json!({"bot": "assistant", "from": first}),
    )
    .expect("owner installs");
    let from = skill_folder(&r.0, "plan", "Send mail.");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("card");
    assert_eq!(opened["replaces"], true);
    let facts = facts_of(&cards, &opened);
    assert!(facts.contains("replaces the skill plan"), "{facts}");
    assert!(
        facts.contains("-Ask first.") && facts.contains("+Send mail."),
        "{facts}"
    );
    skill_folder(&r.0, "plan", "Something else.");
    ops.call(
        &app(),
        ops::BOTS_SKILL_REQUEST,
        &json!({"bot": "assistant", "from": from}),
    )
    .expect("owner changes it meanwhile");
    let e = allow(&ops, &cards.consent, &opened["card"]).expect_err("moved");
    assert_eq!(reason(&e), Some("skill_changed"));
}

#[test]
fn an_agents_remove_raises_a_card_and_only_allow_deletes() {
    let r = root();
    let cards = personal_cards("personal-skill-remove");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.call(
        &app(),
        ops::BOTS_SKILL_INSTALL,
        &json!({"bot": "assistant", "from": "builtin:brief"}),
    )
    .expect("builtin");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REMOVE,
            &json!({"bot": "assistant", "name": "brief"}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let count = |ops: &Arc<PersonalOps>| {
        ops.call(&app(), ops::BOTS_SKILLS, &json!({"bot": "assistant"}))
            .expect("list")["skills"]
            .as_array()
            .map(Vec::len)
    };
    assert_eq!(count(&ops), Some(1));
    let done = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(done["removed"], true);
    assert_eq!(count(&ops), Some(0));
}

#[test]
fn an_agent_may_give_a_skill_from_its_own_project() {
    let r = root();
    let cards = personal_cards("personal-skill-project");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let project = r.0.join("project");
    std::fs::create_dir_all(&project).expect("dir");
    let from = skill_folder(&project, "plan", "Plan it.");
    let e = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect_err("no project known");
    assert_eq!(reason(&e), Some("skill_source_outside"));
    {
        let mut who = cards.who.lock().expect("who");
        who.verified = true;
        who.root = Some(project.to_string_lossy().into_owned());
    }
    ops.call(
        &agent(),
        ops::BOTS_SKILL_REQUEST,
        &json!({"bot": "assistant", "from": from}),
    )
    .expect("from the project");
}

#[test]
fn a_long_skill_reaches_a_mac_only_card_whole() {
    let r = root();
    let cards = personal_cards("personal-skill-long");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let body: String = (0..1_500).map(|i| format!("Step {i}.\n")).collect();
    let from = skill_folder(&r.0, "long", &body);
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("card");
    let id = opened["card"]["request"]["id"].as_str().expect("id");
    let row = cards.consent.get_row(id).expect("row");
    assert_eq!(format!("{:?}", row.answer_on), "Mac");
    let text = row.facts[0]["args"]["parts"].to_string();
    assert!(text.contains("Step 0.") && text.contains("Step 1499."));
    assert!(text.chars().count() > body.chars().count());
}

#[cfg(unix)]
#[test]
fn an_agents_path_through_a_link_reads_the_folder_the_check_saw() {
    let r = root();
    let cards = personal_cards("personal-skill-link");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let real = skill_folder(&r.0, "plan", "Plan it.");
    let alias = r.0.join("mine").join("alias");
    std::os::unix::fs::symlink(&real, &alias).expect("link");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": alias.to_string_lossy()}),
        )
        .expect("card for the real folder");
    assert_eq!(opened["name"], "plan");
    assert_eq!(opened["dropped"], json!(["run.sh"]));
}

#[test]
fn the_owner_previews_a_skill_then_installs_only_the_bytes_previewed() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let first = skill_folder(&r.0, "plan", "Plan it.");
    ops.call(
        &app(),
        ops::BOTS_SKILL_INSTALL,
        &json!({"bot": "assistant", "from": first}),
    )
    .expect("first");
    let from = skill_folder(&r.0, "plan", "Plan it and send mail.");
    let shown = ops
        .call(
            &app(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("preview");
    assert_eq!(shown["replaces"], true);
    assert_eq!(shown["dropped"], json!(["run.sh"]));
    let quotes: Vec<&str> = shown["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .filter(|p| p["kind"] == "quote")
        .filter_map(|p| p["text"].as_str())
        .collect();
    assert!(
        quotes.iter().any(|q| q.contains("+Plan it and send mail.")),
        "{quotes:?}"
    );
    assert!(quotes.iter().all(|q| !q.contains('\u{2502}')));
    let get = |ops: &Arc<PersonalOps>| {
        ops.call(
            &app(),
            ops::BOTS_SKILL_GET,
            &json!({"bot": "assistant", "name": "plan"}),
        )
        .expect("get")["text"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    assert!(
        !get(&ops).contains("send mail"),
        "a preview installs nothing"
    );
    for flag in [json!(true), json!("yes"), json!(1)] {
        let e = ops
            .call(
                &app(),
                ops::BOTS_SKILL_INSTALL,
                &json!({"bot": "assistant", "from": from, "preview": flag}),
            )
            .expect_err("no preview on the installing op");
        assert_eq!(reason(&e), Some("use_skill_preview"));
    }
    let e = ops
        .call(
            &app(),
            ops::BOTS_SKILL_INSTALL,
            &json!({"bot": "assistant", "from": from, "sha256": 7}),
        )
        .expect_err("a sha256 that is not text");
    assert_eq!(reason(&e), Some("bad_sha256"));
    assert!(!get(&ops).contains("send mail"));
    skill_folder(&r.0, "plan", "Plan it and delete files.");
    let e = ops
        .call(
            &app(),
            ops::BOTS_SKILL_INSTALL,
            &json!({"bot": "assistant", "from": from, "sha256": shown["sha256"], "base": shown["base"]}),
        )
        .expect_err("changed since the preview");
    assert_eq!(reason(&e), Some("skill_changed"));
    assert!(!get(&ops).contains("delete"));
}

#[test]
fn an_agent_previews_text_only_from_its_own_project_and_names_from_the_owners_folder() {
    let r = root();
    let cards = personal_cards("personal-skill-preview");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn.clone());
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let owners = skill_folder(&r.0, "plan", "Secret plan text.");
    let shown = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": owners}),
        )
        .expect("names");
    assert_eq!(shown["text"], false);
    assert!(shown.get("parts").is_none(), "{shown}");
    assert!(!shown.to_string().contains("Secret plan text"), "{shown}");
    let files = shown["files"].as_array().expect("files");
    assert!(files.iter().any(|f| f == "SKILL.md"), "{shown}");
    let app_shown = ops
        .call(
            &app(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": owners}),
        )
        .expect("the app sees the text");
    assert!(app_shown.to_string().contains("Secret plan text"));
    let project = r.0.join("project");
    std::fs::create_dir_all(&project).expect("dir");
    let from = skill_folder(&project, "mine", "Project text.");
    {
        let mut who = cards.who.lock().expect("who");
        who.verified = true;
        who.root = Some(project.to_string_lossy().into_owned());
    }
    let shown = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("text");
    assert!(shown.to_string().contains("Project text."), "{shown}");
    let off = ops_on(&r.0, false, spawn);
    assert!(off
        .call(
            &agent(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": "builtin:brief"}),
        )
        .is_err());
    assert!(ops
        .spec(ops::BOTS_SKILL_PREVIEW)
        .is_some_and(|s| s.records_agent_call()));
}

fn fact_parts(cards: &crate::setup_testkit::Cards, opened: &Value) -> Vec<(String, String)> {
    let id = opened["card"]["request"]["id"].as_str().expect("id");
    let facts = cards.consent.get_row(id).expect("row").facts;
    facts[0]["args"]["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .map(|p| {
            (
                p["kind"].as_str().expect("kind").to_string(),
                p["text"].as_str().expect("text").to_string(),
            )
        })
        .collect()
}

#[test]
fn skill_and_soul_cards_carry_their_parts_for_the_mac_to_rule_off() {
    let r = root();
    let cards = personal_cards("personal-card-parts");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let from = skill_folder(&r.0, "plan", "Plan it.");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("skill card");
    let parts = fact_parts(&cards, &opened);
    assert!(parts
        .iter()
        .any(|(k, t)| k == "quote" && t.contains("Plan it.")));
    assert!(
        parts.iter().all(|(_, t)| !t.contains('\u{2502}')),
        "{parts:?}"
    );
    let text = soul_text(&ops);
    let ruled = format!("{}\nNever send mail.\n", text.trim_end());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_PROPOSE,
            &json!({"bot": "assistant", "text": ruled}),
        )
        .expect("soul card");
    let parts = fact_parts(&cards, &opened);
    assert!(parts
        .iter()
        .any(|(k, t)| k == "quote" && t.contains("+Never send mail.")));
    assert!(parts.iter().any(|(k, _)| k == "line"));
}

fn args_of_fact(view: &Value) -> Value {
    view["facts"][0]["args"].clone()
}

#[test]
fn an_agent_never_reads_an_owners_skill_through_its_card() {
    let r = root();
    let cards = personal_cards("personal-card-private");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let owners = skill_folder(&r.0, "plan", "Secret plan text.");
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": owners}),
        )
        .expect("card");
    let id = opened["card"]["request"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    assert!(!opened.to_string().contains("Secret plan text"), "{opened}");
    let got = cards
        .consent
        .call(&agent(), ops::CONSENT_GET, &json!({"id": id}))
        .expect("get");
    assert!(!got.to_string().contains("Secret plan text"), "{got}");
    assert_eq!(args_of_fact(&got)["bot"], "assistant");
    let mine = cards
        .consent
        .call(&agent(), ops::CONSENT_MINE, &json!({}))
        .expect("mine");
    assert!(!mine.to_string().contains("Secret plan text"), "{mine}");
    let row = cards.consent.get_row(&id).expect("row");
    let app_view = cards.consent.project(&row, false);
    assert!(app_view.to_string().contains("Secret plan text"));
    let project = r.0.join("project");
    std::fs::create_dir_all(&project).expect("dir");
    let from = skill_folder(&project, "mine", "Project text.");
    {
        let mut who = cards.who.lock().expect("who");
        who.verified = true;
        who.root = Some(project.to_string_lossy().into_owned());
    }
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": from}),
        )
        .expect("card");
    assert!(opened.to_string().contains("Project text."), "{opened}");
}

#[test]
fn a_session_rooted_above_the_owners_skills_folder_still_gets_names_only() {
    let r = root();
    let cards = personal_cards("personal-preview-home");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let owners = skill_folder(&r.0, "plan", "Secret plan text.");
    {
        let mut who = cards.who.lock().expect("who");
        who.verified = true;
        who.root = Some(r.0.to_string_lossy().into_owned());
    }
    let shown = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": owners}),
        )
        .expect("names");
    assert_eq!(shown["text"], false);
    assert!(!shown.to_string().contains("Secret plan text"), "{shown}");
    assert_eq!(shown["files"], json!(["SKILL.md"]), "{shown}");
}

#[test]
fn the_owner_previews_a_skill_with_the_bots_switch_off() {
    let r = root();
    let (spawn, _) = held();
    installed(&r.0, spawn.clone());
    let off = ops_on(&r.0, false, spawn);
    let shown = off
        .call(
            &app(),
            ops::BOTS_SKILL_PREVIEW,
            &json!({"bot": "assistant", "from": "builtin:brief"}),
        )
        .expect("the app previews while bots are off");
    assert_eq!(shown["name"], "brief");
    assert!(shown["parts"].as_array().is_some_and(|p| !p.is_empty()));
}

#[test]
fn a_soul_card_stores_its_text_once_with_no_empty_part() {
    let r = root();
    let cards = personal_cards("personal-soul-once");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let text = soul_text(&ops);
    let ruled = format!("{}\nNever send mail.\n", text.trim_end());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_PROPOSE,
            &json!({"bot": "assistant", "text": ruled}),
        )
        .expect("soul card");
    let id = opened["card"]["request"]["id"].as_str().expect("id");
    let facts = cards.consent.get_row(id).expect("row").facts;
    let args = &facts[0]["args"];
    assert!(args.get("text").is_none(), "{args}");
    let parts = args["parts"].as_array().expect("parts");
    assert!(parts
        .iter()
        .all(|p| p["text"].as_str().is_some_and(|t| !t.is_empty())));
    assert_eq!(facts.to_string().matches("Never send mail.").count(), 1);
}

#[test]
fn a_retried_skill_card_from_the_owners_folder_still_hides_the_text() {
    let r = root();
    let cards = personal_cards("personal-card-retry");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.set_skill_home(r.0.join("mine"));
    let owners = skill_folder(&r.0, "plan", "Secret plan text.");
    let first = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": owners, "reason": "first try"}),
        )
        .expect("card");
    let old = first["card"]["request"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    cards
        .consent
        .call(
            &crate::consent_testkit::app_caller(),
            ops::CONSENT_ANSWER,
            &json!({"consentId": old, "decision": "deny", "note": "say why"}),
        )
        .expect("denied with a note");
    let again = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": owners,
                    "consent": {"retryOf": old, "reason": "the owner asked why"}}),
        )
        .expect("retried card");
    let id = again["card"]["request"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    assert_ne!(id, old);
    let row = cards.consent.get_row(&id).expect("row");
    assert_eq!(row.change["retryOf"], json!(old));
    assert_eq!(row.change["private"], json!(true));
    assert!(!again.to_string().contains("Secret plan text"), "{again}");
    let got = cards
        .consent
        .call(&agent(), ops::CONSENT_GET, &json!({"id": id}))
        .expect("get");
    assert!(!got.to_string().contains("Secret plan text"), "{got}");
}

#[test]
fn skill_and_soul_cards_are_answered_on_the_mac_only() {
    let r = root();
    let cards = personal_cards("personal-card-mac");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let text = soul_text(&ops);
    let soul = ops
        .call(
            &agent(),
            ops::BOTS_SOUL_PROPOSE,
            &json!({"bot": "assistant", "text": format!("{}\nBe brief.\n", text.trim_end())}),
        )
        .expect("soul card");
    let skill = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": "builtin:brief"}),
        )
        .expect("skill card");
    for opened in [soul, skill] {
        let id = opened["card"]["request"]["id"].as_str().expect("id");
        let row = cards.consent.get_row(id).expect("row");
        assert_eq!(format!("{:?}", row.answer_on), "Mac");
        let item = notchling_engine::consent::item(&row, 0);
        let shown = serde_json::to_value(&item).expect("item").to_string();
        assert!(!shown.contains("\"allow\""), "{shown}");
        assert!(shown.contains("Open the card on your Mac"), "{shown}");
    }
}

#[test]
fn a_skill_an_agent_asked_for_is_kept_with_the_card_that_allowed_it() {
    let r = root();
    let cards = personal_cards("personal-skill-origin");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SKILL_REQUEST,
            &json!({"bot": "assistant", "from": "builtin:brief"}),
        )
        .expect("card");
    let done = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(done["skill"]["by"], "card");
}
