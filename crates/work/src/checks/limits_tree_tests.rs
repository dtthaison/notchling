use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{runs, workflow, CI, LIMITED, SIZE, TIME};
use crate::checks::lessons::State;

type Told = (State, Option<String>);

const ON: Told = (State::On, None);
const OFFERED: Told = (State::Offered, None);
const GITLAB: &str = ".gitlab-ci.yml";
const CIRCLE: &str = ".circleci/config.yml";
const BOUND: &str = "ok:\n  timeout: 5m\n  script:\n    - npm test\n";

fn told(file: &str) -> Told {
    (State::Unknown, Some(file.to_string()))
}

fn time(file: &str, text: &str) -> Told {
    lesson(TIME, &[(file, text)])
}

#[test]
fn a_command_kept_under_aliases_is_read_where_circleci_runs_it() {
    let circle = |step: &str| {
        let head = "version: 2.1\naliases:\n  - &e2e npm test\n  - &step\n    run: npm test\n";
        let jobs = "jobs:\n  a:\n    steps:\n      - run: timeout 600 npm test\n  b:\n    steps:\n";
        time(CIRCLE, &format!("{head}{jobs}      - {step}\n"))
    };
    assert_eq!(circle("run: *e2e"), OFFERED);
    assert_eq!(circle("run: {command: *e2e}"), OFFERED);
    assert_eq!(circle("*step"), OFFERED);
    assert_eq!(circle("run: npm ci"), ON, "what no job uses does not count");
}

#[test]
fn an_alias_in_an_anchored_list_is_read() {
    let unit = ".u: &u\n  - npm test\n";
    for used in [
        ".all: &all [*u]\nb:\n  script: *all\n",
        "b:\n  script: &all [*u]\n",
        "b:\n  script: &all\n    - echo a\n    - *u\n",
        ".c: &c\n  script: *u\nb:\n  <<: *c\n  stage: test\n",
        ".c: &c\n  script: *u\n.d: &d\n  timeout: 5m\nb:\n  <<: [*c]\n",
    ] {
        let text = format!("{unit}{used}{BOUND}");
        assert_eq!(time(GITLAB, &text), OFFERED, "{used}");
    }
    let limited = ".c: &c\n  timeout: 5m\nb:\n  <<: *c\n  script: *u\n";
    assert_eq!(time(GITLAB, &format!("{unit}{limited}")), ON);
}

#[test]
fn a_template_in_the_same_file_is_read() {
    let base = ".base:\n  timeout: 5m\n  before_script:\n    - npm ci\n";
    let job = "b:\n  extends: .base\n  script:\n    - npm test\n";
    assert_eq!(time(GITLAB, &format!("{base}{job}")), ON);
    let free = ".base:\n  script:\n    - npm test\n";
    let uses = "b:\n  extends: .base\n";
    assert_eq!(time(GITLAB, &format!("{free}{uses}{BOUND}")), OFFERED);
    assert_eq!(
        time(GITLAB, &format!("{free}{BOUND}")),
        ON,
        "no job uses it"
    );
    let last = ".a:\n  timeout: 5m\n.b:\n  image: x\n";
    let both = "b:\n  extends: [.a, .b]\n  script: npm test\n";
    assert_eq!(time(GITLAB, &format!("{last}{both}")), ON);
    let gone = "b:\n  extends: [.a, .gone]\n  script: npm test\n";
    assert_eq!(time(GITLAB, &format!("{last}{gone}")), told(GITLAB));
    let ring = ".a:\n  extends: .b\n.b:\n  extends: .a\nb:\n  extends: .a\n  script: npm test\n";
    assert_eq!(time(GITLAB, ring), OFFERED);
}

const DEEP: [(&str, &str, &str); 6] = [
    (
        "azure-pipelines.yml",
        "variables:\n  - template: vars.yml\nstages:\n  - stage: a\n    jobs:\n      - deployment: b\n        #\n        strategy:\n          runOnce:\n            deploy:\n              steps:\n                - ${{ if eq(1, 1) }}:\n                    - bash: npm test\n",
        "timeoutInMinutes: 9",
    ),
    (
        "azure-pipelines.yml",
        "jobs:\n  - job: a\n    steps:\n      - task: Bash@3\n        #\n        inputs:\n          targetType: inline\n          script: npm test\n",
        "timeoutInMinutes: 9",
    ),
    (
        "bitbucket-pipelines.yml",
        "definitions:\n  steps:\n    - step: &test\n        script:\n          - npm test\npipelines:\n  pull-requests:\n    '**':\n      - parallel:\n          steps:\n            - step:\n                <<: *test\n                #\n                name: a\n",
        "max-time: 9",
    ),
    (
        ".buildkite/pipeline.yml",
        "steps:\n  - group: a\n    steps:\n      - label: b\n        #\n        commands:\n          - npm ci\n          - npm test\n  - wait\n",
        "timeout_in_minutes: 9",
    ),
    (
        ".buildkite/pipeline.yml",
        "- label: b\n  #\n  command: npm test\n",
        "timeout_in_minutes: 9",
    ),
    (
        ".gitlab-ci.yml",
        "spec:\n  inputs:\n    a:\n      default: b\n---\n.a: &a\n  image: x\n  #\n.b:\n  extends: .a\n  script:\n    - npm test\nc:\n  extends: [.b]\n  stage: $[[ inputs.a ]]\n",
        "timeout: 9m",
    ),
];

#[test]
fn a_job_is_found_wherever_its_ci_keeps_it() {
    for (file, free, limit) in DEEP {
        assert_eq!(time(file, free), OFFERED, "{free}");
        let limited = free.replacen('#', limit, 1);
        assert_eq!(time(file, &limited), ON, "{limited}");
    }
    let steps = "version: 2.1\njobs:\n  a:\n    steps:\n      - when:\n          condition: x\n          steps:\n            - run: npm test\n";
    assert_eq!(time(CIRCLE, steps), OFFERED);
    let before = "version: 2.1\nworkflows:\n  w:\n    jobs:\n      - a:\n          pre-steps:\n            - run:\n                command: npm test\n";
    assert_eq!(time(CIRCLE, before), OFFERED);
    let made = "version: 2.1\nsetup: true\njobs:\n  a:\n    steps:\n      - run: ./make.sh\n";
    assert_eq!(time(CIRCLE, made), told(CIRCLE));
    let child = "b:\n  trigger:\n    include: more.yml\n";
    assert_eq!(time(GITLAB, &format!("{child}{BOUND}")), told(GITLAB));
    let usual = "default:\n  before_script:\n    - npm test\nb:\n  script: make\n";
    assert_eq!(time(GITLAB, usual), OFFERED);
}

#[test]
fn a_tag_only_the_ci_knows_is_not_told() {
    let job = |script: &str| format!("b:\n{script}{BOUND}");
    let script = "  script:\n    - !reference [.a, script]\n";
    assert_eq!(time(GITLAB, &job(script)), told(GITLAB));
    let limit = "  timeout: !reference [.a, timeout]\n  script: npm test\n";
    assert_eq!(time(GITLAB, &job(limit)), told(GITLAB));
    let held = format!("  timeout: 5m\n{script}");
    assert_eq!(time(GITLAB, &job(&held)), ON);
    let rules = "  rules:\n    - !reference [.a, rules]\n  script: make\n";
    assert_eq!(time(GITLAB, &job(rules)), ON);
}

#[test]
fn a_command_given_from_outside_is_not_told() {
    let step = |run: &str| {
        let job = format!("{LIMITED}  b:\n    steps:\n      - run: {run}\n");
        time(CI, &workflow(&job))
    };
    assert_eq!(step("${{ inputs.command }}"), told(CI));
    assert_eq!(step("echo ${{ inputs.command }}"), ON);
    let circle = "jobs:\n  b:\n    steps:\n      - run: << parameters.command >>\n";
    assert_eq!(time(CIRCLE, circle), told(CIRCLE));
}

#[test]
fn a_test_action_of_this_repository_is_not_told_without_a_limit() {
    let job = |limit: &str, action: &str| {
        let steps = format!("    steps:\n      - uses: {action}\n");
        time(CI, &workflow(&format!("{LIMITED}  b:\n{limit}{steps}")))
    };
    let action = "./.github/actions/run-tests";
    assert_eq!(job("", action), told(CI));
    assert_eq!(job("    timeout-minutes: 9\n", action), ON);
    assert_eq!(job("", "./.github/actions/setup"), ON);
    assert_eq!(job("", "dorny/test-reporter@v1"), ON);
}

#[test]
fn a_hook_of_claude_is_no_ci_for_a_linter() {
    let hooks = |command: &str, more: &[(&str, &str)]| {
        let hook = format!("{{\"type\": \"command\", \"command\": \"{command}\"}}");
        let list = format!("[{{\n\t\"matcher\": \"Edit\",\n\t\"hooks\": [{hook}]\n}}]");
        let text = format!("{{\n\t\"hooks\": {{\"PostToolUse\": {list}}}\n}}\n");
        let hook = (".claude/settings.json", text.as_str());
        let package = ("package.json", "{\"scripts\": {\"lint\": \"eslint .\"}}");
        let files = [ESLINT, ("src/a.ts", "x\n"), package, hook];
        lesson(SIZE, &[&files, more].concat())
    };
    for command in ["npx eslint .", "npm run lint", "make lint", "npx tsc"] {
        assert_eq!(hooks(command, &[]), OFFERED, "{command}");
    }
    let ci = runs("npx eslint .");
    assert_eq!(hooks("npm run lint", &[(CI, &ci)]), ON);
}

#[test]
fn windows_line_ends_and_a_mark_at_the_start_are_read() {
    let text = workflow(LIMITED);
    assert_eq!(time(CI, &text.replace('\n', "\r\n")), ON);
    assert_eq!(time(CI, &format!("\u{feff}{text}")), ON);
}

#[test]
fn words_in_a_text_are_no_aliases() {
    let body = "- **macOS** build\n            - *all* of it\n            - &x y\n";
    let step =
        "  b:\n    steps:\n      - uses: octo/release@v1\n        with:\n          body: |\n";
    let release = format!("{LIMITED}{step}            {body}");
    assert_eq!(time(CI, &workflow(&release)), ON);
    let step = "  b:\n    steps:\n      - run: |\n            cat > notes.md <<EOF\n";
    let here = format!("{LIMITED}{step}            {body}            EOF\n");
    assert_eq!(time(CI, &workflow(&here)), ON);
}

#[test]
fn a_folded_command_is_one_command() {
    let job = |run: &str| format!("  b:\n    steps:\n      - run: {run}\n");
    let folded = ">-\n          timeout 600\n          npm test";
    assert_eq!(time(CI, &workflow(&job(folded))), ON);
    let quoted = "\"npm \\\n          test\"";
    assert_eq!(time(CI, &workflow(&job(quoted))), OFFERED);
}

#[test]
fn a_test_named_by_the_matrix_is_a_test_run() {
    let job = |limit: &str, matrix: &str, run: &str| {
        let head = format!("  b:\n{limit}    strategy:\n      matrix:\n{matrix}");
        let steps = format!("    steps:\n      - run: {run}\n");
        time(CI, &workflow(&format!("{head}{steps}")))
    };
    let suites = "        os: [linux, mac]\n        suite: [build, test]\n";
    let run = "npm run ${{ matrix.suite }}";
    assert_eq!(job("", suites, run), OFFERED);
    assert_eq!(job("    timeout-minutes: 9\n", suites, run), ON);
    let given = "        include:\n          - job:\n              run: npm test\n";
    assert_eq!(job("", given, "${{ matrix.job.run }}"), OFFERED);
    let made = "        suite: ${{ fromJSON(needs.a.outputs.b) }}\n";
    assert_eq!(job("", made, "${{ matrix.suite }}"), told(CI));
}

#[test]
fn a_ci_file_that_is_no_yaml_is_not_told() {
    for broken in [
        "jobs: [\n",
        "jobs:\n  a: *gone\n",
        "a: b\n c: d\n",
        "jobs:\n  a:\n    <<: 5\n",
    ] {
        assert_eq!(time(CI, broken), told(CI), "{broken}");
        let config = [ESLINT, ("src/a.ts", "x\n"), (CI, broken)];
        assert_eq!(lesson(SIZE, &config), told(CI), "{broken}");
    }
}

#[test]
fn a_lint_command_behind_an_alias_is_a_lint_run() {
    let gitlab = |lint: &str| {
        let ci = format!("{lint}lint:\n  script: *lint\n");
        lesson(SIZE, &[ESLINT, ("src/a.ts", "x\n"), (GITLAB, &ci)])
    };
    assert_eq!(gitlab(".lint: &lint [npx eslint .]\n"), ON);
    assert_eq!(gitlab(".lint: &lint\n  - npm ci\n  - npx eslint .\n"), ON);
    assert_eq!(gitlab(".lint: &lint [npm ci]\n"), OFFERED);
}

#[test]
fn a_linter_run_by_an_action_is_not_told() {
    let job = "  lint:\n    steps:\n      - uses: norio-nomura/action-swiftlint@3.2.1\n";
    let config = (".swiftlint.yml", "file_length:\n  error: 500\n");
    let ci = workflow(job);
    let files = [config, ("Sources/A.swift", "x\n"), (CI, &ci)];
    assert_eq!(lesson(SIZE, &files), told(config.0));
    let files = [PYLINT, ("a.py", "x\n"), (CI, &ci)];
    assert_eq!(lesson(SIZE, &files), OFFERED);
}
