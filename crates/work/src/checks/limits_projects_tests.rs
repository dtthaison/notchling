use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{CHECK, LIST, SIZE, TIME};
use crate::checks::lessons::State;

struct Project {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    time: State,
    size: State,
}

const CI: &str = ".github/workflows/ci.yml";
const SCRIPTS: &str = r#"{"name": "shop", "scripts": {"lint": "eslint .", "test": "vitest run"}}"#;
const SWIFTLINT: (&str, &str) = (
    ".swiftlint.yml",
    "included:\n  - Sources\nfile_length:\n  warning: 400\n  error: 600\n",
);

const PROJECTS: &[Project] = &[
    Project {
        name: "plain GitHub",
        files: &[
            (
                CI,
                "name: CI\non: [push, pull_request]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    timeout-minutes: 15\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/setup-node@v4\n        with:\n          node-version: 22\n      - run: npm ci\n      - run: npm run lint\n      - name: Test\n        run: npm test -- --coverage\n",
            ),
            ("package.json", SCRIPTS),
            ESLINT,
            ("src/app.ts", "let a = 1;\n"),
        ],
        time: State::On,
        size: State::On,
    },
    Project {
        name: "GitLab with extends",
        files: &[
            (
                ".gitlab-ci.yml",
                "stages: [check, deploy]\ndefault:\n  image: python:3.13\n.python:\n  timeout: 10 minutes\n  before_script:\n    - pip install -r requirements.txt\nunit:\n  extends: .python\n  stage: check\n  script:\n    - pytest -q\nlint:\n  extends: .python\n  stage: check\n  script:\n    - pylint app\ndeploy:\n  stage: deploy\n  script: ./deploy.sh\n  rules:\n    - if: $CI_COMMIT_BRANCH == \"main\"\n",
            ),
            PYLINT,
            ("app/main.py", "a = 1\n"),
        ],
        time: State::On,
        size: State::On,
    },
    Project {
        name: "CircleCI with orbs and a command of its own",
        files: &[
            (
                ".circleci/config.yml",
                "version: 2.1\norbs:\n  node: circleci/node@5.2\njobs:\n  test:\n    docker:\n      - image: cimg/node:22.1\n    steps:\n      - checkout\n      - node/install-packages\n      - run:\n          name: Test\n          command: npm test\n          no_output_timeout: 10m\nworkflows:\n  ci:\n    jobs:\n      - test\n",
            ),
            ("package.json", SCRIPTS),
            ("src/app.ts", "let a = 1;\n"),
        ],
        time: State::Offered,
        size: State::Offered,
    },
    Project {
        name: "CircleCI with a test job from an orb",
        files: &[
            (
                ".circleci/config.yml",
                "version: 2.1\norbs:\n  node: circleci/node@5.2\nworkflows:\n  ci:\n    jobs:\n      - node/test:\n          version: '22.1'\n",
            ),
            ("package.json", SCRIPTS),
            ("src/app.ts", "let a = 1;\n"),
        ],
        time: State::Unknown,
        size: State::Offered,
    },
    Project {
        name: "a matrix",
        files: &[
            (
                CI,
                "on: push\njobs:\n  check:\n    runs-on: ${{ matrix.os }}\n    strategy:\n      fail-fast: false\n      matrix:\n        os: [ubuntu-latest, macos-latest]\n        task: [lint, test]\n        include:\n          - os: ubuntu-latest\n            task: build\n    timeout-minutes: 20\n    steps:\n      - uses: actions/checkout@v4\n      - run: npm ci\n      - run: npm run ${{ matrix.task }}\n",
            ),
            ("package.json", SCRIPTS),
            ESLINT,
            ("src/app.ts", "let a = 1;\n"),
        ],
        time: State::On,
        size: State::On,
    },
    Project {
        name: "a reusable workflow",
        files: &[
            (
                CI,
                "on: push\njobs:\n  test:\n    uses: ./.github/workflows/test.yml\n    secrets: inherit\n  release:\n    needs: test\n    uses: octo/shared/.github/workflows/release.yml@v2\n",
            ),
            (
                ".github/workflows/test.yml",
                "on:\n  workflow_call:\njobs:\n  unit:\n    runs-on: ubuntu-latest\n    timeout-minutes: 10\n    steps:\n      - uses: actions/checkout@v4\n      - run: npm ci && npm test\n",
            ),
            ("package.json", SCRIPTS),
            ("src/app.ts", "let a = 1;\n"),
        ],
        time: State::On,
        size: State::Offered,
    },
    Project {
        name: "a monorepo with a shared lint package",
        files: &[
            (
                CI,
                "on: push\njobs:\n  check:\n    runs-on: ubuntu-latest\n    steps:\n      - run: pnpm install\n      - run: pnpm turbo run lint test\n",
            ),
            (
                "package.json",
                r#"{"private": true, "workspaces": ["apps/*", "packages/*"], "scripts": {"lint": "turbo run lint"}}"#,
            ),
            (
                "packages/eslint-config/package.json",
                r#"{"name": "@acme/eslint-config", "main": "index.js"}"#,
            ),
            (
                "packages/eslint-config/index.js",
                "module.exports = [{ rules: { 'max-lines': ['error', 600] } }];\n",
            ),
            (
                "packages/eslint-config/react.js",
                "module.exports = [...require('./index')];\n",
            ),
            (
                "apps/web/package.json",
                r#"{"name": "web", "scripts": {"lint": "eslint .", "test": "vitest run"}}"#,
            ),
            (
                "apps/web/eslint.config.js",
                "import shared from '@acme/eslint-config';\nexport default [...shared];\n",
            ),
            ("apps/web/src/page.tsx", "let a = 1;\n"),
            ("apps/web/src/list.tsx", "let a = 1;\n"),
        ],
        time: State::Offered,
        size: State::Unknown,
    },
    Project {
        name: "Swift",
        files: &[
            (
                CI,
                "on: pull_request\njobs:\n  test:\n    runs-on: macos-15\n    timeout-minutes: 30\n    steps:\n      - uses: actions/checkout@v4\n      - run: brew install swiftlint\n      - run: swiftlint --strict\n      - run: |\n          set -o pipefail\n          xcodebuild test \\\n            -scheme Shop \\\n            -destination 'platform=iOS Simulator,name=iPhone 16' | xcbeautify\n",
            ),
            ("Package.swift", "let package = Package(name: \"Shop\")\n"),
            SWIFTLINT,
            ("Sources/Shop/Cart.swift", "let a = 1\n"),
        ],
        time: State::On,
        size: State::Unknown,
    },
    Project {
        name: "Python",
        files: &[
            (
                CI,
                "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        python: ['3.12', '3.13']\n    steps:\n      - uses: actions/setup-python@v5\n        with:\n          python-version: ${{ matrix.python }}\n      - run: pip install -e .[dev]\n      - run: python -m pytest\n",
            ),
            (
                ".pre-commit-config.yaml",
                "repos:\n  - repo: https://github.com/pylint-dev/pylint\n    rev: v3.3.1\n    hooks:\n      - id: pylint\n        args: [--jobs=2]\n",
            ),
            (
                "pyproject.toml",
                "[project]\nname = \"shop\"\n[tool.pylint.format]\nmax-module-lines = 800\n",
            ),
            ("shop/cart.py", "a = 1\n"),
        ],
        time: State::Offered,
        size: State::On,
    },
    Project {
        name: "Go",
        files: &[
            (
                CI,
                "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-go@v5\n      - uses: golangci/golangci-lint-action@v6\n      - run: go vet ./...\n      - run: go test -race -timeout 10m ./...\n",
            ),
            ("go.mod", "module shop\n"),
            ("cart/cart.go", "package cart\n"),
        ],
        time: State::On,
        size: State::Offered,
    },
    Project {
        name: "Rust",
        files: &[
            (
                CI,
                "on: push\nenv:\n  CARGO_TERM_COLOR: always\njobs:\n  check:\n    runs-on: ubuntu-latest\n    steps: &steps\n      - uses: actions/checkout@v4\n      - run: python3 tools/size.py\n      - run: cargo clippy --all-targets -- -D warnings\n      - run: cargo nextest run --workspace\n  beta:\n    runs-on: ubuntu-latest\n    timeout-minutes: 30\n    steps: *steps\n",
            ),
            ("Cargo.toml", "[package]\nname = \"shop\"\n"),
            ("tools/size-baseline.json", LIST),
            ("tools/size.py", CHECK),
            ("src/main.rs", "fn main() {}\n"),
        ],
        time: State::Offered,
        size: State::On,
    },
];

#[test]
fn usual_projects_get_the_state_a_person_would_give() {
    let mut wrong = Vec::new();
    for project in PROJECTS {
        for (id, want) in [(TIME, project.time), (SIZE, project.size)] {
            let (state, at) = lesson(id, project.files);
            if state != want {
                wrong.push(format!("{} {id}: {state:?} {at:?}", project.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
