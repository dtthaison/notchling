use super::limits_review_tests::{lesson, ESLINT};
use super::limits_tests::{workflow, CI, LIMITED, SIZE, TIME};
use crate::checks::lessons::State;

type Told = (State, Option<String>);

const ON: Told = (State::On, None);
const OFFERED: Told = (State::Offered, None);
const GITLAB: &str = ".gitlab-ci.yml";
const BOUND: &str = "ok:\n  timeout: 5m\n  script:\n    - npm test\n";
const SOURCE: (&str, &str) = ("src/a.ts", "x\n");

fn told(file: &str) -> Told {
    (State::Unknown, Some(file.to_string()))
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
