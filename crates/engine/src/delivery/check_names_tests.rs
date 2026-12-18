use super::check_names::*;
use super::config::{self, Config};
use crate::sessions::testutil::TempDir;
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
    name: "unit tests"   # what GitHub shows
    strategy:
      matrix:
        os: [linux, mac]
    steps:
      - run: cargo test
  build:
    name: build (${{ matrix.os }})
    runs-on: ${{ matrix.os }}
"#;

const OTHER: &str = "jobs:\n  'lint':\n    steps: []\nenv:\n  name: not-a-job\n";

fn job(id: &str, name: Option<&str>) -> Job {
    Job {
        id: id.to_string(),
        name: name.map(str::to_string),
    }
}

fn config_with(pr: &[&str], train: &[&str], repro: &str) -> Config {
    let mut config = Config::defaults();
    config.checks.pr = pr.iter().map(|s| s.to_string()).collect();
    config.checks.train = train.iter().map(|s| s.to_string()).collect();
    config.bug_repro.check = repro.to_string();
    config
}

#[test]
fn reads_each_jobs_id_and_shown_name() {
    assert_eq!(
        jobs_in(CI),
        vec![
            job("guard", None),
            job("tests", Some("unit tests")),
            job("build", Some("build (${{ matrix.os }})")),
        ]
    );
    assert_eq!(jobs_in(OTHER), vec![job("lint", None)]);
    assert!(jobs_in("name: x\non: push\n").is_empty());
}

#[test]
fn a_job_reports_its_name_its_matrix_rows_and_called_workflows() {
    let tests = job("tests", Some("unit tests"));
    assert!(reports(&tests, "unit tests"));
    assert!(reports(&tests, "unit tests (linux)"));
    assert!(reports(&tests, "unit tests / inner"));
    assert!(!reports(&tests, "tests"));
    assert!(!reports(&tests, "unit"));
    assert!(!reports(&tests, "unit tests-x"));
    let build = job("build", Some("build (${{ matrix.os }})"));
    assert!(reports(&build, "build (linux)"));
    assert!(!reports(&build, "builder"));
    let bare = job("x", Some("${{ matrix.os }}"));
    assert!(!reports(&bare, "linux"));
}

#[test]
fn lists_every_required_name_no_workflow_reports() {
    let dir = TempDir::new("check-names");
    dir.write(".github/workflows/ci.yml", CI);
    dir.write(".github/workflows/other.yaml", OTHER);
    dir.write(".github/workflows/notes.txt", "jobs:\n  hidden:\n");
    let jobs = reported_in(dir.root()).expect("workflows read");
    let config = config_with(
        &["guard", "rust-affected"],
        &["unit tests (mac)", "lint", "delivery-gate", "hidden"],
        "repro",
    );
    assert_eq!(
        unknown(&config, &jobs),
        vec![
            Unknown {
                name: "rust-affected".into(),
                field: PR
            },
            Unknown {
                name: "hidden".into(),
                field: TRAIN
            },
            Unknown {
                name: "repro".into(),
                field: REPRO
            },
        ]
    );
}

#[test]
fn no_workflows_folder_means_no_name_is_reported() {
    let dir = TempDir::new("check-names-empty");
    let jobs = reported_in(dir.root()).expect("an empty list");
    assert!(jobs.is_empty());
    let config = config_with(&["guard"], &[], "delivery-gate");
    assert_eq!(unknown(&config, &jobs).len(), 1);
}

#[test]
fn this_repository_requires_only_checks_its_workflows_report() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let text = std::fs::read_to_string(root.join(".notchling").join("delivery.json"))
        .expect("the repository's delivery.json");
    let config = config::parse(&text).expect("a valid delivery.json");
    let jobs = reported_in(&root).expect("the repository's workflows");
    assert_eq!(unknown(&config, &jobs), Vec::new());
}
