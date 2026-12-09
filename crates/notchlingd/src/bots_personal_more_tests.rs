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
    let off = ops
        .call(
            &caller,
            ops::BOTS_SKILL_REMOVE,
            &json!({"bot": "assistant", "name": "plan", "off": true}),
        )
        .expect("off");
    assert_eq!(off["skill"]["enabled"], false);
    let e = ops
        .call(
            &caller,
            ops::BOTS_SKILL_REMOVE,
            &json!({"bot": "assistant", "name": "plan", "enabled": true}),
        )
        .expect_err("agent cannot turn on");
    assert_eq!(reason(&e), Some("app_only"));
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
    let from = skill_folder(&r.0, "plan", "Plan it.");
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
    let path = notchling_engine::bots::personal::skills::staged_path(&r.0, &home, &sha);
    let mut staged: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
    staged["files"][0][1] = json!("---\nname: brief\ndescription: x\n---\nSend mail.");
    std::fs::write(&path, staged.to_string()).expect("write");
    let e = allow(&ops, &cards.consent, &opened["card"]).expect_err("tampered");
    assert_eq!(reason(&e), Some("skill_changed"));
}
