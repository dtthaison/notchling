use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{card, evidence, runs, workflow, CI, SIZE};
use super::linters_tests::{rows, size, told, File, Told, OFFERED, ON, SWIFT, TS};

const PY: File = ("app/a.py", "x\n");
const APP: File = ("Sources/A.swift", "x\n");
const AZURE: &str = "azure-pipelines.yml";
const BITBUCKET: &str = "bitbucket-pipelines.yml";
const BUILDKITE: &str = ".buildkite/pipeline.yml";
const CIRCLE: &str = ".circleci/config.yml";
const GITLAB: &str = ".gitlab-ci.yml";
const PRE_COMMIT: &str = ".pre-commit-config.yaml";
const EXTENSIONS: &str =
    "eslint.org/docs/latest/use/configure/configuration-files, eslint.org/docs/v8.x/use/command-line-interface#--ext";

fn in_ci(path: &str, text: &str) -> Told {
    lesson(SIZE, &[ESLINT, TS, (path, text)])
}

fn python(files: &[File], command: &str) -> Told {
    size(&[&[PYLINT, PY], files].concat(), command)
}

#[test]
fn a_step_or_job_that_may_fail_is_not_told() {
    let github = |job: &str, step: &str| {
        let steps = format!("    steps:\n      - run: npx eslint .\n{step}");
        in_ci(CI, &workflow(&format!("  lint:\n{job}{steps}")))
    };
    let (job, step) = ("    continue-on-error: ", "        continue-on-error: ");
    assert_eq!(github("", ""), ON);
    for (value, want) in [
        ("false", ON),
        ("true", told(ESLINT.0)),
        ("${{ matrix.next }}", told(ESLINT.0)),
    ] {
        assert_eq!(github(&format!("{job}{value}\n"), ""), want, "{value}");
        assert_eq!(github("", &format!("{step}{value}\n")), want, "{value}");
    }
    let beside = "      - run: npm audit\n        continue-on-error: true\n";
    assert_eq!(github("", beside), ON, "only the other step may fail");

    let gitlab = |more: &str| in_ci(GITLAB, &format!("lint:\n  script: npx eslint .\n{more}"));
    for (more, want) in [
        ("  allow_failure: false\n", ON),
        ("  allow_failure: true\n", told(ESLINT.0)),
        ("  allow_failure:\n    exit_codes: 1\n", told(ESLINT.0)),
        ("  when: always\n", ON),
        ("  when: manual\n", told(ESLINT.0)),
        ("  rules:\n    - if: $CI\n", ON),
        (
            "  rules:\n    - if: $CI\n      allow_failure: true\n",
            told(ESLINT.0),
        ),
        (
            "  extends: .soft\n.soft:\n  allow_failure: true\n",
            told(ESLINT.0),
        ),
    ] {
        assert_eq!(gitlab(more), want, "{more}");
    }
    let after = "lint:\n  script: npm ci\n  after_script:\n    - npx eslint .\n";
    assert_eq!(in_ci(GITLAB, after), told(ESLINT.0));

    for (path, text, soft) in [
        (
            AZURE,
            "jobs:\n  - job: lint\n    steps:\n      - script: npx eslint .\n",
            "        continueOnError: true\n",
        ),
        (
            AZURE,
            "jobs:\n  - job: lint\n    steps:\n      - script: npx eslint .\n",
            "    continueOnError: true\n",
        ),
        (
            BUILDKITE,
            "steps:\n  - command: npx eslint .\n",
            "    soft_fail: true\n",
        ),
        (
            BUILDKITE,
            "steps:\n  - command: npx eslint .\n",
            "    soft_fail:\n      - exit_status: 1\n",
        ),
        (
            BITBUCKET,
            "pipelines:\n  default:\n    - step:\n        script:\n          - npx eslint .\n",
            "        on-fail:\n          strategy: ignore\n",
        ),
    ] {
        assert_eq!(in_ci(path, text), ON, "{text}");
        let text = format!("{text}{soft}");
        assert_eq!(in_ci(path, &text), told(ESLINT.0), "{text}");
    }
    let circle = "jobs:\n  lint:\n    steps:\n      - run: npx eslint .\n";
    assert_eq!(in_ci(CIRCLE, circle), ON);
}

#[test]
fn a_pipe_after_the_linter_needs_pipefail() {
    let state = |command: &str| size(&[ESLINT, TS], command);
    for (command, want) in [
        ("npx eslint . | tee log", told(ESLINT.0)),
        ("npx eslint . 2>&1 | tee log", told(ESLINT.0)),
        ("set -o pipefail && npx eslint . | tee log", ON),
        (
            "|\n          set -euo pipefail\n          npx eslint . | tee log",
            ON,
        ),
        (
            "|\n          set -o pipefail\n          set +o pipefail\n          npx eslint . | tee log",
            told(ESLINT.0),
        ),
        ("npx eslint . | tee log\n        shell: bash", ON),
        (
            "npx eslint . | tee log\n        shell: bash -e {0}",
            told(ESLINT.0),
        ),
        ("npx eslint . > log 2>&1", ON),
        ("npx eslint . && npm test | tee log", ON),
        ("cat list | sort; npx eslint .", ON),
    ] {
        assert_eq!(state(command), want, "{command}");
    }
}

#[test]
fn a_shell_that_goes_on_after_a_failure_is_not_told() {
    let state = |command: &str| size(&[ESLINT, TS], command);
    let lines = |lines: &[&str]| state(&format!("|\n          {}", lines.join("\n          ")));
    for (found, want) in [
        (lines(&["npx eslint .", "npm test"]), ON),
        (lines(&["npx eslint . && npx tsc"]), ON),
        (
            lines(&["npx eslint . && npx tsc", "npm test"]),
            told(ESLINT.0),
        ),
        (
            lines(&["set +e", "npx eslint .", "npm test"]),
            told(ESLINT.0),
        ),
        (state("npx eslint . &"), told(ESLINT.0)),
        (state("if npx eslint .; then echo ok; fi"), told(ESLINT.0)),
        (state("if ! npx eslint .; then exit 1; fi"), ON),
        (
            lines(&["npx eslint .", "npm test\n        shell: bash {0}"]),
            told(ESLINT.0),
        ),
    ] {
        assert_eq!(found, want);
    }
    let azure = |lines: &str| in_ci(AZURE, &format!("steps:\n  - script: |\n{lines}"));
    for (lines, want) in [
        ("      npm ci\n      npx eslint .\n", ON),
        ("      npx eslint .\n      npm test\n", told(ESLINT.0)),
        ("      set -e\n      npx eslint .\n      npm test\n", ON),
    ] {
        assert_eq!(azure(lines), want, "{lines}");
    }
    let listed = "lint:\n  script:\n    - npx eslint . && npx tsc\n    - npm test\n";
    assert_eq!(in_ci(GITLAB, listed), told(ESLINT.0));
    let hook = "#!/bin/sh\nnpx eslint .\nnpm test\n";
    assert_eq!(in_ci(".husky/pre-commit", hook), ON, "husky runs sh -e");
    assert_eq!(in_ci("githooks/pre-commit", hook), told(ESLINT.0));
}

#[test]
fn what_lets_a_failure_pass_is_kept_for_the_script_it_runs() {
    let state = |script: &str, command: &str| {
        let scripts = format!("{{\"scripts\": {{\"lint\": \"{script}\"}}}}");
        size(&[ESLINT, TS, ("package.json", &scripts)], command)
    };
    for (script, command, want) in [
        ("eslint . && tsc", "npm run lint", ON),
        ("eslint . ; tsc", "npm run lint", told(ESLINT.0)),
        ("eslint . | tee log", "npm run lint", told(ESLINT.0)),
        ("eslint .", "npm run lint || true", told(ESLINT.0)),
        ("eslint .", "npm run lint | tee log", told(ESLINT.0)),
        (
            "eslint .",
            "npm run lint\n        continue-on-error: true",
            told(ESLINT.0),
        ),
    ] {
        assert_eq!(state(script, command), want, "{script}: {command}");
    }
    let make = |recipe: &str, command: &str| {
        let text = format!("lint:\n\t{recipe}\n");
        size(&[PYLINT, PY, ("Makefile", &text)], command)
    };
    for (recipe, command, want) in [
        ("@pylint app", "make lint", ON),
        ("-pylint app", "make lint", told(PYLINT.0)),
        ("@-pylint app", "make lint", told(PYLINT.0)),
        ("pylint app", "make -i lint", told(PYLINT.0)),
        ("pylint app", "make --ignore-errors lint", told(PYLINT.0)),
    ] {
        assert_eq!(make(recipe, command), want, "{recipe}: {command}");
    }
}

#[test]
fn every_own_file_lies_under_the_paths_of_a_run() {
    let test: File = ("tests/b.py", "x\n");
    for (command, want) in [
        ("pylint app", told(PYLINT.0)),
        ("pylint app tests", ON),
        ("pylint app/a.py ./tests/", ON),
        ("pylint app && pylint tests", ON),
        ("pylint app -j 4 tests", ON),
        ("pylint app -j tests", told(PYLINT.0)),
        ("pylint ap tests", told(PYLINT.0)),
        ("pylint $PATHS", told(PYLINT.0)),
        ("pylint app/* tests/*", told(PYLINT.0)),
        ("pylint", told(PYLINT.0)),
        ("pylint $(git ls-files '*.py')", ON),
        ("pylint $(git ls-files)", ON),
        ("pylint $(git ls-files 'app/*.py')", told(PYLINT.0)),
        ("cd app && pylint $(git ls-files '*.py')", told(PYLINT.0)),
        (
            "docker run -v ./app:/code registry.example/pylint:3 app tests",
            told(PYLINT.0),
        ),
    ] {
        assert_eq!(python(&[test], command), want, "{command}");
    }
    let script: File = ("scripts/b.js", "x\n");
    for (command, want) in [
        ("npx eslint src", told(ESLINT.0)),
        ("npx eslint src scripts", ON),
        ("npx eslint .", ON),
        ("npx eslint", ON),
        ("cd src && npx eslint .", told(ESLINT.0)),
    ] {
        assert_eq!(size(&[ESLINT, TS, script], command), want, "{command}");
    }
    let tests: File = ("Tests/B.swift", "x\n");
    for (command, want) in [
        ("swiftlint", ON),
        ("swiftlint lint --reporter json --strict", ON),
        ("swiftlint lint Sources", told(SWIFT.0)),
        ("swiftlint lint Sources Tests", ON),
    ] {
        assert_eq!(size(&[SWIFT, APP, tests], command), want, "{command}");
    }
}

#[test]
fn pylint_goes_only_into_packages_unless_told_to() {
    let deep: File = ("app/jobs/b.py", "x\n");
    let package: File = ("app/jobs/__init__.py", "");
    let config = format!("[MAIN]\nrecursive=yes\n{}", PYLINT.1);
    assert_eq!(python(&[deep], "pylint app"), told(PYLINT.0));
    assert_eq!(python(&[deep, package], "pylint app"), ON);
    assert_eq!(python(&[deep], "pylint --recursive=y app"), ON);
    assert_eq!(python(&[deep], "pylint --recursive=n app"), told(PYLINT.0));
    assert_eq!(python(&[deep], "pylint $(git ls-files '*.py')"), ON);
    let files = [(PYLINT.0, config.as_str()), PY, deep];
    assert_eq!(size(&files, "pylint app"), ON);
}

#[test]
fn eslint_reads_only_the_extensions_of_its_run() {
    let flat = "export default [{ rules: { 'max-lines': ['error', 1000] } }];\n";
    let typed = "import tseslint from 'typescript-eslint';\nexport default [...tseslint.configs.strict, { rules: { 'max-lines': ['error', 1000] } }];\n";
    let base = typed.replace("strict", "base");
    let old = "{\"rules\": {\"max-lines\": [\"error\", 1000]}}\n";
    let old_typed = "{\"extends\": [\"plugin:@typescript-eslint/recommended\"], \"rules\": {\"max-lines\": [\"error\", 1000]}}\n";
    let (new_name, old_name) = (ESLINT.0, ".eslintrc.json");
    let all = "npx eslint .";
    for (name, config, source, command, reads) in [
        (new_name, flat, "a.js", all, true),
        (new_name, flat, "a.mjs", all, true),
        (new_name, flat, "a.cjs", all, true),
        (new_name, flat, "a.jsx", all, false),
        (new_name, flat, "a.ts", all, false),
        (new_name, flat, "a.ts", "npx eslint . --ext .ts", true),
        (new_name, flat, "a.js", "npx eslint . --ext .ts", true),
        (new_name, typed, "a.ts", all, true),
        (new_name, typed, "a.tsx", all, true),
        (new_name, typed, "a.jsx", all, false),
        (new_name, &base, "a.ts", all, false),
        (old_name, old, "a.js", all, true),
        (old_name, old, "a.cjs", all, false),
        (old_name, old, "a.ts", all, false),
        (old_name, old, "a.ts", "npx eslint --ext js,.ts .", true),
        (
            old_name,
            old,
            "a.ts",
            "npx eslint --ext=.js --ext .ts .",
            true,
        ),
        (old_name, old, "a.js", "npx eslint --ext .ts .", false),
        (old_name, old_typed, "a.ts", all, true),
        (old_name, old, "a.js", "npx eslint", false),
    ] {
        let found = size(&[(name, config), (source, "x\n")], command);
        let want = if reads { ON } else { told(name) };
        assert_eq!(found, want, "{name} {source} {command}: {EXTENSIONS}");
    }
}

#[test]
fn a_hook_gives_the_linter_its_own_files() {
    let hook = |top: &str, more: &str, files: &[File]| {
        let text = format!("{top}repos:\n  - repo: x\n    hooks:\n      - id: pylint\n{more}");
        lesson(SIZE, &[&[PYLINT, PY, (PRE_COMMIT, &text)], files].concat())
    };
    assert_eq!(hook("", "", &[("tests/unit/b.py", "x\n")]), ON);
    for (top, more) in [
        ("exclude: ^app/\n", ""),
        ("", "        exclude: ^app/\n"),
        ("", "        files: ^src/\n"),
        ("", "        stages: [manual]\n"),
        ("", "        pass_filenames: false\n"),
    ] {
        assert_eq!(hook(top, more, &[]), told(PYLINT.0), "{top}{more}");
    }
    let eslint = "repos:\n  - repo: x\n    hooks:\n      - id: eslint\n";
    assert_eq!(
        in_ci(PRE_COMMIT, eslint),
        told(ESLINT.0),
        "no .ts by default"
    );
    let files = [ESLINT, ("src/a.js", "x\n"), (PRE_COMMIT, eslint)];
    assert_eq!(lesson(SIZE, &files), ON);
}

#[test]
fn most_files_without_a_linter_are_not_told() {
    let names: Vec<String> = (0..3).map(|n| format!("api/{n}.py")).collect();
    let python: Vec<File> = names.iter().map(|name| (name.as_str(), "x\n")).collect();
    let page: File = ("web/b.ts", "x\n");
    let state = |more: &[File]| size(&[&[ESLINT, TS, page], more].concat(), "npx eslint .");
    assert_eq!(state(&python[..2]), ON, "as many as the linter reads");
    assert_eq!(state(&python), told(ESLINT.0));
    let long = rows(1001);
    let long = [&python[..], &[("api/big.py", long.as_str())]].concat();
    assert_eq!(state(&long), OFFERED);
}

#[test]
fn a_task_behind_exec_may_lint() {
    for (command, want) in [
        ("pnpm exec nx affected -t lint", told(ESLINT.0)),
        ("pnpm exec turbo run lint", told(ESLINT.0)),
        ("npm exec -- nx affected -t lint", told(ESLINT.0)),
        ("yarn exec lerna run lint", told(ESLINT.0)),
        ("pnpm exec tsc", OFFERED),
        ("npm exec -- prettier --check .", OFFERED),
        ("pnpm exec eslint .", ON),
        ("npm exec -- eslint .", ON),
    ] {
        assert_eq!(size(&[ESLINT, TS], command), want, "{command}");
    }
}

#[test]
fn an_ignore_list_that_meets_no_own_file_is_plain() {
    let eslint = |ignores: &str, more: File| {
        let text = format!("export default [{{ ignores: [{ignores}] }}, {{ rules: {{ 'max-lines': ['error', 1000] }} }}];\n");
        size(
            &[(ESLINT.0, &text), ("src/a.js", "x\n"), more],
            "npx eslint .",
        )
    };
    let other: File = ("gen/b.js", "x\n");
    for (ignores, want) in [
        ("'dist'", ON),
        ("'dist/**', '**/build/', './out', 'src/*.test.js'", ON),
        ("'gen'", told(ESLINT.0)),
        ("'gen/**'", told(ESLINT.0)),
        ("'./gen/'", told(ESLINT.0)),
        ("'**/*.js'", told(ESLINT.0)),
        ("'dist', '!dist/keep.js'", told(ESLINT.0)),
        ("'{dist,out}'", told(ESLINT.0)),
        ("'../dist'", told(ESLINT.0)),
        ("more", told(ESLINT.0)),
    ] {
        assert_eq!(eslint(ignores, other), want, "{ignores}");
    }
    let old = |config: &str, more: &[File]| {
        let text = format!("{config}rules:\n  max-lines: [error, 1000]\n");
        let files = [(".eslintrc.yml", text.as_str()), ("src/a.js", "x\n")];
        size(&[&files, more].concat(), "npx eslint .")
    };
    let unsure = told(".eslintrc.yml");
    assert_eq!(old("root: true\n", &[]), ON);
    assert_eq!(old("ignorePatterns: [dist, '*.gen.js']\n", &[]), ON);
    assert_eq!(old("ignorePatterns: src\n", &[]), unsure);
    assert_eq!(old("", &[(".eslintignore", "# made\ndist\n")]), ON);
    assert_eq!(old("", &[(".eslintignore", "dist\nsrc/a.js\n")]), unsure);
    assert_eq!(old("", &[(".prettierrc.js", "x\n")]), unsure);

    let swift = |lists: &str, more: File| {
        let text = format!("{lists}{}", SWIFT.1);
        size(&[(SWIFT.0, &text), APP, more], "swiftlint")
    };
    for (lists, more, want) in [
        ("excluded: [Pods]\n", APP, ON),
        ("excluded:\n  - Pods\n  - .build\n", APP, ON),
        (
            "excluded: [Tests]\n",
            ("Tests/B.swift", "x\n"),
            told(SWIFT.0),
        ),
        ("included: [Sources]\n", APP, ON),
        (
            "included: [Sources]\n",
            ("Tests/B.swift", "x\n"),
            told(SWIFT.0),
        ),
        ("included: [Sources, Tests]\n", ("Tests/B.swift", "x\n"), ON),
        ("included: ['S*']\n", APP, told(SWIFT.0)),
        ("included: *all\n", APP, told(SWIFT.0)),
    ] {
        assert_eq!(swift(lists, more), want, "{lists}");
    }
}

const GENERATED: &str = "[MAIN]\nanalyse-fallback-blocks=no\nfail-on=\n\n# a score\nfail-under=10\nignore=CVS\nignore-paths=\nignore-patterns=^\\.#\nignored-modules=\njobs=1\nrecursive=no\n\n[FORMAT]\nexpected-line-ending-format=\nignore-long-lines=^\\s*(# )?<?https?://\\S+>?$\nmax-line-length=100\nmax-module-lines=1000\n\n[MESSAGES CONTROL]\ndisable=raw-checker-failed,\n        bad-inline-option,\n        use-symbolic-message-instead\nenable=\n\n[REPORTS]\nevaluation=max(0, 0 if fatal else 10.0 - ((float(5 * error + warning + refactor + convention) / statement) * 10))\n";

#[test]
fn the_file_pylint_makes_is_plain() {
    let state = |text: &str| size(&[(PYLINT.0, text), PY], "pylint app");
    assert_eq!(state(GENERATED), ON);
    for (from, to, want) in [
        ("ignore=CVS", "ignore=CVS,made", ON),
        ("ignore=CVS", "ignore=CVS,\n    app", told(PYLINT.0)),
        ("ignore=CVS", "ignore=a.py", told(PYLINT.0)),
        ("ignore-paths=", "ignore-paths=\n    app/.*", told(PYLINT.0)),
        ("ignore-paths=", "ignore-paths=^made/.*$", told(PYLINT.0)),
        ("=^\\.#", "=^a.*", told(PYLINT.0)),
        ("fail-under=10", "fail-under=9.5", told(PYLINT.0)),
        ("10.0 - ((", "10.0 - 0 * ((", told(PYLINT.0)),
        ("bad-inline-option", "too-many-lines", told(PYLINT.0)),
        ("fail-on=", "exit-zero=yes", told(PYLINT.0)),
    ] {
        assert!(GENERATED.contains(from), "{from}");
        let text = GENERATED.replacen(from, to, 1);
        assert_eq!(state(&text), want, "{to}");
    }
    let toml = "[tool.pylint.main]\nfail-under = 10\nignore = [\"CVS\"]\nignore-patterns = [\"^\\\\.#\"]\n[tool.pylint.format]\nmax-module-lines = 1000\n";
    assert_eq!(size(&[("pyproject.toml", toml), PY], "pylint app"), ON);
}

#[test]
fn a_linter_with_a_limit_of_its_own_is_on_without_a_setting() {
    let quiet = "disabled_rules: [todo]\n";
    for (config, source, command) in [
        (None, APP, "swiftlint --strict"),
        (Some((SWIFT.0, quiet)), APP, "swiftlint --strict"),
        (None, PY, "pylint app"),
        (Some((PYLINT.0, "[MAIN]\njobs=2\n")), PY, "pylint app"),
    ] {
        let config: Vec<File> = config.into_iter().collect();
        let long = rows(1001);
        let with =
            |more: &[File], command: &str| size(&[&config[..], &[source], more].concat(), command);
        assert_eq!(with(&[], command), ON, "{command}");
        let folder = source.0.split('/').next().unwrap();
        let end = source.0.rsplit('.').next().unwrap();
        let big = format!("{folder}/big.{end}");
        assert_eq!(with(&[(&big, &rows(1000))], command), ON, "{command}");
        assert_eq!(with(&[(&big, &long)], command), OFFERED, "{command}");
        assert_eq!(with(&[], "npx tsc"), OFFERED, "{command} is not run");
        let blamed = told(config.first().map_or(CI, |(path, _)| path));
        let soft = format!("{command}\n        continue-on-error: true");
        assert_eq!(with(&[], &soft), blamed, "{command}");
    }
    let ci = runs("swiftlint --strict");
    let at = &evidence(SIZE, &card(&[APP, (CI, &ci)]))[0];
    assert_eq!(at.file, CI);
    assert_eq!(at.text.as_deref(), Some("swiftlint --strict"));
    for (files, command, want) in [
        (&[PY][..], "pylint --disable=C0302 app", told(CI)),
        (&[PY, ("tests/b.py", "x\n")], "pylint app", told(CI)),
        (&[PY], "make lint", OFFERED),
        (&[PY], "pip install pylint", OFFERED),
        (&[(PYLINT.0, "[MAIN]\n"), PY], "make lint", told(PYLINT.0)),
        (
            &[(PYLINT.0, "[MAIN]\ndisable=C,R\n"), PY],
            "pylint app",
            told(PYLINT.0),
        ),
        (&[("src/a.js", "x\n")], "npx eslint .", OFFERED),
    ] {
        assert_eq!(size(files, command), want, "{files:?} {command}");
    }
    let action = "  lint:\n    steps:\n      - uses: norio-nomura/action-swiftlint@3.2.1\n";
    assert_eq!(lesson(SIZE, &[APP, (CI, &workflow(action))]), told(CI));
}

#[test]
fn a_linter_before_a_script_or_in_an_action_is_not_told() {
    let state = |scripts: &str, command: &str| {
        let text = format!("{{\"scripts\": {{{scripts}}}}}");
        size(&[ESLINT, TS, ("package.json", &text)], command)
    };
    for (scripts, command, want) in [
        (
            r#""pretest": "eslint .", "test": "vitest""#,
            "npm test",
            told(ESLINT.0),
        ),
        (
            r#""prelint": "eslint .", "lint": "prettier --check .""#,
            "npm run lint",
            told(ESLINT.0),
        ),
        (
            r#""posttest": "npm run lint", "test": "vitest", "lint": "eslint .""#,
            "npm test",
            told(ESLINT.0),
        ),
        (
            r#""pretest": "tsc", "test": "vitest", "prebuild": "eslint .""#,
            "npm test",
            OFFERED,
        ),
    ] {
        assert_eq!(state(scripts, command), want, "{scripts}");
    }
    let uses = |action: &str, files: &[File]| {
        let ci = workflow(&format!("  lint:\n    steps:\n      - uses: {action}\n"));
        lesson(SIZE, &[files, &[(CI, &ci)]].concat())
    };
    for (action, want) in [
        ("super-linter/super-linter@v7", told(ESLINT.0)),
        ("github/super-linter/slim@v5", told(ESLINT.0)),
        ("./.github/actions/lint", told(ESLINT.0)),
        ("./.github/actions/setup", told(ESLINT.0)),
        ("actions/checkout@v4", OFFERED),
        ("golangci/golangci-lint-action@v6", OFFERED),
    ] {
        assert_eq!(uses(action, &[ESLINT, TS]), want, "{action}");
    }
    let every = "super-linter/super-linter@v7";
    assert_eq!(uses(every, &[PY]), told(CI), "it runs pylint");
    assert_eq!(uses(every, &[("a.go", "x\n")]), OFFERED);
}
