use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{workflow, CI, SIZE};
use super::linters_tests::{size, told, File, Told, OFFERED, ON, SWIFT, TS};

const CIRCLE: &str = ".circleci/config.yml";
const GITLAB: &str = ".gitlab-ci.yml";
const WEB: File = ("web/a.js", "x\n");
const API: File = ("api/b.js", "x\n");

fn in_gitlab(files: &[File], text: &str) -> Told {
    lesson(SIZE, &[&[ESLINT], files, &[(GITLAB, text)]].concat())
}

#[test]
fn a_folder_changed_before_the_script_holds_for_the_script() {
    let state = |text: &str| in_gitlab(&[WEB, API], text);
    for (text, want) in [
        (
            "lint:\n  before_script: [npm ci]\n  script: npx eslint .\n",
            ON,
        ),
        (
            "lint:\n  before_script: [cd web, npm ci]\n  script: npx eslint .\n",
            told(ESLINT.0),
        ),
        (
            "lint:\n  script: npx eslint .\n  before_script: [cd web, npm ci]\n",
            told(ESLINT.0),
        ),
        (
            "default:\n  before_script: [cd web]\nlint:\n  script: npx eslint .\n",
            told(ESLINT.0),
        ),
    ] {
        assert_eq!(state(text), want, "{text}");
    }
    let packages = [
        WEB,
        API,
        ("package.json", "{\"scripts\": {\"lint\": \"prettier .\"}}"),
        (
            "web/package.json",
            "{\"scripts\": {\"lint\": \"eslint .\"}}",
        ),
    ];
    let script = "lint:\n  before_script: [cd web, npm ci]\n  script: npm run lint\n";
    assert_eq!(in_gitlab(&packages, script), told(ESLINT.0));
}

#[test]
fn a_checkout_into_a_path_hides_the_folder_of_a_job() {
    let state = |checkout: &str| {
        let steps = format!("    steps:\n      - {checkout}\n      - run: npx eslint .\n");
        let job = format!("jobs:\n  lint:\n    working_directory: ~/project/web\n{steps}");
        lesson(SIZE, &[ESLINT, WEB, API, (CIRCLE, &job)])
    };
    assert_eq!(state("checkout"), ON);
    let path = "checkout:\n          path: ~/project";
    assert_eq!(state(path), told(ESLINT.0));
}

#[test]
fn only_the_last_command_of_a_gitlab_string_counts() {
    for (script, want) in [
        (" |\n    npx eslint .\n    npm test\n", told(ESLINT.0)),
        (" |\n    npm ci\n    npx eslint .\n", ON),
        (" |\n    set -e\n    npx eslint .\n    npm test\n", ON),
        (
            " |\n    set -e\n    set +e\n    npx eslint .\n    npm test\n",
            told(ESLINT.0),
        ),
        (" npx eslint .; npm test\n", told(ESLINT.0)),
        (" set -e; npx eslint .; npm test\n", ON),
        ("\n    - npx eslint .\n    - npm test\n", ON),
        (
            "\n    - |\n      npx eslint .\n      npm test\n    - npm run build\n",
            told(ESLINT.0),
        ),
        (
            "\n    - |\n      npm ci\n      npx eslint .\n    - npm test\n",
            ON,
        ),
    ] {
        let text = format!("lint:\n  script:{script}");
        assert_eq!(in_gitlab(&[TS], &text), want, "{text}");
    }
}

#[test]
fn extensions_of_a_run_replace_those_of_an_old_config() {
    let config = "{\"extends\": [\"plugin:@typescript-eslint/recommended\"], \"rules\": {\"max-lines\": [\"error\", 1000]}}\n";
    let old: File = (".eslintrc.json", config);
    let page: File = ("src/b.tsx", "x\n");
    for (command, want) in [
        ("npx eslint .", ON),
        ("npx eslint . --ext .ts", told(old.0)),
        ("npx eslint . --ext .ts,.tsx", ON),
    ] {
        assert_eq!(size(&[old, TS, page], command), want, "{command}");
        let flat = size(&[ESLINT, TS, page], command);
        assert_eq!(flat, ON, "{command}: a flat config adds them");
    }
}

#[test]
fn files_of_any_other_language_count_as_not_read() {
    let scripts = ["a", "b", "c"].map(|name| format!("web/{name}.js"));
    for end in ["cs", "vue", "svelte", "scala", "m"] {
        let state = |count: usize| {
            let others: Vec<String> = (0..count).map(|n| format!("app/{n}.{end}")).collect();
            let names = scripts.iter().chain(&others);
            let files: Vec<File> = names.map(|name| (name.as_str(), "x\n")).collect();
            size(&[&[ESLINT], &files[..]].concat(), "npx eslint .")
        };
        assert_eq!(state(3), ON, "{end}: as many as the linter reads");
        assert_eq!(state(4), told(ESLINT.0), "{end}");
    }
}

#[test]
fn an_xcode_build_may_run_swiftlint() {
    let app: File = ("Sources/A.swift", "x\n");
    let build = "set -o pipefail && xcodebuild test -scheme Shop | xcpretty";
    assert_eq!(size(&[SWIFT, app], build), told(SWIFT.0));
    assert_eq!(size(&[SWIFT, app], "swift build"), OFFERED);
    assert_eq!(size(&[app], build), OFFERED, "no config names it");
    let python: File = ("app/a.py", "x\n");
    assert_eq!(size(&[PYLINT, python], build), OFFERED, "not pylint");
    let both = "swiftlint --strict && xcodebuild test";
    assert_eq!(size(&[SWIFT, app], both), ON);
}

#[test]
fn an_action_of_this_repository_may_lint_whatever_its_name() {
    let state = |files: &[File]| {
        let job = "  lint:\n    steps:\n      - uses: ./.github/actions/checks\n";
        lesson(SIZE, &[files, &[(CI, &workflow(job))]].concat())
    };
    assert_eq!(state(&[ESLINT, TS]), told(ESLINT.0));
    assert_eq!(state(&[TS]), OFFERED);
}

#[test]
fn a_windows_job_goes_on_after_a_failure() {
    let state = |head: &str, run: &str| {
        let text = workflow(&format!("  lint:\n{head}    steps:\n      - run: {run}\n"));
        lesson(SIZE, &[ESLINT, TS, (CI, &text)])
    };
    let matrix = |all: &str| {
        format!("    strategy:\n      matrix:\n        os: [{all}]\n    runs-on: ${{{{ matrix.os }}}}\n")
    };
    let windows = "    runs-on: windows-latest\n";
    let two = "|\n          npx eslint .\n          npm test";
    for (head, run, want) in [
        ("    runs-on: ubuntu-latest\n", two, ON),
        (windows, two, told(ESLINT.0)),
        (windows, "npx eslint .", ON),
        (windows, "|\n          npm ci\n          npx eslint .", ON),
        ("    runs-on: [self-hosted, Windows]\n", two, told(ESLINT.0)),
        (
            "    runs-on:\n      group: big\n      labels: windows-8-cores\n",
            two,
            told(ESLINT.0),
        ),
        (&matrix("windows-2022, windows-2025"), two, told(ESLINT.0)),
        (&matrix("ubuntu-latest, windows-latest"), two, ON),
    ] {
        assert_eq!(state(head, run), want, "{head}{run}");
    }
    let bash = format!("{two}\n        shell: bash");
    assert_eq!(state(windows, &bash), ON);
    let usual = format!("{windows}    defaults:\n      run:\n        shell: bash\n");
    assert_eq!(state(&usual, two), ON);
}

#[test]
fn an_ignore_list_in_the_package_is_not_plain() {
    let config = "{\"rules\": {\"max-lines\": [\"error\", 1000]}}\n";
    let state = |package: &str| {
        let files = [
            (".eslintrc.json", config),
            ("src/a.js", "x\n"),
            ("package.json", package),
        ];
        size(&files, "npx eslint .")
    };
    assert_eq!(state("{\"name\": \"shop\"}"), ON);
    let list = "{\"name\": \"shop\", \"eslintIgnore\": [\"src\"]}";
    assert_eq!(state(list), told(".eslintrc.json"));
}

#[test]
fn a_dotted_key_of_pylint_is_read_by_its_last_part() {
    let state = |line: &str| {
        let text = format!("[tool.pylint]\nmax-module-lines = 1000\n{line}\n");
        size(
            &[("pyproject.toml", &text), ("app/a.py", "x\n")],
            "pylint app",
        )
    };
    assert_eq!(state("messages_control.disable = [\"fixme\"]"), ON);
    for line in [
        "messages_control.disable = [\"C\"]",
        "\"messages control\".disable = [\"C0302\"]",
        "main.ignore = [\"app\"]",
    ] {
        assert_eq!(state(line), told("pyproject.toml"), "{line}");
    }
}
