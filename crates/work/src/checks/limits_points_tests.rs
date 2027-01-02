use super::limits_review_tests::lesson;
use super::limits_tests::{found, workflow, CI, TIME};
use crate::checks::lessons::State;
use crate::checks::model::ItemState;

fn told(file: &str) -> (State, Option<String>) {
    (State::Unknown, Some(file.to_string()))
}

const BOUND: &str = "ok:\n  timeout: 5m\n  script:\n    - npm test\n";

fn beside(rest: &str) -> ItemState {
    let text = format!("{rest}{BOUND}");
    found(TIME, &[(".gitlab-ci.yml", &text)])
}

#[test]
fn what_an_alias_names_is_read_where_it_is_used() {
    let list = ".x: &t\n  - npm test\n";
    for used in [
        "b:\n  script: *t\n",
        "b:\n  script:\n    - *t\n",
        "b:\n  script:\n  - echo a\n  - *t\n",
        "b:\n  script: [echo a, *t]\n",
        "b:\n  before_script: *t\n",
    ] {
        let text = format!("{list}{used}");
        assert_eq!(beside(&text), ItemState::Partial, "{used}");
    }
    for anchor in [
        ".x: &t npm test\n",
        ".x: &t [npm test]\n",
        ".x: &t |\n  npm test\n",
        ".x:\n  - &t\n    npm test\n",
        ".x:\n  - &t npm test\n",
        ".x: &u\n  - npm test\n.y: &t\n  - *u\n",
    ] {
        let text = format!("{anchor}b:\n  script: *t\n");
        assert_eq!(beside(&text), ItemState::Partial, "{anchor}");
    }
    let bounded = format!("{list}b:\n  timeout: 5m\n  script: *t\n");
    assert_eq!(beside(&bounded), ItemState::Present);
    let github = |jobs: &str| found(TIME, &[(CI, &workflow(jobs))]);
    let first = "  a:\n    timeout-minutes: 5\n    steps:";
    for (anchor, used) in [
        (" &all\n      - run: npm test\n", "    steps: *all\n"),
        (
            "\n      - &one\n        run: npm test\n",
            "    steps:\n      - *one\n",
        ),
        (
            "\n      - run: &t npm test\n",
            "    steps:\n      - run: *t\n",
        ),
        (
            "\n      - run: &t |\n          npm test\n",
            "    steps:\n      - run: *t\n",
        ),
    ] {
        let jobs = format!("{first}{anchor}  b:\n{used}");
        assert_eq!(github(&jobs), ItemState::Partial, "{jobs}");
    }
}

#[test]
fn an_alias_is_never_a_command_by_its_name() {
    let setup = ".x: &run_tests\n  - npm ci\n";
    for used in [
        "b:\n  script: *run_tests\n",
        "b:\n  script:\n    - *run_tests\n",
        "b:\n  script: [*run_tests]\n",
        "b:\n  before_script: *run_tests\n",
    ] {
        let text = format!("{setup}{used}");
        assert_eq!(beside(&text), ItemState::Present, "{used}");
    }
    for gone in [
        "b:\n  script: *run_tests\n",
        "b:\n  script:\n    - *run_tests\n",
    ] {
        let text = format!("{gone}{BOUND}");
        let file = ".gitlab-ci.yml";
        assert_eq!(lesson(TIME, &[(file, &text)]), told(file), "{gone}");
    }
    let circle =
        ".x: &a\n  - *a\n  - *a\njobs:\n  b:\n    steps:\n      - run:\n          command: *a\n";
    let file = ".circleci/config.yml";
    assert_eq!(lesson(TIME, &[(file, circle)]), told(file));
}

#[test]
fn aliases_that_name_aliases_stop_being_copied() {
    let many = |name: &str| vec![name; 3000].join(", ");
    let (x, y, z) = (many("*x"), many("*y"), many("*z"));
    let text = format!(".x: &x\n.y: &y [{x}]\n.z: &z [{y}]\nb:\n  script: [{z}]\n{BOUND}");
    let file = ".gitlab-ci.yml";
    assert_eq!(lesson(TIME, &[(file, &text)]), told(file));
}

#[test]
fn a_list_item_behind_an_anchor_is_read() {
    let free = "b:\n  script:\n    - &t npm test\n";
    assert_eq!(beside(free), ItemState::Partial);
}
