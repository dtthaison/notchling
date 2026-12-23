use super::spec::{
    clean_path, Kind, Plan, PlanInput, Size, Spec, SpecError, Tracked, MAX_GOAL, MAX_LINE,
};
use super::zone::ZoneSet;
use serde_json::{json, Value};

const ZONES: &str = include_str!("../../tests/fixtures/bots/zones.json");
const SHA: &str = "b5e0debb5d5ad03d3748f75918651a9a789b19d72065eed4694be59fb6e1a933";

fn tracked() -> Tracked {
    Tracked::from_files([
        "crates/app/src/inbox/view.rs",
        "crates/app/src/inbox/row.rs",
        "crates/transcript/src/reply/plan.rs",
        "docs/notes/inbox.md",
        "docs/chat-design.md",
        "apps/flutter/test/chat/chat_test.dart",
    ])
}

fn good() -> Value {
    json!({"v": 1, "goal": "Show the count in the row", "kind": "bug",
        "where": ["crates/app/src/inbox/view.rs"], "adds": ["crates/app/src/inbox/count.rs"],
        "doneWhen": ["A test fails on main and passes here"], "agentPath": "notchling inbox list --json",
        "outOfScope": ["The phone"], "size": "S", "split": []})
}

fn with(key: &str, value: Value) -> Value {
    let mut v = good();
    v[key] = value;
    v
}

fn parse(v: &Value) -> Result<Spec, SpecError> {
    Spec::parse(v, &tracked())
}

fn lines(n: usize, len: usize) -> Value {
    json!((0..n).map(|_| "x".repeat(len)).collect::<Vec<_>>())
}

fn part(title: &str) -> Value {
    json!({"title": title, "why": "a reason", "where": ["docs/notes/inbox.md"], "size": "S"})
}

fn big(n: usize) -> Value {
    let mut v = with("size", json!("L"));
    v["split"] = json!((0..n)
        .map(|i| part(&format!("Part {i}")))
        .collect::<Vec<_>>());
    v
}

#[test]
fn a_good_spec_parses_in_full() {
    let spec = parse(&good()).unwrap();
    assert_eq!(spec.goal, "Show the count in the row");
    assert_eq!(spec.kind, Kind::Bug);
    assert_eq!(spec.size, Size::S);
    assert_eq!(spec.where_, vec!["crates/app/src/inbox/view.rs"]);
    assert_eq!(spec.adds, vec!["crates/app/src/inbox/count.rs"]);
    assert_eq!(spec.agent_path, "notchling inbox list --json");
    assert!(!spec.has_parts());
}

#[test]
fn the_goal_has_a_limit_and_a_floor() {
    assert!(parse(&with("goal", json!("g".repeat(MAX_GOAL)))).is_ok());
    assert_eq!(
        parse(&with("goal", json!("g".repeat(MAX_GOAL + 1)))),
        Err(SpecError::Goal)
    );
    assert_eq!(parse(&with("goal", json!("  "))), Err(SpecError::Goal));
    assert_eq!(parse(&with("goal", json!(4))), Err(SpecError::Goal));
    assert_eq!(parse(&with("goal", json!("a\nb"))), Err(SpecError::Goal));
}

#[test]
fn the_version_and_shape_are_checked() {
    assert_eq!(parse(&with("v", json!(2))), Err(SpecError::Version));
    assert_eq!(parse(&with("v", json!("1"))), Err(SpecError::Version));
    assert_eq!(parse(&json!([1])), Err(SpecError::Shape));
    let mut missing = good();
    missing.as_object_mut().unwrap().remove("v");
    assert_eq!(parse(&missing), Err(SpecError::Version));
}

#[test]
fn the_kind_must_be_known() {
    for kind in ["feature", "refactor", "docs"] {
        assert!(parse(&with("kind", json!(kind))).is_ok(), "{kind}");
    }
    assert_eq!(parse(&with("kind", json!("chore"))), Err(SpecError::Kind));
    assert_eq!(parse(&with("kind", json!(1))), Err(SpecError::Kind));
}

#[test]
fn where_takes_one_to_twenty_tracked_paths() {
    assert_eq!(parse(&with("where", json!([]))), Err(SpecError::Where));
    assert_eq!(
        parse(&with("where", json!(["crates/app/src/inbox/missing.rs"]))),
        Err(SpecError::Where)
    );
    assert_eq!(parse(&with("where", json!("x"))), Err(SpecError::Where));
    let twenty_one: Vec<String> = (0..21).map(|i| format!("docs/n{i}.md")).collect();
    assert_eq!(
        parse(&with("where", json!(twenty_one))),
        Err(SpecError::Where)
    );
}

#[test]
fn where_takes_twenty_when_they_are_tracked() {
    let names: Vec<String> = (0..20).map(|i| format!("docs/n{i}.md")).collect();
    let many = Tracked::from_files(names.iter().map(String::as_str));
    assert!(Spec::parse(&with("where", json!(names)), &many).is_ok());
}

#[test]
fn a_folder_counts_as_tracked_and_a_file_twice_is_one() {
    let v = with(
        "where",
        json!([
            "crates/app/src/inbox/",
            "crates/app/src/inbox",
            "docs/notes/inbox.md"
        ]),
    );
    let spec = parse(&v).unwrap();
    assert_eq!(
        spec.where_,
        vec!["crates/app/src/inbox", "docs/notes/inbox.md"]
    );
}

#[test]
fn paths_must_be_clean_and_relative() {
    for bad in [
        "/etc/passwd",
        "../x",
        "docs/../x",
        "docs//x",
        "./docs/a.md",
        "docs\\a.md",
        "",
        "docs/a\u{0}.md",
    ] {
        assert!(clean_path(bad).is_none(), "{bad:?}");
        assert_eq!(
            parse(&with("where", json!([bad]))),
            Err(SpecError::Where),
            "{bad:?}"
        );
    }
    assert!(clean_path(&"a/".repeat(200)).is_none());
}

#[test]
fn adds_must_not_exist_yet() {
    assert_eq!(
        parse(&with("adds", json!(["crates/app/src/inbox/view.rs"]))),
        Err(SpecError::Adds)
    );
    assert_eq!(
        parse(&with("adds", json!(["crates/app/src/inbox"]))),
        Err(SpecError::Adds)
    );
    assert!(parse(&with("adds", json!([]))).is_ok());
    let mut none = good();
    none.as_object_mut().unwrap().remove("adds");
    assert!(parse(&none).is_ok());
    assert_eq!(parse(&with("adds", json!(["../x"]))), Err(SpecError::Adds));
}

#[test]
fn done_when_takes_one_to_eight_lines_of_two_hundred() {
    assert_eq!(
        parse(&with("doneWhen", json!([]))),
        Err(SpecError::DoneWhen)
    );
    assert!(parse(&with("doneWhen", lines(8, MAX_LINE))).is_ok());
    assert_eq!(
        parse(&with("doneWhen", lines(9, 5))),
        Err(SpecError::DoneWhen)
    );
    assert_eq!(
        parse(&with("doneWhen", lines(1, MAX_LINE + 1))),
        Err(SpecError::DoneWhen)
    );
    assert_eq!(
        parse(&with("doneWhen", json!([""]))),
        Err(SpecError::DoneWhen)
    );
}

#[test]
fn agent_path_is_a_short_line_and_may_be_empty() {
    assert!(parse(&with("agentPath", json!("x".repeat(MAX_LINE)))).is_ok());
    assert_eq!(
        parse(&with("agentPath", json!("x".repeat(MAX_LINE + 1)))),
        Err(SpecError::AgentPath)
    );
    assert!(parse(&with("agentPath", json!(""))).is_ok());
    let mut none = good();
    none.as_object_mut().unwrap().remove("agentPath");
    assert_eq!(parse(&none).unwrap().agent_path, "");
}

#[test]
fn out_of_scope_takes_up_to_eight_lines() {
    assert!(parse(&with("outOfScope", json!([]))).is_ok());
    assert!(parse(&with("outOfScope", lines(8, MAX_LINE))).is_ok());
    assert_eq!(
        parse(&with("outOfScope", lines(9, 5))),
        Err(SpecError::OutOfScope)
    );
    assert_eq!(
        parse(&with("outOfScope", lines(1, MAX_LINE + 1))),
        Err(SpecError::OutOfScope)
    );
}

#[test]
fn size_is_s_m_or_l() {
    for size in ["S", "M", "L"] {
        assert!(parse(&with("size", json!(size))).is_ok(), "{size}");
    }
    assert_eq!(parse(&with("size", json!("XL"))), Err(SpecError::Size));
    assert_eq!(parse(&with("size", json!("s"))), Err(SpecError::Size));
}

#[test]
fn a_split_is_two_to_six_parts_and_only_with_l() {
    assert_eq!(parse(&big(1)), Err(SpecError::Split));
    assert_eq!(parse(&big(7)), Err(SpecError::Split));
    for n in [2, 6] {
        let spec = parse(&big(n)).unwrap();
        assert_eq!(spec.split.len(), n);
        assert!(spec.has_parts());
    }
    let mut small = big(2);
    small["size"] = json!("M");
    assert_eq!(parse(&small), Err(SpecError::Split));
}

#[test]
fn a_part_needs_a_title_tracked_paths_and_a_small_size() {
    let mut v = big(2);
    v["split"][0]["title"] = json!("");
    assert_eq!(parse(&v), Err(SpecError::Split));
    let mut v = big(2);
    v["split"][0]["where"] = json!(["nope.rs"]);
    assert_eq!(parse(&v), Err(SpecError::Split));
    let mut v = big(2);
    v["split"][0]["where"] = json!([]);
    assert_eq!(parse(&v), Err(SpecError::Split));
    let mut v = big(2);
    v["split"][0]["size"] = json!("L");
    assert_eq!(parse(&v), Err(SpecError::Split));
    let mut v = big(2);
    v["split"][0]["title"] = json!("t".repeat(121));
    assert_eq!(parse(&v), Err(SpecError::Split));
    let mut v = big(2);
    v["split"] = json!("two");
    assert_eq!(parse(&v), Err(SpecError::Split));
}

#[test]
fn the_whole_spec_has_a_size_limit() {
    let mut v = good();
    v["extra"] = json!("x".repeat(33 * 1024));
    assert_eq!(parse(&v), Err(SpecError::TooBig));
}

#[test]
fn fields_the_model_should_not_set_are_ignored() {
    let mut v = good();
    v["protected"] = json!([]);
    v["outside"] = json!(false);
    v["issue"] = json!({"number": 1, "sha256": "x"});
    v["output"] = json!("o-1");
    let spec = parse(&v).unwrap();
    assert_eq!(spec.to_json(), parse(&good()).unwrap().to_json());
    assert!(spec.to_json().get("protected").is_none());
}

#[test]
fn the_hash_follows_the_spec_and_nothing_else() {
    let a = parse(&good()).unwrap();
    let b = parse(&with("goal", json!("Another goal"))).unwrap();
    assert_eq!(a.hash(), parse(&good()).unwrap().hash());
    assert_ne!(a.hash(), b.hash());
    assert_eq!(a.hash().len(), 64);
}

fn plan_for(v: &Value, author: &str, zones: Option<&ZoneSet>) -> Plan {
    let tracked = tracked();
    let spec = Spec::parse(v, &tracked).unwrap();
    Plan::build(
        spec,
        &PlanInput {
            zones,
            tracked: &tracked,
            issue_number: 5,
            issue_sha256: SHA,
            author,
            maintainer: "dtthaison",
        },
    )
}

#[test]
fn protected_follows_the_zone_file() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let p = plan_for(&good(), "dtthaison", Some(&z));
    assert!(!p.is_protected());
    assert!(!p.outside);
    let v = with("where", json!(["crates/transcript/src/reply/plan.rs"]));
    let p = plan_for(&v, "dtthaison", Some(&z));
    assert_eq!(p.protected, vec!["crates/transcript/src/reply/plan.rs"]);
}

#[test]
fn a_folder_in_where_is_protected_when_any_file_in_it_is() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let v = with("where", json!(["crates"]));
    let p = plan_for(&v, "dtthaison", Some(&z));
    assert_eq!(p.protected, vec!["crates/transcript/src/reply/plan.rs"]);
}

#[test]
fn a_part_s_paths_count_for_protected() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let mut v = big(2);
    v["split"][1]["where"] = json!(["crates/transcript/src/reply/plan.rs"]);
    let p = plan_for(&v, "dtthaison", Some(&z));
    assert_eq!(
        p.protected,
        vec!["docs/notes/inbox.md", "crates/transcript/src/reply/plan.rs"]
    );
}

#[test]
fn a_new_file_in_a_protected_place_is_protected() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let v = with("adds", json!(["docs/rules2/new.md", "AGENTS.md"]));
    let p = plan_for(&v, "dtthaison", Some(&z));
    assert_eq!(p.protected, vec!["AGENTS.md"]);
}

#[test]
fn a_missing_zone_file_protects_every_path() {
    let p = plan_for(&good(), "dtthaison", None);
    assert_eq!(
        p.protected,
        vec![
            "crates/app/src/inbox/view.rs",
            "crates/app/src/inbox/count.rs"
        ]
    );
}

#[test]
fn an_issue_by_someone_else_is_outside() {
    let z = ZoneSet::parse(ZONES).unwrap();
    assert!(plan_for(&good(), "stranger", Some(&z)).outside);
    assert!(!plan_for(&good(), "DTThaison", Some(&z)).outside);
}

#[test]
fn the_json_of_a_plan_carries_what_code_added() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let mut p = plan_for(&good(), "stranger", Some(&z));
    let json = p.to_json();
    assert_eq!(json["issue"]["number"], 5);
    assert_eq!(json["issue"]["sha256"], SHA);
    assert_eq!(json["outside"], true);
    assert_eq!(json["protected"], json!([]));
    assert!(json.get("output").is_none());
    p.output = Some("o-3".into());
    assert_eq!(p.to_json()["output"], "o-3");
}

#[test]
fn the_markdown_has_fixed_headings_and_flags() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let v = with("where", json!(["crates/transcript/src/reply/plan.rs"]));
    let md = plan_for(&v, "stranger", Some(&z)).markdown();
    for heading in [
        "# Plan for issue #5",
        "## Goal",
        "## Where",
        "## Adds",
        "## Outside the safe zone",
        "## Done when",
        "## Agent path",
        "## Out of scope",
    ] {
        assert!(md.contains(heading), "{heading}");
    }
    assert!(md.contains("not written by the maintainer"));
    assert!(md.contains("- [ ] A test fails on main and passes here"));
    assert!(!md.contains("## Split"));
}

#[test]
fn the_markdown_of_a_split_lists_the_parts() {
    let z = ZoneSet::parse(ZONES).unwrap();
    let md = plan_for(&big(2), "dtthaison", Some(&z)).markdown();
    assert!(md.contains("## Split"));
    assert!(md.contains("1. Part 0 (S): a reason"));
    assert!(md.contains("2. Part 1 (S): a reason"));
}

#[test]
fn only_so_many_protected_paths_are_shown() {
    let names: Vec<String> = (0..80)
        .map(|i| format!("crates/transcript/src/reply/f{i}.rs"))
        .collect();
    let tracked = Tracked::from_files(names.iter().map(String::as_str));
    let v = with("where", json!(["crates/transcript/src/reply"]));
    let spec = Spec::parse(&v, &tracked).unwrap();
    let z = ZoneSet::parse(ZONES).unwrap();
    let p = Plan::build(
        spec,
        &PlanInput {
            zones: Some(&z),
            tracked: &tracked,
            issue_number: 5,
            issue_sha256: SHA,
            author: "dtthaison",
            maintainer: "dtthaison",
        },
    );
    assert_eq!(p.protected.len(), 80);
    assert_eq!(p.shown_protected().len(), 50);
}

#[test]
fn bidi_and_invisible_characters_are_stripped_from_lines() {
    let spec = parse(&with(
        "goal",
        json!("Show\u{202e} the\u{200b} count\u{feff}"),
    ))
    .unwrap();
    assert_eq!(spec.goal, "Show the count");
    let spec = parse(&with("doneWhen", json!(["A\u{2066}test\u{e0041} passes"]))).unwrap();
    assert_eq!(spec.done_when, vec!["Atest passes"]);
}

#[test]
fn a_line_of_only_invisible_characters_is_empty() {
    assert!(parse(&with("goal", json!("\u{200b}\u{202e}"))).is_err());
}

#[test]
fn a_path_with_invisible_characters_is_refused() {
    assert_eq!(clean_path("crates/app/src/\u{202e}inbox/view.rs"), None);
}
