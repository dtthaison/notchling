use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{card, evidence, runs, workflow, CI, SIZE};
use crate::checks::detect::MAX_READS_PER_RULE;
use crate::checks::files::{Files, Listing, MemFiles, MAX_COUNTED, MAX_READ};
use crate::checks::lessons::{of_card, State};
use crate::checks::{scan, NoSpawn};

pub(super) type Told = (State, Option<String>);
pub(super) type File<'a> = (&'a str, &'a str);

pub(super) const ON: Told = (State::On, None);
pub(super) const OFFERED: Told = (State::Offered, None);
pub(super) const TS: File = ("src/a.ts", "x\n");
const JS: File = ("src/a.js", "x\n");
pub(super) const SWIFT: File = (
    ".swiftlint.yml",
    "file_length:\n  warning: 400\n  error: 1000\n",
);
const SETUPS: [(File, &str, &str); 3] = [
    (ESLINT, "src/a.ts", "npx eslint ."),
    (SWIFT, "Sources/A.swift", "swiftlint --strict"),
    (PYLINT, "app/a.py", "pylint app lib"),
];

pub(super) fn told(file: &str) -> Told {
    (State::Unknown, Some(file.to_string()))
}

pub(super) fn rows(count: usize) -> String {
    "x\n".repeat(count)
}

pub(super) fn size(files: &[File], command: &str) -> Told {
    lesson(SIZE, &[files, &[(CI, &runs(command))]].concat())
}

#[test]
fn a_plain_setup_is_on_while_no_own_file_is_longer() {
    let (long, huge) = (rows(1001), "x".repeat(MAX_COUNTED + 1));
    for (config, source, command) in SETUPS {
        let with = |more: File| size(&[config, (source, "x\n"), more], command);
        assert_eq!(with(("README.md", &long)), ON, "{command}");
        assert_eq!(with(("lib/b.go", &rows(1000))), ON, "{command}");
        for longer in ["lib/b.go", "lib/b.ts", "lib/b.swift", "lib/b.py"] {
            assert_eq!(with((longer, &long)), OFFERED, "{command} {longer}");
        }
        assert_eq!(with(("lib/b.go", &huge)), told("lib/b.go"), "{command}");
        let alone = size(&[config, ("lib/b.go", "x\n")], command);
        assert_eq!(alone, told(config.0), "{command} checks no file");
        let unrun = size(&[config, (source, "x\n")], "npx tsc");
        assert_eq!(unrun, OFFERED, "{command}");
    }
}

const HEAD: &str = "import js from '@eslint/js';\nimport tseslint from \"typescript-eslint\";\nimport { defineConfig } from 'eslint/config';\n";
const RULE: &str = "'max-lines': ['error', 1000]";

fn eslint(path: &str, text: &str) -> Told {
    size(&[(path, text), JS], "npx eslint .")
}

#[test]
fn a_usual_eslint_config_is_plain() {
    let item = format!("{{ rules: {{ {RULE} }} }}");
    for body in [
        format!("export default [{item}];\n"),
        format!("export default [\n  js.configs.recommended,\n  ...tseslint.configs.strict,\n  {item}, // keep it short\n];\n"),
        format!("export default defineConfig([\n  {item},\n]);\n"),
        format!("export default tseslint.config(\n  js.configs.recommended,\n  {item},\n);\n"),
        format!("export default defineConfig({{\n  extends: [js.configs.recommended],\n  rules: {{ ...js.configs.recommended.rules, {RULE} }},\n}});\n"),
        format!("/** @type {{import('eslint').Linter.Config[]}} */\nexport default [\n  {{\n    name: 'shop',\n    languageOptions: {{ parserOptions: {{ projectService: true }} }},\n    /* why */\n    rules: {{\n      eqeqeq: 'error',\n      {RULE},\n    }},\n  }},\n];\n"),
    ] {
        let text = format!("{HEAD}{body}");
        assert_eq!(eslint("eslint.config.js", &text), ON, "{text}");
    }
    for value in [
        "[2, 1000]",
        "[\"error\", { max: 1000, skipComments: false }]",
    ] {
        let text = ESLINT.1.replace("[\"error\", 1000]", value);
        assert_eq!(eslint("eslint.config.mjs", &text), ON, "{value}");
    }
    let json = "{\n  \"extends\": [\"eslint:recommended\", \"plugin:react/recommended\"],\n  // why\n  \"env\": { \"browser\": true },\n  \"rules\": { \"max-lines\": [\"error\", { \"max\": 1000 }] }\n}\n";
    assert_eq!(eslint(".eslintrc.json", json), ON);
    assert_eq!(eslint(".eslintrc", json), ON);
    let old = format!("const globals = require('globals');\nmodule.exports = {{\n  extends: 'eslint:recommended',\n  rules: {{ {RULE} }},\n}};\n");
    assert_eq!(eslint(".eslintrc.cjs", &old), ON);
    let yaml = "extends: eslint:recommended\nrules:\n  max-lines:\n    - error\n    # why\n    - max: 1000\n";
    assert_eq!(eslint(".eslintrc.yml", yaml), ON);
    let package = "{\n  \"scripts\": {\"lint\": \"eslint .\"},\n  \"eslintConfig\": {\"rules\": {\"max-lines\": [\"error\", 1000]}}\n}\n";
    assert_eq!(size(&[("package.json", package), JS], "npm run lint"), ON);
}

#[test]
fn an_eslint_config_that_is_not_plain_is_not_told() {
    let item = format!("{{ rules: {{ {RULE} }} }}");
    let plain = format!("{HEAD}export default [{item}];\n");
    let swap = |from: &str, to: &str| {
        assert!(plain.contains(from), "{from}");
        plain.replacen(from, to, 1)
    };
    let all = [
        swap("{ rules", "{ files: ['src/ui/**'], rules"),
        swap("{ rules", "{ files: ['app/[id]/**'], rules"),
        swap("{ rules", "{ ignores: ['src/**'], rules"),
        swap("{ rules", "{ basePath: 'web', rules"),
        swap("];", ", { ignores: ['src/**'] }];"),
        swap("];", ", { name: 'x', ignores: ['src/**'] }];"),
        swap("];", ", globalIgnores(['gen/**'])];"),
        swap(
            "];",
            ", { files: ['*.test.ts'], rules: { 'max-lines': 'off' } }];",
        ),
        swap("];", ", { rules: { 'max-lines': ['error', 5000] } }];"),
        swap("];", "]; // max-lines is why"),
        swap(RULE, "/* 'max-lines': ['error', 1000] */"),
        swap(
            RULE,
            "/*\n  eqeqeq: 2,\n  'max-lines': ['error', 1000],\n  */",
        ),
        swap(RULE, "// 'max-lines': ['error', 1000]\n"),
        swap(
            "'error', 1000",
            "'error', { max: 1000, skipComments: true }",
        ),
        swap(
            "'error', 1000",
            "'error', { max: 1000, skipBlankLines: true }",
        ),
        swap("'error', 1000", "'error', MAX"),
        swap("'error', 1000", "'error', limits.max"),
        swap("'error', 1000", "'error', { max: MAX }"),
        swap("'error', 1000", "isCi ? 'error' : 'warn', 1000"),
        swap("'error', 1000", "'warn', 1000"),
        swap("'error', 1000", "...base"),
        swap("['error', 1000]", "'error'"),
        swap("['error', 1000]", "['error']"),
        swap("['error', 1000]", "'off'"),
        swap("['error', 1000]", "['error', 1000].concat(more)"),
        swap("rules", "settings"),
        swap(&item, &format!("isCi && {item}")),
        swap(&item, &format!("isCi ? {item} : {{}}")),
        swap(&item, &format!("...(isCi ? [{item}] : [])")),
        swap(&item, &format!("js.configs.all, {item}")),
        swap("export default", "const strict ="),
        swap("export default", "const size = 1;\nexport default"),
        swap("];", "].filter(Boolean);"),
        swap("];", "];\nmodule.exports = [];"),
        swap("@eslint/js", "@acme/eslint-config"),
        swap("@eslint/js", "./eslint.base.js"),
        format!("export default (async () => [{item}])();\n"),
        format!("export default [`{item}`];\n"),
    ];
    for text in all {
        let found = eslint("eslint.config.js", &text);
        assert_eq!(found, told("eslint.config.js"), "{text}");
    }
    let rules = "rules:\n  max-lines: [error, 1000]\n";
    for more in [
        "ignorePatterns: ['src/*.js']\n",
        "overrides:\n  - files: '*.test.ts'\n    rules: {eqeqeq: off}\n",
        "extends: ./base.js\n",
        "extends: base.js\n",
        "extends: '@acme'\n",
        "extends: [eslint:recommended, airbnb]\n",
        "extends: eslint:all\n",
        "max-lines: 1\n",
    ] {
        let text = format!("{more}{rules}");
        let found = eslint(".eslintrc.yml", &text);
        assert_eq!(found, told(".eslintrc.yml"), "{text}");
    }
    let named = "rules:\n  max-lines: [error, *most]\n";
    assert_eq!(eslint(".eslintrc.yml", named), told(".eslintrc.yml"));
}

#[test]
fn a_rule_with_a_like_name_is_no_mention() {
    let text = ESLINT.1.replace("max-lines", "max-lines-per-function");
    assert_eq!(eslint("eslint.config.js", &text), OFFERED);
    let both = "export default [{ rules: {\n \"max-lines-per-function\": [\"error\", 50],\n \"max-lines\": [\"error\", 500]\n } }];\n";
    let old = "disabled_rules:\n  - file_length_of_old\nfile_length:\n  error: 500\n";
    for (config, source, command) in [
        (("eslint.config.js", both), "src/a.js", "npx eslint ."),
        ((SWIFT.0, old), "Sources/A.swift", "swiftlint"),
    ] {
        let ci = runs(command);
        let files = [config, (source, "x\n"), (CI, ci.as_str())];
        assert_eq!(lesson(SIZE, &files), ON, "{command}");
        let at = &evidence(SIZE, &card(&files))[0];
        assert_eq!((at.file.as_str(), at.line), (config.0, Some(3)));
    }
}

#[test]
fn swiftlint_is_plain_only_with_one_error_for_everything() {
    let state = |config: &str| {
        let source = ("Sources/A.swift", "x\n");
        size(&[(SWIFT.0, config), source], "swiftlint")
    };
    for config in [
        "file_length:\n  - 400\n  - 500\n",
        "file_length: [400, 500]\n",
        "file_length: {warning: 400, error: 500}\n",
        "disabled_rules:\n  - todo\nopt_in_rules: [empty_count]\nfile_length:\n  error: 500 # most\n  ignore_comment_only_lines: false\n",
    ] {
        assert_eq!(state(config), ON, "{config}");
    }
    for more in [
        "disabled_rules:\n  - file_length\n",
        "only_rules:\n  - todo\n",
        "lenient: true\n",
        "parent_config: https://example.com/base.yml\n",
    ] {
        let config = format!("{more}{}", SWIFT.1);
        assert_eq!(state(&config), told(SWIFT.0), "{config}");
    }
    for config in [
        "file_length: 400\n",
        "file_length:\n  warning: 400\n",
        "file_length:\n  error: *most\n",
        "file_length:\n  error: 500\n  ignore_comment_only_lines: true\n",
        "custom:\n  file_length:\n    error: 500\n",
    ] {
        assert_eq!(state(config), told(SWIFT.0), "{config}");
    }
}

#[test]
fn pylint_is_plain_only_with_the_check_left_on() {
    let state = |path: &str, config: &str| {
        let files = [(path, config), ("app/a.py", "x\n")];
        size(&files, "python3 -m pylint app")
    };
    let toml = "[project]\nname = \"shop\"\n[tool.ruff]\nignore = [\"E1\"]\n[tool.pylint.format]\nmax-module-lines = 800\n";
    let off = "[tool.pylint.\"messages control\"]\ndisable = [\"missing-docstring\"]\n";
    for (path, config) in [
        ("pyproject.toml", toml.to_string()),
        ("pyproject.toml", format!("{toml}{off}")),
        (
            "setup.cfg",
            "[pylint.FORMAT]\nmax-module-lines=800\n".into(),
        ),
        (
            ".pylintrc",
            "# all of it\n[FORMAT]\nmax-module-lines: 800 # most\n".into(),
        ),
        ("pylintrc", PYLINT.1.to_string()),
    ] {
        assert_eq!(state(path, &config), ON, "{config}");
    }
    for more in [
        "disable=too-many-lines\n",
        "disable=\n    missing-docstring,\n    C0302\n",
        "disable=all\n",
        "disable=C,R\n",
        "disable=format\n",
        "ignore-paths=gen\n",
        "fail-under=8\n",
        "max-module-lines=5000\n",
        "# max-module-lines=5000\n",
    ] {
        let config = format!("{}{more}", PYLINT.1);
        assert_eq!(state(".pylintrc", &config), told(".pylintrc"), "{config}");
    }
    for config in [
        "[FORMAT]\n# max-module-lines=800\n",
        "[FORMAT]\nmax-module-lines=most\n",
        "[FORMAT]\nmax-module-lines=\n    800\n",
    ] {
        assert_eq!(state(".pylintrc", config), told(".pylintrc"), "{config}");
    }
    let other = "[tool.other]\nmax-module-lines = 800\n[tool.pylint]\njobs = 2\n";
    assert_eq!(state("pyproject.toml", other), told("pyproject.toml"));
    let dependency = ("pyproject.toml", "[dev]\npylint = \"^3\"\n");
    let files = [PYLINT, dependency, ("app/a.py", "x\n")];
    assert_eq!(size(&files, "pylint app"), ON, "only its name");
}

#[test]
fn a_second_config_is_not_told_unless_it_is_not_the_projects() {
    let with = |more: &[File]| size(&[&[ESLINT, TS], more].concat(), "npx eslint .");
    for second in [
        ("apps/web/eslint.config.js", "export default [];\n"),
        ("apps/web/.eslintrc.json", "{\"root\": true}\n"),
        ("apps/web/package.json", "{\"eslintConfig\": {}}\n"),
        ("packages/lint/index.js", ESLINT.1),
    ] {
        assert_eq!(with(&[second]), told(ESLINT.0), "{}", second.0);
    }
    for folder in ["vendor/x", "node_modules/pkg", "third_party/y", "made"] {
        let config = format!("{folder}/eslint.config.js");
        let ignore = (".gitignore", "/made/\n");
        let long = (&*format!("{folder}/big.js"), &*rows(1200));
        assert_eq!(with(&[(&config, ESLINT.1), ignore, long]), ON, "{folder}");
        let only = [(config.as_str(), ESLINT.1), ignore, TS];
        assert_eq!(size(&only, "npx eslint ."), OFFERED, "{folder}");
    }
    let list = (
        "eslint-suppressions.json",
        r#"{"src/b.ts": {"max-lines": {"count": 1}}}"#,
    );
    let long = ("src/b.ts", &*rows(1200));
    assert_eq!(with(&[list, long]), OFFERED);
    let prettier = ("packages/lint/prettier.config.js", "export default {};\n");
    assert_eq!(with(&[prettier]), ON);
}

#[test]
fn a_limit_outside_the_config_is_not_told() {
    let base = ("tools/rules/size.mjs", ESLINT.1);
    let state =
        |config: &str, more: File| size(&[("eslint.config.js", config), TS, more], "npx eslint .");
    for config in [
        "import size from './tools/rules/size.mjs';\nexport default [size];\n",
        "const size = require('./tools/rules/size');\nmodule.exports = [size];\n",
    ] {
        assert_eq!(state(config, base), told(base.0), "{config}");
        assert_eq!(state(config, (base.0, "export default {};\n")), OFFERED);
    }
    let shared = ("packages/eslint-config/index.js", ESLINT.1);
    let user = "export { default } from '@acme/eslint-config';\n";
    assert_eq!(state(user, shared), told(shared.0));
    assert_eq!(state("export default [];\n", TS), OFFERED);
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
fn a_config_that_cannot_be_read_is_not_told() {
    for (config, source, command) in SETUPS {
        let ci = runs(command);
        let quiet = "a: 1\n";
        let files = [(config.0, quiet), (source, "x\n"), (CI, ci.as_str())];
        let want = if config == ESLINT { OFFERED } else { ON };
        assert_eq!(lesson(SIZE, &files), want, "{command}");
        let files = Unreadable(MemFiles::new(&files), config.0);
        let lessons = of_card(&scan("shop", &files, &NoSpawn), &[]);
        let lesson = lessons.into_iter().find(|l| l.job.id == SIZE).unwrap();
        assert_eq!((lesson.state, lesson.unread), told(config.0), "{command}");
        let cut = format!("{}{}", config.1, "# more\n".repeat(MAX_READ / 7 + 1));
        let found = size(&[(config.0, &cut), (source, "x\n")], command);
        assert_eq!(found, told(config.0), "{command} read in part");
    }
}

#[test]
fn a_config_in_a_folder_counts_only_for_all_of_its_language() {
    let web = ("web/eslint.config.js", ESLINT.1);
    let page = ("web/a.ts", "x\n");
    let inside = "cd web && npx eslint .";
    assert_eq!(size(&[web, page], inside), ON);
    assert_eq!(size(&[web, page, ("api/a.py", "x\n")], inside), ON);
    assert_eq!(size(&[web, page, TS], inside), told(web.0));
    assert_eq!(size(&[web, page], "npx eslint web"), told(web.0));
    let config = ("config/.pylintrc", PYLINT.1);
    for (command, want) in [
        ("pylint --rcfile=config/.pylintrc app", ON),
        ("pylint --rcfile ./config/.pylintrc app", ON),
        ("cd app && pylint --rcfile=../config/.pylintrc .", ON),
        ("pylint --rcfile=other app", told(config.0)),
        ("pylint app", told(config.0)),
    ] {
        let found = size(&[config, ("app/a.py", "x\n")], command);
        assert_eq!(found, want, "{command}");
    }
}

#[test]
fn a_linter_is_held_to_its_own_language() {
    let eslint = ESLINT.1.replace("1000", "300");
    let eslint = (ESLINT.0, eslint.as_str());
    let both = "swiftlint && npx eslint .";
    let (swift, long) = (("Sources/A.swift", "x\n"), rows(400));
    let state = |more: File, command: &str| size(&[SWIFT, eslint, swift, TS, more], command);
    assert_eq!(state(("Sources/B.swift", &long), both), ON);
    assert_eq!(state(("src/b.ts", &long), both), OFFERED);
    assert_eq!(
        state(("app/b.py", &long), both),
        OFFERED,
        "no linter reads it"
    );
    let only = state(("src/b.ts", &long), "swiftlint");
    assert_eq!(only, told(SWIFT.0), "most files have no linter");
    let (maybe, unsure) = ("swiftlint; npx eslint . --rule x", told(ESLINT.0));
    assert_eq!(state(("src/b.ts", &long), maybe), unsure);
    assert_eq!(state(("Sources/B.swift", &rows(1200)), maybe), OFFERED);
}

#[test]
fn a_command_that_may_change_the_limit_is_not_followed() {
    for (command, want) in [
        ("npx eslint . --max-warnings 0 --ext .ts,.tsx", ON),
        ("npx eslint@9 --cache .", ON),
        ("npx eslint -c eslint.config.js .", ON),
        ("./node_modules/.bin/eslint src", ON),
        ("sudo CI=1 npx --yes eslint .", ON),
        ("timeout 600 npx eslint .", ON),
        ("bash -c \"npx eslint .\"", ON),
        ("pnpm exec eslint . && yarn eslint .", ON),
        ("if ! npx eslint .; then exit 1; fi", ON),
        ("npx eslint . --rule max-lines:off", told(ESLINT.0)),
        ("npx eslint . -c other.js", told(ESLINT.0)),
        ("npx eslint --no-config-lookup .", told(ESLINT.0)),
        ("npx eslint --ignore-pattern src .", told(ESLINT.0)),
        ("npx eslint --version", told(ESLINT.0)),
        ("npx eslint ${{ inputs.args }}", told(ESLINT.0)),
        ("ESLINT_USE_FLAT_CONFIG=false npx eslint .", told(ESLINT.0)),
        ("npm ls eslint", told(ESLINT.0)),
        ("echo run eslint", told(ESLINT.0)),
        ("npx eslint . || true", told(ESLINT.0)),
        ("npm install eslint", OFFERED),
        ("npx prettier --check .", OFFERED),
    ] {
        assert_eq!(size(&[ESLINT, TS], command), want, "{command}");
    }
    let python = ("app/a.py", "x\n");
    for (command, want) in [
        ("pylint $(git ls-files '*.py')", ON),
        ("uvx pylint@3.3 -j 4 app", ON),
        ("poetry run pylint app", ON),
        (
            "docker run --rm -v .:/src registry.example/pylint:3 app",
            told(PYLINT.0),
        ),
        ("pylint --disable=C0302 app", told(PYLINT.0)),
        ("pylint -E app", told(PYLINT.0)),
        ("python3 -m pip install pylint", OFFERED),
    ] {
        assert_eq!(size(&[PYLINT, python], command), want, "{command}");
    }
    let swift = ("Sources/A.swift", "x\n");
    for (command, want) in [
        ("swiftlint lint --strict", ON),
        ("mint run swiftlint --strict", ON),
        ("swiftlint --config .swiftlint.yml", ON),
        ("swiftlint version", told(SWIFT.0)),
        ("swiftlint --lenient", told(SWIFT.0)),
    ] {
        assert_eq!(size(&[SWIFT, swift], command), want, "{command}");
    }
}

fn scripts(all: &str) -> String {
    format!("{{\"scripts\": {{{all}}}}}")
}

#[test]
fn a_script_is_followed_one_level_deep() {
    let state =
        |all: &str, command: &str| size(&[ESLINT, TS, ("package.json", &scripts(all))], command);
    let lint = r#""lint": "eslint .", "ci": "eslint .", "build": "tsc""#;
    for command in [
        "npm run lint",
        "npm ci && npm run --silent lint",
        "npm run lint -- --max-warnings 0",
        "yarn lint",
        "yarn ci",
        "pnpm run lint",
        "bun run lint",
        "npm ci && npm run ci",
    ] {
        assert_eq!(state(lint, command), ON, "{command}");
    }
    for command in [
        "npm ci",
        "pnpm ci",
        "bun ci",
        "yarn install",
        "npm run build",
    ] {
        assert_eq!(state(lint, command), OFFERED, "{command}");
    }
    for command in [
        "npm run lint -- --rule x",
        "npm run lint --workspaces",
        "npm --prefix web run lint",
        "pnpm -r lint",
        "yarn workspace web lint",
        "yarn run -T lint",
        "python3 tools/ci.py",
        "node scripts/check.mjs",
        "npm run check",
        "docker compose run web npm run lint",
        "npx turbo run build",
        "./scripts/ci.sh",
        "make",
        "make lint",
        "tox -e lint",
    ] {
        assert_eq!(state(lint, command), told(ESLINT.0), "{command}");
    }
    for deeper in [
        r#""lint": "npm run lint:js", "lint:js": "eslint .""#,
        r#""lint": "run-s lint:*", "lint:js": "eslint .""#,
        r#""lint": "turbo run lint""#,
        r#""lint": "yarn js", "js": "eslint .""#,
        r#""lint": "./lint.sh""#,
        r#""lint": "eslint . || true""#,
    ] {
        let found = state(deeper, "npm run lint");
        assert_eq!(found, told(ESLINT.0), "{deeper}");
    }
    for other in [
        r#""lint": "biome check .""#,
        r#""lint": "tsc --noEmit && prettier --check .", "old": "eslint .""#,
    ] {
        assert_eq!(state(other, "npm run lint"), OFFERED, "{other}");
    }
    let gone = size(&[ESLINT, TS], "npm run lint");
    assert_eq!(gone, told(ESLINT.0), "no package.json");
}

#[test]
fn a_script_is_looked_for_in_the_folder_of_its_step() {
    let (lint, types) = (
        scripts(r#""lint": "eslint .""#),
        scripts(r#""lint": "tsc""#),
    );
    let state = |root: &str, web: &str, steps: &str| {
        let ci = workflow(&format!("  a:\n{steps}"));
        let packages = [("package.json", root), ("web/package.json", web)];
        let page = ("web/a.ts", "x\n");
        lesson(SIZE, &[&[ESLINT, page, (CI, &ci)], &packages[..]].concat())
    };
    let step = |run: &str| format!("    steps:\n      - run: {run}\n");
    let root = [
        step("npm run lint"),
        step("cd web && cd .. && npm run lint"),
        format!("{}      - run: npm run lint\n", step("cd web")),
    ];
    let job = "    defaults:\n      run:\n        working-directory: ./web\n";
    let web = [
        step("cd web && npm run lint"),
        step("|\n          cd web\n          npm run lint"),
        format!("{}        working-directory: web\n", step("npm run lint")),
        format!("{job}{}", step("npm run lint")),
    ];
    for (steps, at_root) in root
        .iter()
        .map(|s| (s, true))
        .chain(web.iter().map(|s| (s, false)))
    {
        let (here, there) = if at_root {
            (&lint, &types)
        } else {
            (&types, &lint)
        };
        assert_eq!(state(here, there, steps), ON, "{steps}");
        assert_eq!(state(there, here, steps), OFFERED, "{steps}");
    }
    for lost in [
        step("cd $DIR && npm run lint"),
        step("(cd web && npm ci) && npm run lint"),
    ] {
        assert_eq!(state(&types, &types, &lost), told(ESLINT.0), "{lost}");
    }
    let gitlab = "lint:\n  script:\n    - cd web\n    - npm run lint\nmore:\n  script: npm run x\n";
    let package = ("web/package.json", lint.as_str());
    let other = ("package.json", r#"{"scripts": {"x": "tsc"}}"#);
    let page = ("web/a.ts", "x\n");
    let files = [ESLINT, page, package, other, (".gitlab-ci.yml", gitlab)];
    assert_eq!(lesson(SIZE, &files), ON);
}

#[test]
fn an_ignored_package_has_no_scripts() {
    let package = ("package.json", r#"{"scripts": {"lint": "eslint ."}}"#);
    let files = [ESLINT, TS, package, (".gitignore", "/package.json\n")];
    assert_eq!(size(&files, "npm run lint"), told(ESLINT.0));
}

#[test]
fn a_target_is_followed_one_level_deep() {
    let state = |file: &str, text: &str, command: &str| {
        size(&[PYLINT, ("app/a.py", "x\n"), (file, text)], command)
    };
    let plain = ".PHONY: lint\nX := 1\n\nbuild:\n\tpython3 -m build\n\nlint test: # why\n\t@pylint \\\n\t  app\n";
    for file in ["Makefile", "GNUmakefile"] {
        assert_eq!(state(file, plain, "make lint"), ON, "{file}");
        assert_eq!(state(file, plain, "make -j4 X=1 build test"), ON, "{file}");
        assert_eq!(state(file, plain, "make build"), OFFERED, "{file}");
        for command in ["make", "make -C web lint", "make gone", "just lint"] {
            assert_eq!(state(file, plain, command), told(PYLINT.0), "{command}");
        }
    }
    for deeper in [
        "lint: python\npython:\n\tpylint app\n",
        "lint:\n\t$(MAKE) python\npython:\n\tpylint app\n",
        "lint:\n\t./lint.sh\n",
        "lint:\n\tpylint --disable=all app\n",
    ] {
        assert_eq!(
            state("Makefile", deeper, "make lint"),
            told(PYLINT.0),
            "{deeper}"
        );
    }
    let just = "set shell := ['bash']\n\n@lint *args:\n    pylint app {{args}}\n";
    assert_eq!(state("justfile", just, "just lint"), ON);
    let files = [PYLINT, ("web/app/a.py", "x\n"), ("web/Makefile", plain)];
    assert_eq!(size(&files, "cd web && make lint"), ON);
}

#[test]
fn a_hook_runs_what_it_says_and_not_its_name() {
    let state = |file: &str, text: &str| lesson(SIZE, &[PYLINT, ("app/a.py", "x\n"), (file, text)]);
    let hook = |more: &str| {
        let text = format!("repos:\n  - repo: local\n    hooks:\n      - id: pylint\n{more}");
        state(".pre-commit-config.yaml", &text)
    };
    assert_eq!(hook(""), ON);
    assert_eq!(hook("        args: [--jobs=2]\n"), ON);
    assert_eq!(
        hook("        args:\n          - --disable=C0302\n"),
        told(PYLINT.0)
    );
    assert_eq!(hook("        entry: mypy\n"), OFFERED);
    assert_eq!(hook("        entry: python3 -m pylint\n"), ON);
    let lefthook = "pre-commit:\n  commands:\n    size:\n      id: pylint\n      run: ";
    assert_eq!(state("lefthook.yml", &format!("{lefthook}mypy\n")), OFFERED);
    assert_eq!(
        state("lefthook.yml", &format!("{lefthook}pylint app\n")),
        ON
    );
    let husky = "#!/bin/sh\ncd app\npylint .\n";
    assert_eq!(state(".husky/pre-commit", husky), ON);
}

#[test]
fn a_linter_run_by_an_action_or_out_of_sight_is_not_told() {
    let state = |ci: &str| lesson(SIZE, &[ESLINT, TS, (CI, ci)]);
    let action = "  lint:\n    steps:\n      - uses: reviewdog/action-eslint@v1\n";
    assert_eq!(state(&workflow(action)), told(ESLINT.0));
    let other = action.replace("eslint", "shellcheck");
    assert_eq!(state(&workflow(&other)), OFFERED);
    let called = "  lint:\n    uses: octo/ci/.github/workflows/lint.yml@v1\n";
    assert_eq!(state(&workflow(called)), told(CI));
    assert_eq!(state("jobs: [\n"), told(CI));
    let quiet = ("eslint.config.js", "export default [];\n");
    let files = [quiet, TS, (CI, "jobs: [\n")];
    assert_eq!(lesson(SIZE, &files), OFFERED, "no config has the rule");
}

#[test]
fn more_files_than_are_counted_are_not_told() {
    let names: Vec<String> = (0..=MAX_READS_PER_RULE)
        .map(|n| format!("src/{n}.ts"))
        .collect();
    let mut files: Vec<File> = names.iter().map(|n| (n.as_str(), "x\n")).collect();
    files.push(ESLINT);
    assert_eq!(size(&files, "npx eslint ."), told(ESLINT.0));
}
