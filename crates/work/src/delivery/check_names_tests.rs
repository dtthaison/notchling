use super::check_names::*;
use super::config::{self, Config};
use notchling_engine::sessions::testutil::TempDir;
use std::path::Path;

const CI: &str = r#"name: ci
on:
  pull_request:
  push:
    branches: [main]

jobs:
  # the project's rules
  guard:
    runs-on: ubuntu-latest
    steps:
      - name: not a job
        run: |
          name: also not a job
  tests:
    strategy:
      matrix:
        os: [linux, mac]
    steps:
      - run: cargo test
  shown:
    name: "unit: tests # all"   # what GitHub shows
  build:
    name: build (${{ matrix.os }})
  call:
    uses: ./.github/workflows/inner.yml
"#;

const TRAIN_ONLY: &str = "on: [merge_group]\njobs:\n  'lint':\n    steps: []\n";
const PUSH_ONLY: &str = "on: push\njobs:\n  deploy:\n    runs-on: x\n";

fn job(id: &str, name: Option<&str>, matrix: bool, uses: bool) -> Job {
    Job {
        id: id.to_string(),
        name: name.map(str::to_string),
        matrix,
        uses,
    }
}

fn config_with(pr: &[&str], train: &[&str], repro: &str) -> Config {
    let mut config = Config::defaults();
    config.checks.pr = pr.iter().map(|s| s.to_string()).collect();
    config.checks.train = train.iter().map(|s| s.to_string()).collect();
    config.bug_repro.check = repro.to_string();
    config
}

fn names(list: &[Unknown]) -> Vec<(&str, &str, Origin)> {
    list.iter()
        .map(|u| (u.name.as_str(), u.field, u.from))
        .collect()
}

#[test]
fn reads_jobs_names_matrices_calls_and_triggers() {
    let workflow = parse("ci.yml", CI).expect("parsed");
    assert_eq!(workflow.events, vec!["pull_request", "push"]);
    assert_eq!(
        workflow.filters,
        vec![filter("push", "branches", &["main"])]
    );
    assert_eq!(
        workflow.jobs,
        vec![
            job("guard", None, false, false),
            job("tests", None, true, false),
            job("shown", Some("unit: tests # all"), false, false),
            job("build", Some("build (${{ matrix.os }})"), false, false),
            job("call", None, false, true),
        ]
    );
    let lint = parse("t.yml", TRAIN_ONLY).expect("parsed");
    assert_eq!(lint.events, vec!["merge_group"]);
    assert_eq!(lint.jobs, vec![job("lint", None, false, false)]);
    assert_eq!(
        parse("p.yml", PUSH_ONLY).expect("parsed").events,
        vec!["push"]
    );
}

#[test]
fn crlf_lines_read_the_same() {
    let crlf = CI.replace('\n', "\r\n");
    assert_eq!(parse("ci.yml", &crlf), parse("ci.yml", CI));
}

#[test]
fn what_it_cannot_read_is_refused_not_guessed() {
    let cases = [
        "on: pull_request\njobs: {guard: {runs-on: x}}\n",
        "on: pull_request\njobs:\n  guard: {runs-on: x}\n",
        "on: pull_request\njobs:\n  guard:\n    name: |\n      guard\n",
        "on: pull_request\njobs:\n  guard:\n    name: \"say \\\"hi\\\"\"\n",
        "on: pull_request\njobs:\n  guard:\n    name: 'it''s'\n",
        "on: {pull_request: {}}\njobs:\n  guard:\n    runs-on: x\n",
        "on:\n  pull_request: { paths: [x] }\njobs:\n  guard:\n    runs-on: x\n",
    ];
    for text in cases {
        assert_eq!(parse("odd.yml", text), Err("odd.yml".to_string()), "{text}");
    }
}

#[test]
fn a_job_reports_what_github_shows() {
    let plain = job("guard", None, false, false);
    assert!(reports(&plain, "guard"));
    assert!(!reports(&plain, "guard (linux)"));
    let matrix = job("tests", None, true, false);
    assert!(reports(&matrix, "tests (linux)"));
    assert!(!reports(&matrix, "tests"));
    let named_matrix = job("tests", Some("unit tests"), true, false);
    assert!(reports(&named_matrix, "unit tests (linux, 1)"));
    assert!(!reports(&named_matrix, "unit tests"));
    let call = job("call", None, false, true);
    assert!(reports(&call, "call / inner"));
    assert!(!reports(&call, "call"));
    let expression = job("build", Some("build (${{ matrix.os }})"), false, false);
    assert!(reports(&expression, "build (linux)"));
    assert!(!reports(&expression, "builder"));
    let bare = job("x", Some("${{ matrix.os }}"), false, false);
    assert!(!reports(&bare, "linux"));
}

#[test]
fn lists_names_no_workflow_reports_on_the_right_trigger_with_their_origin() {
    let dir = TempDir::new("check-names");
    dir.write(".github/workflows/ci.yml", CI);
    dir.write(".github/workflows/train.yaml", TRAIN_ONLY);
    dir.write(".github/workflows/push.yml", PUSH_ONLY);
    dir.write(
        ".github/workflows/notes.txt",
        "on: pull_request\njobs:\n  hidden:\n",
    );
    let Scan::Read(workflows) = scan(dir.root()) else {
        panic!("workflows read");
    };
    let config = config_with(
        &["guard", "rust-affected", "lint", "deploy", "shared"],
        &["tests (mac)", "lint", "delivery-gate", "hidden"],
        "repro",
    );
    let sets = ["fast-check".to_string(), "shared".to_string()];
    let found = unknown(&config, &workflows, &sets, &[], "main");
    assert!(found.unsure.is_empty(), "{found:?}");
    assert_eq!(
        names(&found.unknown),
        vec![
            ("rust-affected", PR, Origin::Delivery),
            ("lint", PR, Origin::Delivery),
            ("deploy", PR, Origin::Delivery),
            ("shared", PR, Origin::Delivery),
            ("shared", PR, Origin::Checks),
            ("fast-check", PR, Origin::Checks),
            ("hidden", TRAIN, Origin::Delivery),
            ("repro", REPRO, Origin::Delivery),
        ]
    );
}

#[test]
fn a_workflow_it_cannot_read_makes_the_scan_unparsable() {
    let dir = TempDir::new("check-names-odd");
    dir.write(".github/workflows/ci.yml", CI);
    dir.write(".github/workflows/odd.yml", "on: push\njobs: {a: {}}\n");
    assert_eq!(
        scan(dir.root()),
        Scan::Unparsable(".github/workflows/odd.yml".to_string())
    );
}

#[test]
fn no_workflows_folder_means_no_name_is_reported() {
    let dir = TempDir::new("check-names-empty");
    assert_eq!(scan(dir.root()), Scan::Read(Vec::new()));
}

#[test]
fn the_cache_rereads_only_when_a_file_changes() {
    let dir = TempDir::new("check-names-cache");
    let path = dir.write(".github/workflows/ci.yml", PUSH_ONLY);
    let cache = Cache::new();
    let first = cache.scan(dir.root());
    let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
    let same_size = PUSH_ONLY.replace("deploy", "deplox");
    std::fs::write(&path, &same_size).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(stamp).unwrap();
    drop(file);
    assert_eq!(cache.scan(dir.root()), first);
    std::fs::write(&path, format!("{same_size}\n")).unwrap();
    assert_ne!(cache.scan(dir.root()), first);
}

#[test]
fn a_dynamic_name_needs_its_prefix_suffix_and_a_middle() {
    let both = job("b", Some("build (${{ matrix.os }}) fast"), false, false);
    assert!(reports(&both, "build (linux) fast"));
    assert!(!reports(&both, "build (linux) slow"));
    assert!(!reports(&both, "build () fast"));
    assert!(!reports(&both, "build (linux)"));
    let suffix_only = job("s", Some("${{ matrix.os }}-tests"), false, false);
    assert!(reports(&suffix_only, "linux-tests"));
    assert!(!reports(&suffix_only, "-tests"));
}

#[test]
fn a_strategy_from_an_expression_is_a_matrix() {
    let text = "on: pull_request\njobs:\n  tests:\n    strategy: ${{ fromJSON(needs.plan.outputs.matrix) }}\n";
    let workflow = parse("m.yml", text).expect("parsed");
    assert_eq!(workflow.jobs, vec![job("tests", None, true, false)]);
}

const FILTERED: &str = "on:\n  pull_request:\n    paths:\n      - crates/**\n  merge_group:\n  push:\njobs:\n  only-rust:\n    runs-on: x\n";

fn filter(event: &str, key: &str, values: &[&str]) -> Filter {
    Filter {
        event: event.to_string(),
        key: key.to_string(),
        values: values.iter().map(|v| v.to_string()).collect(),
    }
}

fn found_for(text: &str, pr: &[&str]) -> Found {
    let workflow = parse(".github/workflows/f.yml", text).expect("parsed");
    let config = config_with(pr, &[], "delivery-gate");
    unknown(&config, std::slice::from_ref(&workflow), &[], &[], "main")
}

fn filtered(key: &str) -> Unverifiable {
    Unverifiable::FilteredTrigger {
        file: ".github/workflows/f.yml".into(),
        filter: key.into(),
    }
}

#[test]
fn a_filtered_trigger_makes_its_names_unverifiable() {
    let workflow = parse(".github/workflows/f.yml", FILTERED).expect("parsed");
    assert_eq!(workflow.events, vec!["pull_request", "merge_group", "push"]);
    assert_eq!(
        workflow.filters,
        vec![filter("pull_request", "paths", &["crates/**"])]
    );
    let found = found_for(FILTERED, &["only-rust"]);
    assert!(found.unknown.is_empty(), "{found:?}");
    assert_eq!(
        found.unsure,
        vec![Unsure {
            name: "only-rust".into(),
            field: PR,
            from: Origin::Delivery,
            why: filtered("paths"),
        }]
    );
    let train = config_with(&[], &["only-rust"], "delivery-gate");
    assert_eq!(
        unknown(&train, std::slice::from_ref(&workflow), &[], &[], "main"),
        Found::default()
    );
}

#[test]
fn branch_filters_that_keep_the_default_branch_are_fine() {
    let with = |key: &str, values: &str| {
        let text = format!(
            "on:\n  pull_request:\n    {key}: {values}\njobs:\n  only-rust:\n    runs-on: x\n"
        );
        found_for(&text, &["only-rust"])
    };
    assert_eq!(with("branches", "[main]"), Found::default());
    assert_eq!(with("branches", "['ma*', release/**]"), Found::default());
    assert_eq!(with("branches-ignore", "[release/*]"), Found::default());
    assert_eq!(
        with("branches", "[release/*]").unsure[0].why,
        filtered("branches")
    );
    assert_eq!(
        with("branches", "['ma?n']").unsure[0].why,
        filtered("branches")
    );
    assert_eq!(
        with("branches", "[main, '!main']").unsure[0].why,
        filtered("branches")
    );
    assert_eq!(
        with("branches-ignore", "['*']").unsure[0].why,
        filtered("branches-ignore")
    );
    assert_eq!(
        with("paths-ignore", "[docs/**]").unsure[0].why,
        filtered("paths-ignore")
    );
    let block = "on:\n  pull_request:\n    branches:\n    - main\n    - dev\njobs:\n  only-rust:\n    runs-on: x\n";
    assert_eq!(
        parse("b.yml", block).expect("parsed").filters,
        vec![filter("pull_request", "branches", &["main", "dev"])]
    );
    assert_eq!(found_for(block, &["only-rust"]), Found::default());
    assert!(glob("release/**", "release/a/b"));
    assert!(!glob("release/*", "release/a/b"));
    assert!(glob("ma?n", "main"));
}

#[test]
fn activity_types_skip_runs_unless_they_keep_every_push() {
    let with = |event: &str, types: &str| {
        let text =
            format!("on:\n  {event}:\n    types: {types}\njobs:\n  only-rust:\n    runs-on: x\n");
        let workflow = parse(".github/workflows/f.yml", &text).expect("parsed");
        let config = config_with(&["only-rust"], &["only-rust"], "delivery-gate");
        unknown(&config, std::slice::from_ref(&workflow), &[], &[], "main")
    };
    assert_eq!(
        with("pull_request", "[opened, synchronize, reopened, labeled]"),
        Found::default()
    );
    let narrow = with("pull_request", "[opened]");
    assert_eq!(narrow.unsure.len(), 2, "{narrow:?}");
    assert_eq!(narrow.unsure[0].why, filtered("types"));
    let group = with("merge_group", "[checks_requested]");
    assert_eq!(group.unknown.len(), 1, "{group:?}");
    assert_eq!(group.unknown[0].field, PR);
    assert!(group.unsure.is_empty(), "{group:?}");
    let odd_group = with("merge_group", "[destroyed]");
    assert_eq!(odd_group.unsure[0].field, TRAIN);
    assert_eq!(odd_group.unsure[0].why, filtered("types"));
}

#[test]
fn one_filtered_name_does_not_hide_the_unknown_ones() {
    let found = found_for(FILTERED, &["only-rust", "rust-affected"]);
    assert_eq!(
        names(&found.unknown),
        vec![("rust-affected", PR, Origin::Delivery)]
    );
    assert_eq!(found.unsure.len(), 1, "{found:?}");
    assert_eq!(found.unsure[0].name, "only-rust");
}

#[test]
fn this_repository_lacks_only_the_repro_check() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let text = std::fs::read_to_string(root.join(".notchling").join("delivery.json"))
        .expect("the repository's delivery.json");
    let config = config::parse(&text).expect("a valid delivery.json");
    let Scan::Read(workflows) = scan(&root) else {
        panic!("the repository's workflows read");
    };
    let found = unknown(&config, &workflows, &[], &[], "main");
    assert!(found.unsure.is_empty(), "{found:?}");
    assert_eq!(
        names(&found.unknown),
        vec![("repro", REPRO, Origin::Delivery)]
    );
}
