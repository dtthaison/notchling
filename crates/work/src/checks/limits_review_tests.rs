use super::limits_tests::{card, found, runs, workflow, CHECK, CI, LIMITED, LIST, SIZE, TIME};
use crate::checks::files::MAX_READ;
use crate::checks::lessons::{of_card, State};
use crate::checks::model::{ItemState, DETECTOR_VERSION};
use crate::checks::upgrades::{fits, job, unsure};

const ESLINT: (&str, &str) = (
    "eslint.config.js",
    "export default [{ rules: {\n \"max-lines\": [\"error\", 1000]\n } }];\n",
);
const PYLINT: (&str, &str) = (".pylintrc", "[FORMAT]\nmax-module-lines = 1000\n");

fn lesson(id: &str, files: &[(&str, &str)]) -> (State, Option<String>) {
    let lessons = of_card(&card(files), &[]);
    let lesson = lessons.into_iter().find(|l| l.job.id == id).unwrap();
    (lesson.state, lesson.unread)
}

#[test]
fn a_file_that_was_read_only_in_part_does_not_fit() {
    let ci = runs("npm run lint");
    let line = format!("{}\n", "x".repeat(69));
    let state = |source: &str| found(SIZE, &[ESLINT, ("src/a.ts", source), (CI, &ci)]);
    let big = line.repeat(1200);
    assert!(big.len() > MAX_READ && big[..MAX_READ].lines().count() < 1000);
    assert_eq!(state(&big), ItemState::Partial);
    assert_eq!(state(&line.repeat(900)), ItemState::Present);
}

#[test]
fn only_the_linter_of_the_config_or_a_lint_script_counts() {
    let state = |config: (&str, &str), command: &str| {
        let source = ("src/a.py", "x = 1\n");
        found(SIZE, &[config, source, (CI, &runs(command))])
    };
    for command in [
        "actionlint",
        "golangci-lint run",
        "./bin/golangci-lint run",
        "go run github.com/golangci/golangci-lint/cmd/golangci-lint run",
        "npx stylelint src",
        "npx commitlint --from HEAD",
        "pip install pylint",
        "python3 -m pip install pylint",
        "npm install eslint",
        "echo lint",
    ] {
        for config in [PYLINT, ESLINT] {
            assert_eq!(state(config, command), ItemState::Partial, "{command}");
        }
    }
    assert_eq!(state(PYLINT, "npx eslint ."), ItemState::Partial);
    assert_eq!(state(ESLINT, "pylint src"), ItemState::Partial);
    for command in [
        "pylint src",
        "python3 -m pylint src",
        "uv run pylint src",
        "make lint",
        "bash scripts/run-lint.sh",
        "./scripts/lint.sh",
        "sudo tox -e lint",
    ] {
        assert_eq!(state(PYLINT, command), ItemState::Present, "{command}");
    }
    for command in [
        "npx eslint .",
        "npx eslint@9 .",
        "./node_modules/.bin/eslint src",
        "npm run lint:js",
        "npm ci && npm run lint",
        "next lint",
        "docker compose run web npm run lint",
    ] {
        assert_eq!(state(ESLINT, command), ItemState::Present, "{command}");
    }
}

#[test]
fn a_linter_step_that_only_has_the_name_does_not_count() {
    let ci = runs("actionlint").replace("- run:", "- id: lint\n        run:");
    let files = [PYLINT, ("src/a.py", "x = 1\n"), (CI, ci.as_str())];
    assert_eq!(found(SIZE, &files), ItemState::Partial);
}

const CALLS: &str =
    "  shared:\n    uses: octo/ci/.github/workflows/test.yml@v1\n    with:\n      os: linux\n";
const FREE: &str = "  web:\n    steps:\n      - run: npm test\n";

#[test]
fn a_reusable_workflow_from_another_repository_is_not_told() {
    let time = |jobs: &str| lesson(TIME, &[(CI, &workflow(jobs))]);
    let told = (State::Unknown, Some(CI.to_string()));
    assert_eq!(time(CALLS), told);
    assert_eq!(time(&format!("{LIMITED}{CALLS}")), told);
    assert_eq!(time(&format!("{CALLS}{FREE}")), (State::Offered, None));
    assert_eq!(time(LIMITED), (State::On, None));
}

#[test]
fn a_reusable_workflow_of_this_repository_is_read_where_it_is() {
    let calls = "  shared:\n    uses: ./.github/workflows/shared.yml\n";
    let main = workflow(&format!("{LIMITED}{calls}"));
    let with = |jobs: &str| {
        let shared = workflow(jobs);
        let files = [
            (CI, main.as_str()),
            (".github/workflows/shared.yml", &shared),
        ];
        lesson(TIME, &files)
    };
    assert_eq!(with(LIMITED), (State::On, None));
    assert_eq!(with(FREE), (State::Offered, None));
    let gone = lesson(TIME, &[(CI, main.as_str())]);
    assert_eq!(gone, (State::Unknown, Some(CI.to_string())));
}

#[test]
fn a_limit_of_zero_is_no_limit() {
    let time = |command: &str| {
        let job = format!("  a:\n    steps:\n      - run: {command}\n");
        found(TIME, &[(CI, &workflow(&job))])
    };
    for command in [
        "timeout 0 cargo test",
        "timeout 0s cargo test",
        "timeout -k 5 0 cargo test",
        "go test -timeout 0 ./...",
        "go test -timeout=0m ./...",
        "pytest --timeout=0",
        "pytest --timeout 0",
    ] {
        assert_eq!(time(command), ItemState::Missing, "{command}");
        let job = format!("    timeout-minutes: 9\n    steps:\n      - run: {command}\n");
        let held = workflow(&format!("  a:\n{job}"));
        assert_eq!(found(TIME, &[(CI, &held)]), ItemState::Present, "{command}");
    }
    for command in [
        "timeout 10 cargo test",
        "timeout -k 0 10m cargo test",
        "timeout $LIMIT cargo test",
        "go test -timeout 10m ./...",
        "pytest --timeout 60",
        "pytest --timeout=0.5",
    ] {
        assert_eq!(time(command), ItemState::Present, "{command}");
    }
}

fn size(checker: &str, ci: &str) -> ItemState {
    let list = ("tools/size-baseline.json", LIST);
    found(SIZE, &[list, (checker, CHECK), (CI, ci)])
}

#[test]
fn a_path_in_a_list_that_is_no_command_runs_nothing() {
    let paths = |key: &str| {
        let on = format!("on:\n  pull_request:\n    {key}:\n      - tools/size.py\n");
        runs("npm ci").replace("on:\n  pull_request:\n", &on)
    };
    for key in ["paths", "paths-ignore"] {
        let ci = paths(key);
        assert!(ci.contains("- tools/size.py"), "{ci}");
        assert_eq!(size("tools/size.py", &ci), ItemState::Partial, "{key}");
    }
    let list = ("tools/size-baseline.json", LIST);
    let state = |file: &str, text: &str| {
        let check = ("tools/size.py", CHECK);
        found(SIZE, &[list, check, (file, text)])
    };
    let gitlab =
        "size:\n  script:\n    - npm ci\n  artifacts:\n    paths:\n      - tools/size.py\n";
    assert_eq!(state(".gitlab-ci.yml", gitlab), ItemState::Partial);
    let runs_it = "size:\n  before_script:\n    - npm ci\n    - tools/size.py\n";
    assert_eq!(state(".gitlab-ci.yml", runs_it), ItemState::Present);
    let hook = "repos:\n  - repo: local\n    hooks:\n      - id: a\n        entry: python3\n        args:\n          - tools/size.py\n";
    assert_eq!(state(".pre-commit-config.yaml", hook), ItemState::Present);
    let inner = "|\n          if true; then\n            python3 tools/size.py\n          fi";
    assert_eq!(state(CI, &runs(inner)), ItemState::Present);
}

#[test]
fn a_folder_is_a_script_only_when_it_is_run_as_one() {
    for (checker, command) in [
        ("tools/lint/size.py", "npm run lint"),
        ("tools/web/size.py", "npm run web"),
        ("xtask/src/size.rs", "make xtask"),
    ] {
        assert_eq!(
            size(checker, &runs(command)),
            ItemState::Partial,
            "{command}"
        );
    }
    for (checker, command) in [
        ("tools/lint/size.py", "npm run size"),
        ("tools/guard/guard/size.py", "python3 -m guard all"),
        ("xtask/src/size.rs", "cargo xtask all"),
        ("xtask/src/size.rs", "cargo +nightly run --locked -p xtask"),
        ("xtask/src/size.rs", "cargo run --package=xtask"),
        ("tools/size/index.js", "npm run size"),
        ("tools/size/main.go", "make size"),
    ] {
        assert_eq!(
            size(checker, &runs(command)),
            ItemState::Present,
            "{command}"
        );
    }
}

#[test]
fn a_plain_run_without_a_limit_decides_beside_what_was_not_read() {
    let free = "test:\n  script:\n    - npm test\n";
    let limited = "test:\n  timeout: 5m\n  script:\n    - npm test\n";
    let include = "include:\n  - local: ci/test.yml\n";
    let inherits = "more:\n  extends: .base\n  script:\n    - npm test\n";
    let time = |text: &str| lesson(TIME, &[(".gitlab-ci.yml", text)]);
    let told = (State::Unknown, Some(".gitlab-ci.yml".to_string()));
    for hidden in [include, inherits] {
        let text = format!("{hidden}{free}");
        assert_eq!(time(&text), (State::Offered, None), "{text}");
        let card = card(&[(".gitlab-ci.yml", &text)]);
        assert!(fits(job(TIME).unwrap(), &card), "it can be started");
        assert_eq!(unsure(job(TIME).unwrap(), &card), None);
        assert_eq!(time(&format!("{hidden}{limited}")), told, "{hidden}");
    }
    let cut = format!("{include}{free}{}", "# more\n".repeat(MAX_READ / 7 + 1));
    assert_eq!(time(&cut), told, "a file read in part is not plain");
}

#[test]
fn a_saved_scorecard_is_older_than_these_rules() {
    assert_eq!(DETECTOR_VERSION, 3);
}
