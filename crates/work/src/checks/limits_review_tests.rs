use super::limits_tests::{card, found, runs, workflow, CHECK, CI, LIMITED, LIST, SIZE, TIME};
use crate::checks::files::{MAX_COUNTED, MAX_READ};
use crate::checks::lessons::{of_card, State};
use crate::checks::model::ItemState;
use crate::checks::upgrades::{fits, job, unsure};

pub(super) const ESLINT: (&str, &str) = (
    "eslint.config.js",
    "import tseslint from 'typescript-eslint';\nexport default [...tseslint.configs.recommended, { rules: {\n \"max-lines\": [\"error\", 1000]\n } }];\n",
);
pub(super) const PYLINT: (&str, &str) = (".pylintrc", "[FORMAT]\nmax-module-lines = 1000\n");

pub(super) fn lesson(id: &str, files: &[(&str, &str)]) -> (State, Option<String>) {
    let lessons = of_card(&card(files), &[]);
    let lesson = lessons.into_iter().find(|l| l.job.id == id).unwrap();
    (lesson.state, lesson.unread)
}

#[test]
fn a_big_file_is_counted_to_its_end() {
    let ci = runs("npx eslint .");
    let lines = |width: usize, count: usize| format!("{}\n", "x".repeat(width)).repeat(count);
    let state = |source: &str| lesson(SIZE, &[ESLINT, ("src/a.ts", source), (CI, &ci)]);
    let over = lines(69, 1200);
    assert!(over.len() > MAX_READ && over[..MAX_READ].lines().count() < 1000);
    assert_eq!(state(&over), (State::Offered, None));
    let under = lines(199, 900);
    assert!(under.len() > 2 * MAX_READ);
    assert_eq!(state(&under), (State::On, None));
}

#[test]
fn a_file_too_big_to_count_is_not_told_unless_another_is_over_the_limit() {
    let ci = runs("npx eslint .");
    let huge = "x".repeat(MAX_COUNTED + 1);
    let files = [ESLINT, ("src/a.ts", huge.as_str()), (CI, ci.as_str())];
    let told = (State::Unknown, Some("src/a.ts".to_string()));
    assert_eq!(lesson(SIZE, &files), told);
    assert!(!fits(job(SIZE).unwrap(), &card(&files)), "no setup adds it");
    let over = "x\n".repeat(1001);
    let beside = [&files[..], &[("src/b.ts", over.as_str())]].concat();
    assert_eq!(lesson(SIZE, &beside), (State::Offered, None));
    let unnamed = runs("npx tsc");
    let unrun = [files[0], files[1], (CI, unnamed.as_str())];
    assert_eq!(lesson(SIZE, &unrun), (State::Offered, None));
}

#[test]
fn only_the_linter_of_the_config_or_a_lint_script_counts() {
    let state = |config: (&str, &str), command: &str| {
        let source = match config == ESLINT {
            true => ("src/a.ts", "x\n"),
            false => ("src/a.py", "x = 1\n"),
        };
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
        "brew install swiftlint pylint eslint",
        "uv add pylint eslint",
        "mise install",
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
        "uvx pylint src",
        "uvx pylint@3.3 src",
        "pipx run pylint==3.3.1 src",
    ] {
        assert_eq!(state(PYLINT, command), ItemState::Present, "{command}");
    }
    for command in [
        "npx eslint .",
        "npx eslint@9 .",
        "./node_modules/.bin/eslint src",
    ] {
        assert_eq!(state(ESLINT, command), ItemState::Present, "{command}");
    }
    for command in [
        "make lint",
        "bash scripts/run-lint.sh",
        "./scripts/lint.sh",
        "sudo tox -e lint",
        "mise run lint",
        "npm run lint:js",
        "next lint",
        "docker compose run web npm run lint",
    ] {
        let files = [ESLINT, ("src/a.ts", "x\n"), (CI, &runs(command))];
        let told = (State::Unknown, Some(ESLINT.0.to_string()));
        assert_eq!(lesson(SIZE, &files), told, "{command}");
    }
}

#[test]
fn swiftlint_counts_through_mint_and_not_in_a_container() {
    let config = (
        ".swiftlint.yml",
        "file_length:\n  warning: 400\n  error: 500\n",
    );
    let state = |command: &str| {
        let source = ("Sources/A.swift", "let x = 1\n");
        found(SIZE, &[config, source, (CI, &runs(command))])
    };
    assert_eq!(state("mint run swiftlint --strict"), ItemState::Present);
    let container = "docker run --rm -v .:/work ghcr.io/realm/swiftlint:0.57.0";
    assert_eq!(
        state(container),
        ItemState::Partial,
        "what it mounts is not known"
    );
    assert_eq!(state("mint install swiftlint"), ItemState::Partial);
}

#[test]
fn a_lint_script_named_by_the_matrix_counts() {
    let state = |matrix: &str| {
        let job = "  check:\n    strategy:\n      matrix:\n";
        let steps = "    steps:\n      - run: npm run ${{ matrix.task }}\n";
        let ci = workflow(&format!("{job}{matrix}{steps}"));
        let package = ("package.json", r#"{"scripts": {"lint": "eslint ."}}"#);
        found(SIZE, &[ESLINT, package, ("src/a.ts", "x\n"), (CI, &ci)])
    };
    for matrix in [
        "        task:\n          - lint\n          - test\n",
        "        task: [lint, test]\n",
        "        task: [\n          test,\n          lint\n        ]\n",
        "        include:\n          - os: linux\n            task: lint\n",
    ] {
        assert_eq!(state(matrix), ItemState::Present, "{matrix}");
    }
    for matrix in [
        "        task: [build, test]\n",
        "        other: [lint]\n        task: [build]\n",
    ] {
        assert_eq!(state(matrix), ItemState::Partial, "{matrix}");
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
fn a_reusable_workflow_from_another_repository_is_not_told_without_tests_of_our_own() {
    let time = |jobs: &str| lesson(TIME, &[(CI, &workflow(jobs))]);
    let told = (State::Unknown, Some(CI.to_string()));
    assert_eq!(time(CALLS), told);
    let build = "  build:\n    steps:\n      - run: cargo build\n";
    assert_eq!(time(&format!("{build}{CALLS}")), told);
    assert_eq!(time(&format!("{LIMITED}{CALLS}")), (State::On, None));
    let (own, release) = (workflow(LIMITED), workflow(CALLS));
    let other = ".github/workflows/a-release.yml";
    let apart = lesson(TIME, &[(CI, &own), (other, &release)]);
    assert_eq!(apart, (State::On, None), "in a file of its own");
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
