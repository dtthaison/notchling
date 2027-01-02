use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{runs, workflow, CI, LIMITED, SIZE, TIME};
use crate::checks::files::MAX_READ;
use crate::checks::lessons::State;
use std::sync::mpsc::channel;
use std::thread::spawn;
use std::time::Duration;

type Told = (State, Option<String>);

const ON: Told = (State::On, None);
const OFFERED: Told = (State::Offered, None);
const GITLAB: &str = ".gitlab-ci.yml";
const BOUND: &str = "ok:\n  timeout: 5m\n  script:\n    - npm test\n";
const WEB_LINT: (&str, &str) = ("package.json", r#"{"scripts": {"lint": "eslint ."}}"#);
const SOURCE: (&str, &str) = ("src/a.ts", "x\n");

fn long() -> String {
    "x\n".repeat(900)
}

fn told(file: &str) -> Told {
    (State::Unknown, Some(file.to_string()))
}

fn in_a_second(files: Vec<(String, String)>) -> Told {
    let (done, end) = channel();
    spawn(move || {
        let files = files.iter().map(|(path, text)| {
            assert!(text.len() < MAX_READ, "{}", text.len());
            (path.as_str(), text.as_str())
        });
        let files: Vec<(&str, &str)> = files.chain([ESLINT, SOURCE]).collect();
        done.send(lesson(TIME, &files)).ok();
    });
    let found = end.recv_timeout(Duration::from_secs(1));
    found.expect("a scan that ends in a second")
}

#[test]
fn a_matrix_value_that_makes_its_own_name_is_filled_once() {
    let matrix = "    strategy:\n      matrix:\n        v: ['{{matrix.v}}{{matrix.v}}$$']\n";
    let steps = "    steps:\n      - run: '${{matrix.v}}{{matrix.v}}'\n";
    let ci = workflow(&format!("{LIMITED}  b:\n{matrix}{steps}"));
    assert_eq!(in_a_second(vec![(CI.to_string(), ci)]), ON);
}

#[test]
fn a_long_list_of_templates_is_paid_for_by_every_job() {
    let names: Vec<String> = (0..5000).map(|n| format!("a{n}")).collect();
    let jobs = (0..1700).map(|n| format!("j{n}: {{extends: .b}}\n"));
    let jobs: String = jobs.collect();
    let text = format!(".b: {{extends: [{}]}}\n{jobs}", names.join(","));
    let found = in_a_second(vec![(GITLAB.to_string(), text)]);
    assert_eq!(found, told(GITLAB));
}

#[test]
fn names_are_not_held_against_every_orb() {
    let orbs: String = (0..4000).map(|n| format!("  o{n}: x\n")).collect();
    let names = "a,".repeat(4000);
    let uses = "*names, ".repeat(10);
    let jobs = format!("jobs:\n  b:\n    steps: [{uses}]\n");
    let text = format!("names: &names [{names}]\norbs:\n{orbs}{jobs}");
    let found = in_a_second(vec![(".circleci/config.yml".to_string(), text)]);
    assert_eq!(found, OFFERED);
}

#[test]
fn many_crafted_files_share_one_budget() {
    let values: Vec<String> = (0..16).map(|n| format!("v{n}")).collect();
    let values = values.join(", ");
    let matrix = format!("      matrix:\n        a: [{values}]\n        b: [{values}]\n");
    let steps = "      - run: make ${{matrix.a}} ${{matrix.b}}\n".repeat(1200);
    let ci = workflow(&format!("  b:\n    strategy:\n{matrix}    steps:\n{steps}"));
    let file = |n: usize| (format!(".github/workflows/{n}.yml"), ci.clone());
    let found = in_a_second((0..60).map(file).collect());
    assert_eq!(found, told(".github/workflows/0.yml"));
}

#[test]
fn a_lint_script_of_the_web_explains_only_what_runs_it() {
    let size = |config: (&str, &str), source: (&str, &str), command: &str| {
        lesson(SIZE, &[config, source, WEB_LINT, (CI, &runs(command))])
    };
    for command in ["make lint", "just lint", "task lint", "tox -e lint"] {
        assert_eq!(size(ESLINT, SOURCE, command), ON, "{command}");
        let python = size(PYLINT, ("app/a.py", "x\n"), command);
        assert_eq!(python, ON, "{command}");
    }
    let python = size(PYLINT, ("app/a.py", "x\n"), "npm run lint");
    assert_eq!(python, OFFERED, "that script is known to run eslint");
}

#[test]
fn a_limited_test_action_is_a_test_run() {
    let job = |limit: &str| {
        let steps = "    steps:\n      - uses: ./.github/actions/run-tests\n";
        lesson(TIME, &[(CI, &workflow(&format!("  b:\n{limit}{steps}")))])
    };
    assert_eq!(job("    timeout-minutes: 10\n"), ON);
    assert_eq!(job(""), told(CI));
}

#[test]
fn a_limited_command_that_is_hidden_is_not_told_when_there_is_no_other() {
    let hidden = "b:\n  timeout: 5m\n  script: [!reference [.test, script]]\n";
    let time = |text: &str| lesson(TIME, &[(GITLAB, text)]);
    assert_eq!(time(hidden), told(GITLAB));
    assert_eq!(time(&format!("{hidden}{BOUND}")), ON);
    let free = "c:\n  script: npm test\n";
    assert_eq!(time(&format!("{hidden}{free}")), OFFERED);
}

#[test]
fn a_limit_below_an_override_that_is_off_is_read() {
    let over = "overrides:\n  - files: '*.test.ts'\n    rules:\n      max-lines: off\n";
    let tests = over.replace("max-lines: off", "max-lines: [error, 90]");
    let rules = "rules:\n  max-lines: [error, 500]\n";
    let size = |config: &str, count: usize| {
        let long = "x\n".repeat(count);
        let config = (".eslintrc.yml", config);
        let ci = runs("npx eslint .");
        lesson(SIZE, &[config, ("src/a.ts", &long), (CI, &ci)])
    };
    assert_eq!(size(&format!("{over}{rules}"), 400), ON);
    assert_eq!(size(&format!("{over}{rules}"), 600), OFFERED);
    assert_eq!(size(&format!("{tests}{rules}"), 400), ON, "the top first");
    assert_eq!(size(over, 400), OFFERED);
}

#[test]
fn a_package_beside_a_limit_shares_it_only_by_its_name() {
    let web = ("apps/web/eslint.config.js", ESLINT.1);
    let page = ("apps/web/page.ts", "x\n");
    let admin = ("apps/admin/list.ts", "x\n");
    let ci = runs("npx eslint apps/web");
    let size = |name: &str, other: &str| {
        let package = format!("{{\"name\": \"{name}\"}}");
        let package = ("apps/web/package.json", package.as_str());
        let other = ("apps/admin/eslint.config.js", other);
        lesson(SIZE, &[web, page, package, admin, other, (CI, &ci)])
    };
    assert_eq!(size("web", "export default [];\n"), OFFERED);
    assert_eq!(size("shop", "import 'shopping';\n"), OFFERED);
    for (name, other) in [
        ("@acme/shop", "import a from '@acme/shop';\n"),
        ("@acme/shop", "import a from \"@acme/shop/lint\";\n"),
        (
            "@acme/eslint-config",
            "module.exports = { extends: '@acme' };\n",
        ),
        ("eslint-config-acme", "module.exports = {extends: 'acme'}\n"),
    ] {
        assert_eq!(size(name, other), told(web.0), "{other}");
    }
}

#[test]
fn a_nearer_flat_config_without_a_limit_is_not_told() {
    let ci = runs("npx eslint .");
    let size = |path: &str, text: &str, count: usize| {
        let long = "x\n".repeat(count);
        let page = ("apps/web/page.ts", long.as_str());
        lesson(SIZE, &[ESLINT, SOURCE, page, (path, text), (CI, &ci)])
    };
    let web = "apps/web/eslint.config.js";
    assert_eq!(size(web, "export default [];\n", 9), told(web));
    assert_eq!(size(web, "export default [];\n", 1500), OFFERED);
    let takes = "import all from '../../eslint.config.js';\nexport default all;\n";
    assert_eq!(size(web, takes, 9), ON);
    assert_eq!(size(web, ESLINT.1, 9), ON);
    let old = "module.exports = {};\n";
    assert_eq!(size("apps/web/.eslintrc.js", old, 9), ON, "they add up");
    let empty = "packages/lint/eslint.config.js";
    assert_eq!(size(empty, "export default [];\n", 9), ON, "no file there");
}

#[test]
fn a_long_file_the_config_leaves_out_is_not_over_the_limit() {
    let limit = "{ rules: { 'max-lines': ['error', 500] } }";
    let eslint = |file: &str, more: &str, path: &str| {
        let config = format!("export default [\n  {limit},\n  {more},\n];\n");
        let ci = runs("npx eslint .");
        let files = [(file, config.as_str()), SOURCE, (path, &long()), (CI, &ci)];
        lesson(SIZE, &files)
    };
    let flat = "eslint.config.js";
    let off = "{ files: ['**/*.test.ts', 'e2e/**'], rules: { 'max-lines': 'off' } }";
    assert_eq!(eslint(flat, off, "src/b.test.ts"), ON);
    assert_eq!(eslint(flat, off, "e2e/b.ts"), ON);
    assert_eq!(eslint(flat, off, "src/b.ts"), OFFERED);
    let whole = "{ files: ['**/*.ts'], rules: { 'max-lines': 0 } }";
    assert_eq!(eslint(flat, whole, "src/b.ts"), told(flat), "it reads none");
    for left_out in [
        "{ ignores: ['gen/**'] }",
        "{\n    ignores: [\n      \"gen/**\",\n    ],\n  }",
        "globalIgnores(['gen/**'])",
    ] {
        assert_eq!(eslint(flat, left_out, "gen/b.ts"), ON, "{left_out}");
        assert_eq!(eslint(flat, left_out, "src/b.ts"), OFFERED, "{left_out}");
    }
    for other in [
        "{ ignores: ['gen/**'], rules: { 'no-console': 'error' } }",
        "{ files: ['gen/**'], rules: {} }, { rules: { 'max-lines': 'off' } }",
        "{ files: ['gen/**'], rules: { 'max-lines': ['error', 600] } }",
        "{ ignores: ['*.ts'] }",
        "{ ignores: ['gen/**', '!gen/b.ts'] }",
    ] {
        assert_eq!(eslint(flat, other, "gen/b.ts"), OFFERED, "{other}");
    }
    let old = "{ ignorePatterns: ['*.gen.ts'], a: 1 }";
    assert_eq!(eslint(".eslintrc.js", old, "src/b.gen.ts"), ON);
    let swift = |path: &str| {
        let config = "excluded:\n  - Pods\n  - ./Gen\nfile_length:\n  error: 500\n";
        let ci = runs("swiftlint");
        let source = ("Sources/A.swift", "x\n");
        let config = (".swiftlint.yml", config);
        lesson(SIZE, &[config, source, (path, &long()), (CI, &ci)])
    };
    assert_eq!(swift("Pods/B.swift"), ON);
    assert_eq!(swift("Gen/x/B.swift"), ON);
    assert_eq!(swift("Sources/Gen/B.swift"), OFFERED);
}

#[test]
fn a_command_given_to_an_action_is_a_lint_run() {
    let ci = |with: &str| {
        let step = format!("      - uses: nick-fields/retry@v3\n        with:\n{with}");
        let ci = workflow(&format!("  lint:\n    steps:\n{step}"));
        lesson(SIZE, &[ESLINT, SOURCE, (CI, &ci)])
    };
    assert_eq!(ci("          command: npx eslint .\n"), ON);
    assert_eq!(ci("          args: npx eslint .\n"), ON);
    assert_eq!(ci("          name: npx eslint .\n"), OFFERED);
}

#[test]
fn a_clean_install_runs_no_script_named_ci() {
    let size = |command: &str| {
        let package = ("package.json", r#"{"scripts": {"ci": "eslint ."}}"#);
        lesson(SIZE, &[ESLINT, SOURCE, package, (CI, &runs(command))])
    };
    for command in ["npm ci", "pnpm ci", "bun ci"] {
        assert_eq!(size(command), OFFERED, "{command}");
    }
    for command in ["npm run ci", "yarn ci", "npm ci && npm run ci"] {
        assert_eq!(size(command), ON, "{command}");
    }
}

#[test]
fn a_reference_in_the_same_file_is_read() {
    let time = |text: &str| lesson(TIME, &[(GITLAB, &format!("{text}{BOUND}"))]);
    let used = "b:\n  script:\n    - !reference [.a, script]\n";
    assert_eq!(time(&format!(".a:\n  script: [make]\n{used}")), ON);
    let free = ".a:\n  script:\n    - npm test\n";
    assert_eq!(time(&format!("{free}{used}")), OFFERED);
    let whole = "b:\n  script: !reference [.a, script]\n";
    assert_eq!(time(&format!("{free}{whole}")), OFFERED);
    let limited = "b:\n  timeout: 5m\n  script: !reference [.a, script]\n";
    assert_eq!(time(&format!("{free}{limited}")), ON);
    let below = ".c:\n  extends: .a\nb:\n  script: !reference [.c, script]\n";
    assert_eq!(time(&format!("{free}{below}")), OFFERED);
    let ring = ".a:\n  script: !reference [.a, script]\n";
    assert_eq!(time(&format!("{ring}{used}")), told(GITLAB));
    for hidden in ["[.a, gone]", "[.a]", "[.gone, script]"] {
        let used = format!("b:\n  script: !reference {hidden}\n");
        assert_eq!(time(&format!("{free}{used}")), told(GITLAB), "{hidden}");
    }
}

#[test]
fn a_template_of_gitlab_that_only_scans_hides_nothing() {
    let time = |include: &str| lesson(TIME, &[(GITLAB, &format!("include:{include}{BOUND}"))]);
    for include in [
        "\n  - template: Security/SAST.gitlab-ci.yml\n  - template: Jobs/Secret-Detection.gitlab-ci.yml\n",
        "\n  template: Workflows/MergeRequest-Pipelines.gitlab-ci.yml\n",
    ] {
        assert_eq!(time(include), ON, "{include}");
    }
    for include in [
        "\n  - template: Security/SAST.gitlab-ci.yml\n  - local: ci/test.yml\n",
        "\n  - template: Auto-DevOps.gitlab-ci.yml\n",
        "\n  - template: Jobs/Test.gitlab-ci.yml\n",
        "\n  - local: Security/SAST.gitlab-ci.yml\n",
        " ci/test.yml\n",
    ] {
        assert_eq!(time(include), told(GITLAB), "{include}");
    }
}

#[test]
fn a_step_that_tests_without_a_command_is_a_test_run() {
    let github = |with: &str| {
        let step = "      - uses: cypress-io/github-action@v6\n";
        let job = format!("{LIMITED}  e2e:\n    steps:\n{step}{with}");
        lesson(TIME, &[(CI, &workflow(&job))])
    };
    assert_eq!(github(""), OFFERED);
    assert_eq!(
        github("        with:\n          browser: chrome\n"),
        OFFERED
    );
    assert_eq!(github("        with:\n          runTests: false\n"), ON);
    let azure = |limit: &str, command: &str| {
        let step = format!(
            "      - task: DotNetCoreCLI@2\n        inputs:\n          command: {command}\n"
        );
        let text = format!("jobs:\n  - job: a\n{limit}    steps:\n{step}");
        lesson(TIME, &[("azure-pipelines.yml", &text)])
    };
    assert_eq!(azure("    timeoutInMinutes: 9\n", "test"), ON);
    assert_eq!(azure("", "test"), OFFERED);
    let build = azure("    timeoutInMinutes: 9\n", "build");
    assert_eq!(build, OFFERED, "no test at all");
}
