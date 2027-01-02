use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{found, runs, workflow, CI, SIZE, TIME};
use crate::checks::detect::MAX_READS_PER_RULE;
use crate::checks::lessons::State;
use crate::checks::model::ItemState;

const SWIFT: &str = "file_length:\n  error: 500\n";
const ON: (State, Option<String>) = (State::On, None);
const OFFERED: (State, Option<String>) = (State::Offered, None);

fn told(file: &str) -> (State, Option<String>) {
    (State::Unknown, Some(file.to_string()))
}

#[test]
fn files_no_running_linter_reads_are_not_told_when_they_are_the_most() {
    let ci = runs("npx eslint .");
    let ci = (CI, ci.as_str());
    let swift = (".swiftlint.yml", SWIFT);
    let source = ("Sources/A.swift", "let x = 1\n");
    assert_eq!(lesson(SIZE, &[swift, ESLINT, source, ci]), told(ESLINT.0));
    let (a, b) = (("src/a.ts", "x\n"), ("src/b.ts", "x\n"));
    let script = ("tools/x.py", "x = 1\n");
    assert_eq!(lesson(SIZE, &[ESLINT, a, b, script, ci]), ON);
}

#[test]
fn a_config_alone_in_its_folder_is_not_told() {
    let config = ("config/eslint.config.js", ESLINT.1);
    let script = r#"{"scripts": {"lint": "eslint -c config/eslint.config.js src"}}"#;
    let package = ("package.json", script);
    let ci = runs("npm run lint");
    let ci = (CI, ci.as_str());
    let source = ("src/a.ts", "x\n");
    assert_eq!(lesson(SIZE, &[config, package, source, ci]), told(config.0));
    let shared = ("packages/lint/eslint.config.js", ESLINT.1);
    assert_eq!(lesson(SIZE, &[ESLINT, shared, source, ci]), ON);
}

#[test]
fn a_named_nested_config_still_holds_its_own_folder() {
    let pylint = ("backend/.pylintrc", PYLINT.1);
    for (config, source, command) in [
        (
            pylint,
            "backend/a.py",
            "pylint --rcfile=backend/.pylintrc backend",
        ),
        (
            ("ios/.swiftlint.yml", SWIFT),
            "ios/A.swift",
            "swiftlint --config ios/.swiftlint.yml",
        ),
    ] {
        let ci = runs(command);
        let (own, ci) = ((source, "x\n"), (CI, ci.as_str()));
        assert_eq!(lesson(SIZE, &[config, own, ci]), ON, "{command}");
        let web = ("web/c.ts", "x\n");
        assert_eq!(lesson(SIZE, &[config, own, web, ci]), ON, "{command}");
    }
    let ci = runs("pylint --rcfile=backend/.pylintrc backend scripts");
    let (own, outside) = (("backend/a.py", "x\n"), ("scripts/b.py", "x\n"));
    let files = [pylint, own, outside, (CI, ci.as_str())];
    assert_eq!(lesson(SIZE, &files), told(pylint.0));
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

fn eslint(rule: &str, count: usize) -> (State, Option<String>) {
    let config = format!("export default [{{ rules: {{\n \"max-lines\": {rule}\n }} }}];\n");
    let source = "x\n".repeat(count);
    let ci = runs("npm run lint");
    let config = ("eslint.config.js", config.as_str());
    lesson(SIZE, &[config, ("src/a.ts", &source), (CI, &ci)])
}

#[test]
fn a_limit_given_by_name_is_not_taken_for_the_default() {
    for rule in [
        "[\"error\", MAX]",
        "[2, MAX]",
        "['error', limits.max]",
        "[\"error\", { max: MAX }]",
    ] {
        assert_eq!(eslint(rule, 400), told("eslint.config.js"), "{rule}");
    }
    for rule in [
        "\"error\"",
        "[\"error\"]",
        "[\"error\",\n ]",
        "[\"error\", { skipComments: false }]",
    ] {
        assert_eq!(eslint(rule, 200), ON, "{rule}");
        assert_eq!(eslint(rule, 400), OFFERED, "{rule}");
    }
}

#[test]
fn lines_the_rule_skips_may_be_why_a_file_is_longer() {
    for skip in ["skipBlankLines", "skipComments"] {
        let rule = format!("[\"error\", {{ max: 500, {skip}: true }}]");
        assert_eq!(eslint(&rule, 400), ON, "{skip}");
        assert_eq!(eslint(&rule, 600), told("src/a.ts"), "{skip}");
        let off = format!("[\"error\", {{ max: 500, {skip}: false }}]");
        assert_eq!(eslint(&off, 600), OFFERED, "{skip}");
    }
}

#[test]
fn a_limit_written_as_a_block_list_is_read() {
    let state = |rule: &str, count: usize| {
        let config = format!("rules:\n{rule}  eqeqeq: error\n");
        let source = "x\n".repeat(count);
        let ci = runs("npm run lint");
        let config = (".eslintrc.yml", config.as_str());
        lesson(SIZE, &[config, ("src/a.ts", &source), (CI, &ci)])
    };
    for rule in [
        "  max-lines:\n    - error\n    - 500\n",
        "  max-lines:\n  - 2\n  - max: 500\n",
        "  max-lines:\n    - error\n    # why\n\n    - max: 500\n",
    ] {
        assert_eq!(state(rule, 400), ON, "{rule}");
        assert_eq!(state(rule, 600), OFFERED, "{rule}");
    }
    for rule in [
        "  max-lines:\n    - error\n",
        "  max-lines:\n    - error\n    - skipComments: false\n",
    ] {
        assert_eq!(state(rule, 200), ON, "{rule}");
        assert_eq!(state(rule, 400), OFFERED, "{rule}");
    }
    let skips = "  max-lines:\n    - error\n    - max: 500\n      skipComments: true\n";
    assert_eq!(state(skips, 600), told("src/a.ts"));
    let warns = "  max-lines:\n    - warn\n    - 500\n";
    assert_eq!(state(warns, 200), OFFERED);
    for named in [
        "  max-lines:\n    - error\n    - *most\n",
        "  max-lines:\n    - *sev\n    - 500\n",
    ] {
        assert_eq!(state(named, 200), told(".eslintrc.yml"), "{named}");
    }
}

#[test]
fn more_files_than_are_counted_are_not_told() {
    let names: Vec<String> = (0..=MAX_READS_PER_RULE)
        .map(|n| format!("src/{n}.ts"))
        .collect();
    let ci = runs("npm run lint");
    let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "x\n")).collect();
    files.extend([ESLINT, (CI, ci.as_str())]);
    assert_eq!(lesson(SIZE, &files), told(ESLINT.0));
}
