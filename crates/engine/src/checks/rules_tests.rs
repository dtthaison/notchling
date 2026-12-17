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
    let off = Inputs::default();
    assert!(Rule::ALL.iter().all(|r| !off.on(*r)));
    let on = Inputs {
        gate_on: true,
        reviewer: Some("active".into()),
        verifier: Some("review_only".into()),
        doors: true,
        mistakes: None,
    };
    assert!(Rule::ALL.iter().all(|r| on.on(*r)));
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
fn the_mistake_log_follows_the_gate_until_set() {
    assert!(mistakes_on(true, None));
    assert!(!mistakes_on(false, None));
    assert!(!mistakes_on(true, Some(false)));
    assert!(mistakes_on(false, Some(true)));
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

#[test]
fn the_store_compares_and_sets() {
    let dir = temp("store");
    let store = RulesStore::new(&dir);
    assert_eq!(store.get("/p"), ProjectRules::default());
    let off = ProjectRules {
        mistakes: Some(false),
    };
    assert_eq!(store.put_if("/p", ProjectRules::default(), off), Ok(true));
    assert_eq!(store.get("/p"), off);
    assert_eq!(store.put_if("/p", ProjectRules::default(), off), Ok(false));
    assert_eq!(store.put_if("/p", off, ProjectRules::default()), Ok(true));
    assert!(!dir.join(FILE).exists() || store.get("/p") == ProjectRules::default());
}
