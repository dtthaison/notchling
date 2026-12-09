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
