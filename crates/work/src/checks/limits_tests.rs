use crate::checks::files::{Files, Listing, MemFiles, MAX_READ};
use crate::checks::lessons::{of_card, State};
use crate::checks::model::{Evidence, ItemState, Scorecard};
use crate::checks::upgrades::{fits, item_state, job, unsure};
use crate::checks::{scan, scan_dir, NoSpawn};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

pub(super) const SIZE: &str = "files.size-limit";
pub(super) const TIME: &str = "tests.time-limit";
pub(super) const CI: &str = ".github/workflows/ci.yml";

pub(super) fn card(files: &[(&str, &str)]) -> Scorecard {
    scan("shop", &MemFiles::new(files), &NoSpawn)
}

pub(super) fn found(id: &str, files: &[(&str, &str)]) -> ItemState {
    item_state(job(id).unwrap(), &card(files))
}

pub(super) fn evidence(id: &str, card: &Scorecard) -> Vec<Evidence> {
    let item = &job(id).unwrap().item;
    let items = card.layers.iter().flat_map(|l| &l.items);
    let mut of_it = items.filter(|i| i.item == *item);
    of_it.next().unwrap().evidence.clone()
}

pub(super) const LIST: &str = "{\"note\": \"may only shrink\", \"src/big.py\": 1400}";
pub(super) const CHECK: &str = "LIST = 'tools/size-baseline.json'\nMAX_LINES = 1000\n";

pub(super) fn workflow(jobs: &str) -> String {
    format!("on:\n  pull_request:\njobs:\n{jobs}")
}

pub(super) fn runs(command: &str) -> String {
    let job = "  lint:\n    timeout-minutes: 5\n    steps:\n      - run: ";
    workflow(&format!("{job}{command}\n"))
}

#[test]
fn a_line_limit_with_a_list_that_shrinks_is_there() {
    let ci = runs("python3 tools/size.py");
    let files = [
        ("tools/size-baseline.json", LIST),
        ("tools/size.py", CHECK),
        ("src/big.py", "x = 1\n"),
        (CI, ci.as_str()),
    ];
    assert_eq!(found(SIZE, &files), ItemState::Present);
    let at = &evidence(SIZE, &card(&files))[0];
    assert_eq!((at.file.as_str(), at.line), ("tools/size.py", Some(2)));
}

#[test]
fn a_checker_nothing_runs_is_only_half() {
    let list = ("tools/size-baseline.json", LIST);
    let check = ("tools/size.py", CHECK);
    assert_eq!(found(SIZE, &[list, check]), ItemState::Partial);
    let state = |file: &str, text: &str| found(SIZE, &[list, check, (file, text)]);
    assert_eq!(state(CI, &runs("npm run build")), ItemState::Partial);
    let commented = runs("npm ci # python3 tools/size.py");
    assert_eq!(state(CI, &commented), ItemState::Partial);
    assert_eq!(state("README.md", "tools/size.py"), ItemState::Partial);
    let said = runs("npm ci").replace("- run:", "- name: tools/size.py\n        run:");
    assert_eq!(state(CI, &said), ItemState::Partial);
    for named in [
        "./tools/size.py --all",
        "npm run size",
        "cargo xtask size",
        "cd tools && python3 size.py",
    ] {
        assert_eq!(state(CI, &runs(named)), ItemState::Present, "{named}");
    }
    let set = r#"{"version":1,"sets":{"fast":{"steps":[{"id":"s","run":["python3","tools/size.py"],"layer":"L2-static"}]}}}"#;
    assert_eq!(state(".notchling/checks.json", set), ItemState::Present);
    let hook = "#!/bin/sh\npython3 tools/size.py\n";
    assert_eq!(state(".husky/pre-commit", hook), ItemState::Present);
}

#[test]
fn suppressions_and_a_coverage_script_are_no_line_limit() {
    let eslint = (
        "eslint-suppressions.json",
        "{\"src/a.ts\": {\"max-lines\": {\"count\": 1}}}",
    );
    assert_eq!(found(SIZE, &[eslint]), ItemState::Missing);
    let ci = runs("python3 tools/cover.py");
    let script =
        "read('cover-baseline.json')\nfail('at most 5 uncovered lines per file, may only shrink')\n";
    let cover = [
        ("tools/cover-baseline.json", LIST),
        ("tools/cover.py", script),
        (CI, ci.as_str()),
    ];
    assert_eq!(found(SIZE, &cover), ItemState::Missing);
}

#[test]
fn a_root_list_is_found_with_its_checker_in_xtask_or_tests() {
    let list = ("file-size-baseline.json", LIST);
    let check = "const LIST: &str = \"file-size-baseline.json\";\nconst MAX_LINES: usize = 1000;\n";
    for (path, command) in [
        ("xtask/src/size.rs", "cargo xtask size"),
        ("xtask/src/main.rs", "cargo run -p xtask"),
        ("tests/file_size.rs", "cargo test --locked"),
    ] {
        let ci = runs(command);
        let files = [list, (path, check), (CI, ci.as_str())];
        assert_eq!(found(SIZE, &files), ItemState::Present, "{path}");
    }
}

struct Counted(MemFiles, RefCell<BTreeSet<String>>);

impl Files for Counted {
    fn list(&self) -> Listing {
        self.0.list()
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        self.1.borrow_mut().insert(path.to_string());
        self.0.read(path, max)
    }
}

#[test]
fn a_likely_list_is_found_behind_many_others() {
    let names: Vec<String> = (0..60)
        .map(|n| format!("bench/a{n:02}-baseline.json"))
        .collect();
    let ci = runs("python3 tools/size.py");
    let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "{}")).collect();
    files.push(("tools/size-baseline.json", LIST));
    files.push(("tools/size.py", CHECK));
    files.push((CI, &ci));
    assert_eq!(found(SIZE, &files), ItemState::Present);
    let counted = Counted(MemFiles::new(&files), RefCell::default());
    scan("shop", &counted, &NoSpawn);
    let reads = counted.1.borrow();
    let lists = reads.iter().filter(|p| p.contains("baseline")).count();
    assert!(lists <= 20, "{lists} lists read");
}

#[test]
fn a_linter_limit_as_an_error_with_no_file_over_it_is_there() {
    let small = "let x = 1;\n".repeat(400);
    let big = "let x = 1;\n".repeat(600);
    let ci = runs("npm run lint");
    let state = |config: (&str, &str), source: &str, ci: &str| {
        found(SIZE, &[config, ("src/a.ts", source), (CI, ci)])
    };
    let eslint = |rule: &str| format!("export default [{{ rules: {{\n {rule}\n }} }}];\n");
    for rule in [
        "\"max-lines\": [\"error\", 500]",
        "'max-lines': ['error', { max: 500, skipComments: true }]",
        "\"max-lines\": [2, 500]",
    ] {
        let text = eslint(rule);
        let config = ("eslint.config.js", text.as_str());
        assert_eq!(state(config, &small, &ci), ItemState::Present, "{rule}");
        assert_eq!(state(config, &big, &ci), ItemState::Partial, "{rule}");
        let unnamed = runs("npm run build");
        assert_eq!(state(config, &small, &unnamed), ItemState::Partial);
    }
    for rule in [
        "\"max-lines\": [\"warn\", 500]",
        "\"max-lines-per-function\": [\"error\", 500]",
        "// \"max-lines\": [\"error\", 500]",
        "\"max-lines\": \"error\"",
    ] {
        let text = eslint(rule);
        let config = ("eslint.config.js", text.as_str());
        assert_eq!(state(config, &small, &ci), ItemState::Partial, "{rule}");
    }
    let swift = (
        ".swiftlint.yml",
        "file_length:\n  warning: 400\n  error: 500\n",
    );
    let lint = runs("swiftlint --strict");
    let swift_state = |config: (&str, &str)| {
        let source = ("Sources/A.swift", small.as_str());
        found(SIZE, &[config, source, (CI, &lint)])
    };
    assert_eq!(swift_state(swift), ItemState::Present);
    let warns = (".swiftlint.yml", "file_length: 500\n");
    assert_eq!(swift_state(warns), ItemState::Partial);
    let pylint = (
        "pyproject.toml",
        "[tool.pylint.format]\nmax-module-lines = 500\n",
    );
    let lint = runs("pylint src");
    let python_state = |source: &str| found(SIZE, &[pylint, ("src/a.py", source), (CI, &lint)]);
    assert_eq!(python_state(&small), ItemState::Present);
    assert_eq!(python_state(&big), ItemState::Partial);
}

#[test]
fn a_limit_or_a_list_alone_is_not_enough() {
    assert_eq!(found(SIZE, &[("src/a.py", "x = 1\n")]), ItemState::Missing);
    let limit = (
        "eslint.config.js",
        "rules: {\"max-lines\": [\"error\", 500]}",
    );
    assert_eq!(found(SIZE, &[limit]), ItemState::Partial);
    let unread = ("tools/size-baseline.json", LIST);
    assert_eq!(found(SIZE, &[unread]), ItemState::Missing);
    let ci = runs("python3 tools/size.py");
    let grows = [
        ("tools/size-baseline.json", "{\"src/big.py\": 1400}"),
        ("tools/size.py", CHECK),
        (CI, ci.as_str()),
    ];
    assert_eq!(found(SIZE, &grows), ItemState::Missing);
    let bytes = [
        ("ci/bundle-baseline.json", "{\"note\": \"may only shrink\"}"),
        (
            "ci/bundle.js",
            "read('bundle-baseline.json'); MAX_KB = 300\n",
        ),
    ];
    assert_eq!(found(SIZE, &bytes), ItemState::Missing);
}

fn time(jobs: &str) -> ItemState {
    found(TIME, &[(CI, &workflow(jobs))])
}

pub(super) const LIMITED: &str = "  unit:\n    runs-on: x\n    timeout-minutes: 10\n    steps:\n      - uses: actions/checkout@v4\n      - run: cargo test --locked\n";
const FREE: &str = "  web:\n    runs-on: x\n    steps:\n      - name: web\n        run: |\n          npm ci\n          npm run test:unit\n";

#[test]
fn a_time_limit_counts_when_every_test_run_has_one() {
    assert_eq!(time(LIMITED), ItemState::Present);
    assert_eq!(time(&format!("{LIMITED}{FREE}")), ItemState::Partial);
    assert_eq!(time(FREE), ItemState::Missing);
    let build = "  build:\n    steps:\n      - run: cargo build\n      - run: test \"$A\" = b\n      - run: pip install pytest\n";
    assert_eq!(time(&format!("{LIMITED}{build}")), ItemState::Present);
    assert_eq!(time(build), ItemState::Missing);
}

#[test]
fn a_limit_on_the_step_or_the_command_counts_too() {
    let step = "  a:\n    steps:\n    - run: tools/test-all.sh\n      timeout-minutes: 5\n";
    assert_eq!(time(step), ItemState::Present);
    let other =
        "  a:\n    steps:\n      - run: make\n        timeout-minutes: 5\n      - run: make test\n";
    assert_eq!(time(other), ItemState::Missing);
    let command = "  a:\n    steps:\n      - run: make && timeout 300 python3 -m unittest\n";
    assert_eq!(time(command), ItemState::Present);
    let commented = "  a:\n    # timeout-minutes: 5\n    steps:\n      - run: go test ./...\n";
    assert_eq!(time(commented), ItemState::Missing);
}

#[test]
fn wrapped_test_runs_are_seen() {
    let run = |command: &str| format!("  web:\n    steps:\n      - run: {command}\n");
    for command in [
        "docker compose run --rm web npm test",
        "docker exec app pytest",
        "xvfb-run -a npm test",
        "coverage run -m pytest",
        "make check",
        "npx cypress run",
    ] {
        let free = run(command);
        assert_eq!(time(&free), ItemState::Missing, "{command}");
        let beside = format!("{LIMITED}{free}");
        assert_eq!(time(&beside), ItemState::Partial, "{command}");
        let timed = free.replace("    steps:", "    timeout-minutes: 9\n    steps:");
        assert_eq!(time(&timed), ItemState::Present, "{command}");
    }
    for command in [
        "docker build -t test .",
        "docker compose up -d test",
        "cargo check",
        "coverage report",
        "npx cypress install",
        "make check-format",
    ] {
        let beside = format!("{LIMITED}{}", run(command));
        assert_eq!(time(&beside), ItemState::Present, "{command}");
    }
    let inside = run("docker compose run web timeout 60 npm test");
    assert_eq!(time(&inside), ItemState::Present);
}

#[test]
fn only_a_flag_or_the_timeout_command_is_a_limit() {
    let run = |command: &str| time(&format!("  a:\n    steps:\n      - run: {command}\n"));
    assert_eq!(run("cargo test --test read-timeout"), ItemState::Missing);
    assert_eq!(run("npm test -- --no-timeout"), ItemState::Missing);
    assert_eq!(run("go test -timeout 10m ./..."), ItemState::Present);
    assert_eq!(run("pytest --timeout=60"), ItemState::Present);
}

#[test]
fn a_command_goes_on_after_a_backslash() {
    let block = |lines: &str| {
        time(&format!(
            "  a:\n    steps:\n      - run: |\n          {lines}\n"
        ))
    };
    let limited = "timeout 600 \\\n            cargo test \\\n            --locked";
    assert_eq!(block(limited), ItemState::Present);
    let free = "cargo \\\n            test --locked";
    assert_eq!(block(free), ItemState::Missing);
    let beside = workflow(&format!(
        "{LIMITED}  a:\n    steps:\n      - run: |\n          {free}\n"
    ));
    assert_eq!(found(TIME, &[(CI, &beside)]), ItemState::Partial);
}

const SYSTEMS: [(&str, &str, &str, &str); 4] = [
    (
        ".gitlab-ci.yml",
        "test:\n  stage: test\n  timeout: 10m\n  script:\n    - npm ci\n    - npm test\n",
        "test:\n  stage: test\n  script:\n    - npm test\n",
        "build:\n  script: make\n  timeout: 10m\ntest:\n  script:\n  - npm test\n",
    ),
    (
        "azure-pipelines.yml",
        "jobs:\n- job: test\n  timeoutInMinutes: 10\n  steps:\n  - script: npm test\n",
        "steps:\n- script: |\n    npm ci\n    npm test\n",
        "steps:\n- script: make\n  timeoutInMinutes: 5\n- script: npm test\n  displayName: test\n",
    ),
    (
        "bitbucket-pipelines.yml",
        "pipelines:\n  default:\n    - step:\n        name: test\n        max-time: 10\n        script:\n          - npm test\n",
        "pipelines:\n  default:\n    - step:\n        script:\n          - npm test\n",
        "pipelines:\n  default:\n    - step:\n        max-time: 10\n        script:\n          - make\n    - step:\n        script:\n          - npm test\n",
    ),
    (
        ".buildkite/pipeline.yml",
        "steps:\n  - label: test\n    command: npm test\n    timeout_in_minutes: 10\n",
        "steps:\n  - command: npm test\n",
        "steps:\n  - command: make\n    timeout_in_minutes: 10\n  - commands:\n      - npm test\n",
    ),
];

#[test]
fn a_job_limit_counts_on_every_ci_that_has_one() {
    for (file, limited, free, other) in SYSTEMS {
        let state = |text: &str| found(TIME, &[(file, text)]);
        assert_eq!(state(limited), ItemState::Present, "{limited}");
        assert_eq!(state(free), ItemState::Missing, "{free}");
        assert_eq!(state(other), ItemState::Missing, "{other}");
        let wrapped = free.replace("npm test", "timeout 600 npm test");
        assert_eq!(state(&wrapped), ItemState::Present, "{wrapped}");
        let github = workflow(LIMITED);
        let beside = found(TIME, &[(file, free), (CI, &github)]);
        assert_eq!(beside, ItemState::Partial, "{file}");
    }
}

#[test]
fn a_default_limit_counts_where_the_ci_has_one() {
    let step = "pipelines:\n  default:\n    - step:\n        script:\n          - npm test\n";
    let bitbucket = |top: &str| {
        let text = format!("{top}{step}");
        found(TIME, &[("bitbucket-pipelines.yml", &text)])
    };
    assert_eq!(bitbucket("options:\n  max-time: 20\n"), ItemState::Present);
    assert_eq!(bitbucket("options:\n  docker: true\n"), ItemState::Missing);
    let gitlab = "default:\n  timeout: 20m\ntest:\n  script:\n    - npm test\n";
    let state = found(TIME, &[(".gitlab-ci.yml", gitlab)]);
    assert_eq!(state, ItemState::Partial);
}

#[test]
fn circleci_counts_a_command_with_its_own_limit() {
    let circle = |run: &str| {
        let head = "version: 2.1\njobs:\n  test:\n    steps:\n      - checkout\n";
        let text = format!("{head}{run}");
        found(TIME, &[(".circleci/config.yml", &text)])
    };
    assert_eq!(circle("      - run: npm test\n"), ItemState::Missing);
    let own = "      - run: timeout 600 npm test\n";
    assert_eq!(circle(own), ItemState::Present);
    let named =
        "      - run:\n          name: Run tests\n          command: |\n            npm test\n";
    assert_eq!(circle(named), ItemState::Missing);
    let quiet = format!("{named}          no_output_timeout: 5m\n");
    assert_eq!(circle(&quiet), ItemState::Partial);
    let whole = named.replace("npm test", "timeout 600 npm test");
    assert_eq!(circle(&whole), ItemState::Present);
}

#[test]
fn what_another_file_decides_is_not_told_and_not_offered() {
    let orb = "version: 2.1\norbs:\n  node: circleci/node@5\nworkflows:\n  ci:\n    jobs:\n      - node/test\n";
    let upload = "steps:\n  - command: ./gen.sh | buildkite-agent pipeline upload\n";
    for (file, text) in [
        (".gitlab-ci.yml", "include:\n  - local: ci/test.yml\n"),
        (
            ".gitlab-ci.yml",
            "test:\n  extends: .base\n  script:\n    - npm test\n",
        ),
        (
            ".gitlab-ci.yml",
            "test:\n  <<: *base\n  script:\n    - npm test\n",
        ),
        ("azure-pipelines.yml", "steps:\n- template: ci/test.yml\n"),
        (".buildkite/pipeline.yml", upload),
        (".circleci/config.yml", orb),
    ] {
        let card = card(&[(file, text)]);
        let time = job(TIME).unwrap();
        assert_ne!(item_state(time, &card), ItemState::Present, "{text}");
        assert!(!fits(time, &card), "{text}");
        assert_eq!(unsure(time, &card), Some(file), "{text}");
        let lessons = of_card(&card, &[]);
        let lesson = lessons.iter().find(|l| l.job.id == TIME).unwrap();
        assert_eq!(lesson.state, State::Unknown, "{text}");
        assert_eq!(lesson.unread.as_deref(), Some(file), "{text}");
    }
    let own = "test:\n  extends: .base\n  timeout: 5m\n  script:\n    - npm test\n";
    assert_eq!(found(TIME, &[(".gitlab-ci.yml", own)]), ItemState::Present);
    let plain = "test:\n  script:\n    - npm test\n";
    let sure = card(&[(".gitlab-ci.yml", plain)]);
    assert!(fits(job(TIME).unwrap(), &sure));
    assert_eq!(unsure(job(TIME).unwrap(), &sure), None);
}

#[test]
fn the_briefs_name_every_place_the_detectors_accept() {
    let size = &job(SIZE).unwrap().brief;
    for place in [
        "tools/", "scripts/", "ci/", "xtask/", "tests/", "CI file", "error",
    ] {
        assert!(size.contains(place), "{place}");
    }
    let time = &job(TIME).unwrap().brief;
    for key in [
        "timeout-minutes",
        "timeout on GitLab",
        "timeoutInMinutes",
        "max-time",
        "timeout_in_minutes",
        "CircleCI",
    ] {
        assert!(time.contains(key), "{key}");
    }
}

#[test]
fn a_check_set_with_tests_always_has_its_budget() {
    let set = r#"{"version":1,"sets":{"full":{"steps":[{"id":"t","run":["make","test"],"layer":"L3-tests"}]}}}"#;
    let checks = (".notchling/checks.json", set);
    assert_eq!(found(TIME, &[checks]), ItemState::Present);
    let free = workflow(FREE);
    let both = [checks, (CI, free.as_str())];
    assert_eq!(found(TIME, &both), ItemState::Partial);
}

struct Unreadable<'a>(MemFiles, &'a str);

impl Files for Unreadable<'_> {
    fn list(&self) -> Listing {
        self.0.list()
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        self.0.read(path, max).filter(|_| path != self.1)
    }
}

#[test]
fn a_ci_file_that_was_not_read_whole_is_never_sure() {
    let other = ".github/workflows/other.yml";
    let limited = workflow(LIMITED);
    let files = [(CI, limited.as_str()), (other, limited.as_str())];
    let state = |card: Scorecard| item_state(job(TIME).unwrap(), &card);
    let unread = Unreadable(MemFiles::new(&files), other);
    assert_eq!(state(card(&files)), ItemState::Present);
    assert_eq!(state(scan("shop", &unread, &NoSpawn)), ItemState::Partial);
    let long = limited.clone() + &"# more\n".repeat(MAX_READ / 7 + 1);
    assert_eq!(found(TIME, &[(other, &long)]), ItemState::Partial);
}

#[test]
fn this_repository_has_both() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let card = scan_dir(&root);
    for id in [SIZE, TIME] {
        let state = item_state(job(id).unwrap(), &card);
        assert_eq!(state, ItemState::Present, "{id}: {:?}", evidence(id, &card));
    }
}
