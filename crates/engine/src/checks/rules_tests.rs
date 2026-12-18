use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-rules-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

#[test]
fn rules_parse_by_word_or_number() {
    assert_eq!(Rule::parse("proven"), Some(Rule::Proven));
    assert_eq!(Rule::parse(" Person "), Some(Rule::Person));
    assert_eq!(Rule::parse("3"), Some(Rule::Grader));
    assert_eq!(Rule::parse("doors"), Some(Rule::Doors));
    assert_eq!(Rule::parse("5"), Some(Rule::Corrections));
    assert_eq!(Rule::parse("6"), None);
    assert_eq!(Rule::parse(HARD_RULE), None);
    assert_eq!(Rule::parse("merge"), None);
}

#[test]
fn numbers_follow_the_order() {
    let numbers: Vec<u8> = Rule::ALL.iter().map(|r| r.number()).collect();
    assert_eq!(numbers, vec![1, 2, 3, 4, 5]);
}

#[test]
fn every_rule_reads_its_feature() {
    let off = Inputs {
        mistakes: Some(false),
        ..Inputs::default()
    };
    assert!(Rule::ALL.iter().all(|r| !off.on(*r)));
    let on = Inputs {
        gate_on: true,
        reviewer: Some("active".into()),
        verifier: Some("review_only".into()),
        doors: true,
        mistakes: None,
        mistakes_broken: false,
        reviewer_expired: false,
        verifier_expired: false,
    };
    assert!(Rule::ALL.iter().all(|r| on.on(*r)));
}

#[test]
fn a_bot_rule_whose_grant_expired_is_broken_with_renew() {
    let registry = Registry::standard();
    let inputs = Inputs {
        verifier: Some(BOT_ON_LEVEL.into()),
        verifier_expired: true,
        reviewer: Some(BOT_OFF_LEVEL.into()),
        reviewer_expired: true,
        ..Inputs::default()
    };
    let grader = row(Rule::Grader, &inputs, &registry);
    assert!(grader.on);
    assert!(grader.broken);
    assert_eq!(grader.why, Some(GRANT_EXPIRED));
    assert_eq!(grader.renew, Some("verifier"));
    assert!(!inputs.broken(Rule::Grader));
    let person = row(Rule::Person, &inputs, &registry);
    assert!(!person.broken);
    assert_eq!(person.why, None);
    let value = serde_json::to_value(&grader).expect("json");
    assert_eq!(value["why"], GRANT_EXPIRED);
    assert_eq!(value["renew"], "verifier");
}

#[test]
fn a_watching_bot_is_not_on() {
    assert!(!bot_on(Some("watch")));
    assert!(!bot_on(Some("off")));
    assert!(!bot_on(None));
    assert!(bot_on(Some(BOT_ON_LEVEL)));
    assert!(!bot_on(Some(BOT_OFF_LEVEL)));
}

#[test]
fn the_mistake_log_is_on_until_turned_off() {
    assert!(mistakes_on(None));
    assert!(mistakes_on(Some(true)));
    assert!(!mistakes_on(Some(false)));
    let gate_off = Inputs::default();
    assert!(gate_off.on(Rule::Corrections));
    let off = Inputs {
        gate_on: true,
        mistakes: Some(false),
        ..Inputs::default()
    };
    assert!(!off.on(Rule::Corrections));
}

#[test]
fn only_proven_and_corrections_turn_on_freely() {
    let free: Vec<Rule> = Rule::ALL.into_iter().filter(|r| r.free(true)).collect();
    assert_eq!(free, vec![Rule::Proven, Rule::Corrections]);
    assert!(Rule::ALL.iter().all(|r| !r.free(false)));
}

#[test]
fn doors_is_not_switched_here() {
    let settable: Vec<Rule> = Rule::ALL.into_iter().filter(|r| !r.settable()).collect();
    assert_eq!(settable, vec![Rule::Doors]);
}

#[test]
fn coverage_names_every_tool_once() {
    let registry = Registry::standard();
    for rule in Rule::ALL {
        let tools: Vec<&str> = coverage(rule, &registry).iter().map(|c| c.tool).collect();
        let want: Vec<&str> = Tool::PROVIDERS.iter().map(|t| t.name()).collect();
        assert_eq!(tools, want);
    }
}

#[test]
fn turn_rules_read_the_contract() {
    let registry = Registry::standard();
    for c in coverage(Rule::Proven, &registry) {
        let tool = Tool::parse(c.tool).expect("tool");
        let support = registry.support(tool, Capability::TurnGate);
        assert_eq!(c.kind, support.kind().name());
        assert_eq!(c.line, support.line());
    }
    assert!(coverage(Rule::Person, &registry)
        .iter()
        .all(|c| c.kind == "pull_request"));
}

#[test]
fn rows_serialize_with_ids() {
    let registry = Registry::standard();
    let value = serde_json::to_value(rows(&Inputs::default(), &registry)).expect("json");
    assert_eq!(value[0]["rule"], "proven");
    assert_eq!(value[0]["feature"], "gate_on_stop");
    assert_eq!(value[3]["settable"], false);
    assert_eq!(value[4]["agentTurnsOn"], true);
    assert_eq!(value.as_array().map(Vec::len), Some(5));
}

const OFF: ProjectRules = ProjectRules {
    mistakes: Some(false),
};

#[test]
fn the_store_compares_and_sets() {
    let dir = temp("store");
    let store = RulesStore::at(&dir);
    assert_eq!(store.get("/p"), Ok(ProjectRules::default()));
    assert_eq!(store.put_if("/p", ProjectRules::default(), OFF), Ok(true));
    assert_eq!(store.get("/p"), Ok(OFF));
    assert_eq!(store.put_if("/p", ProjectRules::default(), OFF), Ok(false));
    assert_eq!(store.put_if("/p", OFF, ProjectRules::default()), Ok(true));
    assert_eq!(store.get("/p"), Ok(ProjectRules::default()));
}

#[test]
fn one_store_per_data_folder() {
    let dir = temp("shared");
    assert!(Arc::ptr_eq(&RulesStore::at(&dir), &RulesStore::at(&dir)));
    let other = temp("shared-other");
    assert!(!Arc::ptr_eq(&RulesStore::at(&dir), &RulesStore::at(&other)));
}

#[test]
fn writes_leave_no_temp_files() {
    let dir = temp("tmp");
    let store = RulesStore::at(&dir);
    assert_eq!(store.put_if("/a", ProjectRules::default(), OFF), Ok(true));
    assert_eq!(store.put_if("/b", ProjectRules::default(), OFF), Ok(true));
    let names: Vec<String> = std::fs::read_dir(dir.join("checks"))
        .expect("dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["rules.json".to_string()]);
}

#[test]
fn concurrent_writers_keep_every_row() {
    let dir = temp("threads");
    let handles: Vec<_> = (0..8)
        .map(|n| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                RulesStore::at(&dir).put_if(&format!("/p{n}"), ProjectRules::default(), OFF)
            })
        })
        .collect();
    for handle in handles {
        assert_eq!(handle.join().expect("thread"), Ok(true));
    }
    assert_eq!(RulesStore::at(&dir).all().map(|rows| rows.len()), Ok(8));
}

#[test]
fn a_damaged_file_refuses_writes_and_is_kept() {
    let dir = temp("broken");
    std::fs::create_dir_all(dir.join("checks")).expect("dir");
    std::fs::write(dir.join(FILE), "{not json").expect("write");
    let store = RulesStore::at(&dir);
    assert!(store.get("/p").is_err());
    let refused = store.put_if("/p", ProjectRules::default(), OFF);
    assert!(refused.is_err_and(|e| e.starts_with(BROKEN)));
    assert_eq!(
        std::fs::read_to_string(dir.join(FILE)).expect("kept"),
        "{not json"
    );
    assert!(!store.logs("/p"));
    assert!(!store.logs("acme/site"));
    assert!(!store.logs("site"));
}

#[test]
fn a_damaged_file_marks_only_the_corrections_row() {
    let inputs = Inputs {
        gate_on: true,
        mistakes_broken: true,
        ..Inputs::default()
    };
    let registry = Registry::standard();
    let all = rows(&inputs, &registry);
    let broken: Vec<Rule> = all.iter().filter(|r| r.broken).map(|r| r.rule).collect();
    assert_eq!(broken, vec![Rule::Corrections]);
    assert!(!inputs.on(Rule::Corrections));
    assert!(inputs.on(Rule::Proven));
    let value = serde_json::to_value(&all).expect("json");
    assert_eq!(value[4]["broken"], true);
    assert_eq!(value[0]["broken"], false);
}

#[test]
fn repo_slugs_match_in_any_case() {
    let dir = temp("slug-case");
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join(".git")).expect("git");
    std::fs::write(
        repo.join(".git/config"),
        "[remote \"origin\"]\n\turl = git@github.com:Acme/Site.git\n",
    )
    .expect("config");
    let store = RulesStore::at(&dir);
    let key = root_key(&repo.display().to_string()).expect("key");
    assert_eq!(store.put_if(&key, ProjectRules::default(), OFF), Ok(true));
    assert!(!store.logs("acme/site"));
    assert!(!store.logs("ACME/SITE"));
    assert!(!store.logs("Acme/Site"));
    assert!(store.logs("acme/other"));
}

#[test]
fn the_store_is_keyed_by_the_canonical_data_folder() {
    let dir = temp("canonical");
    std::fs::create_dir_all(dir.join("sub")).expect("sub");
    let roundabout = dir.join("sub").join("..");
    assert!(Arc::ptr_eq(
        &RulesStore::at(&dir),
        &RulesStore::at(&roundabout)
    ));
    let canonical = std::fs::canonicalize(&dir).expect("canonical");
    assert!(Arc::ptr_eq(
        &RulesStore::at(&dir),
        &RulesStore::at(&canonical)
    ));
    let store = RulesStore::at(&roundabout);
    assert_eq!(store.put_if("/p", ProjectRules::default(), OFF), Ok(true));
    assert!(canonical.join(FILE).is_file());
}

#[test]
fn root_keys_are_canonical_repo_roots() {
    let dir = temp("roots");
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join(".git")).expect("git");
    std::fs::create_dir_all(repo.join("src/deep")).expect("src");
    let root = std::fs::canonicalize(&repo).expect("canonical");
    let want = Some(root.display().to_string());
    assert_eq!(root_key(&repo.join("src/deep").display().to_string()), want);
    assert_eq!(root_key(&format!("{}/", repo.display())), want);
    assert_eq!(root_key("owner/name"), None);
}

#[test]
fn logs_match_a_folder_or_its_repo() {
    let dir = temp("logs");
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join(".git")).expect("git");
    std::fs::write(
        repo.join(".git/config"),
        "[remote \"origin\"]\n\turl = git@github.com:acme/site.git\n",
    )
    .expect("config");
    std::fs::create_dir_all(repo.join("sub")).expect("sub");
    let store = RulesStore::at(&dir);
    let key = root_key(&repo.display().to_string()).expect("key");
    assert!(store.logs(&key));
    assert_eq!(store.put_if(&key, ProjectRules::default(), OFF), Ok(true));
    assert!(!store.logs(&repo.join("sub").display().to_string()));
    assert!(!store.logs("acme/site"));
    assert!(store.logs("acme/other"));
    assert!(store.logs("site"));
}

#[test]
fn keys_replay_the_first_reply() {
    let dir = temp("keys");
    let store = RulesStore::at(&dir);
    let request = serde_json::json!({"rule": "proven", "on": true});
    assert_eq!(store.replayed("s1", "k", &request), Replay::New);
    store.remember(
        "s1",
        "k",
        &request,
        &serde_json::json!({"state": "applied"}),
    );
    assert_eq!(
        store.replayed("s1", "k", &request),
        Replay::Same(serde_json::json!({"state": "applied"}))
    );
    let other = serde_json::json!({"rule": "proven", "on": false});
    assert_eq!(store.replayed("s1", "k", &other), Replay::Reused);
    assert_eq!(store.replayed("s2", "k", &request), Replay::New);
}
