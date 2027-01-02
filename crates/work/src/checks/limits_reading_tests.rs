use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{found, runs, workflow, CHECK, CI, LIMITED, LIST, SIZE, TIME};
use crate::checks::files::{Files, Listing, MemFiles};
use crate::checks::lessons::State;
use crate::checks::model::ItemState;
use crate::checks::upgrades::{item_state, job};
use crate::checks::{scan, NoSpawn};

const SWIFT: (&str, &str) = (".swiftlint.yml", "file_length:\n  error: 500\n");

fn rows(count: usize) -> String {
    "x\n".repeat(count)
}

fn told(file: &str) -> (State, Option<String>) {
    (State::Unknown, Some(file.to_string()))
}

#[test]
fn a_template_named_in_a_block_list_is_not_told() {
    for text in [
        "test:\n  extends:\n    - .base\n  script:\n    - npm test\n",
        "test:\n  extends:\n  - .base\n  script:\n  - npm test\n",
        "test:\n  <<:\n    - *base\n  script:\n    - npm test\n",
    ] {
        let file = ".gitlab-ci.yml";
        assert_eq!(lesson(TIME, &[(file, text)]), told(file), "{text}");
    }
}

#[test]
fn a_timeout_that_names_its_signal_is_a_limit() {
    let time = |command: &str| {
        let job = format!("  a:\n    steps:\n      - run: {command}\n");
        found(TIME, &[(CI, &workflow(&job))])
    };
    for command in [
        "timeout -s KILL 10m cargo test",
        "timeout --signal KILL 10m cargo test",
        "gtimeout -s INT -k 5 10m npm test",
    ] {
        assert_eq!(time(command), ItemState::Present, "{command}");
    }
    assert_eq!(time("timeout -s KILL 0 cargo test"), ItemState::Missing);
    let beside = format!("{LIMITED}  b:\n    steps:\n      - run: timeout -s KILL 0 cargo test\n");
    assert_eq!(found(TIME, &[(CI, &workflow(&beside))]), ItemState::Partial);
}

#[test]
fn commands_under_an_anchor_are_read() {
    let gitlab = |script: &str| {
        let text = format!("test:\n  timeout: 5m\n  script:{script}");
        found(TIME, &[(".gitlab-ci.yml", &text)])
    };
    for script in [
        " &t\n    - npm test\n",
        " &t |\n    npm test\n",
        " &t npm test\n",
        " &t [npm test]\n",
    ] {
        assert_eq!(gitlab(script), ItemState::Present, "{script}");
    }
    let free = "more:\n  script: &t\n    - npm test\n";
    let limited = "test:\n  timeout: 5m\n  script:\n    - npm test\n";
    let both = format!("{limited}{free}");
    assert_eq!(
        found(TIME, &[(".gitlab-ci.yml", &both)]),
        ItemState::Partial
    );
    let github = |steps: &str| {
        let job = format!("  a:\n    timeout-minutes: 5\n    steps:{steps}");
        found(TIME, &[(CI, &workflow(&job))])
    };
    for steps in [
        " &all\n      - run: npm test\n",
        "\n      - run: &t npm test\n",
        "\n      - run: &t |\n          npm test\n",
    ] {
        assert_eq!(github(steps), ItemState::Present, "{steps}");
    }
}

#[test]
fn vendored_folders_never_count() {
    let ci = runs("npx eslint .");
    let ci = (CI, ci.as_str());
    let big = rows(1200);
    for folder in ["vendor/x", "node_modules/pkg", "third_party/y"] {
        let config = format!("{folder}/eslint.config.js");
        let vendored = [(config.as_str(), ESLINT.1), ci];
        assert_eq!(found(SIZE, &vendored), ItemState::Partial, "{folder}");
        let source = format!("{folder}/big.js");
        let own = [ESLINT, (source.as_str(), &big), ("src/a.ts", "x\n"), ci];
        assert_eq!(found(SIZE, &own), ItemState::Present, "{folder}");
    }
    let list = ("third_party/y/tools/size-baseline.json", LIST);
    let check = ("third_party/y/tools/size.py", CHECK);
    assert_eq!(found(SIZE, &[list, check]), ItemState::Missing);
}

struct Tracked(MemFiles);

impl Files for Tracked {
    fn list(&self) -> Listing {
        self.0.list()
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        self.0.read(path, max)
    }

    fn tracked(&self) -> bool {
        true
    }
}

#[test]
fn what_the_project_ignores_never_counts_unless_git_tracks_it() {
    let ci = runs("npx eslint .");
    let ci = (CI, ci.as_str());
    let big = rows(1200);
    let root = (".gitignore", "# built\n/generated/\nout/\n*.gen.ts\n");
    let own = ("src/a.ts", "x\n");
    for ignored in ["generated/big.ts", "web/out/big.ts", "src/big.gen.ts"] {
        let files = [root, ESLINT, own, (ignored, big.as_str()), ci];
        assert_eq!(found(SIZE, &files), ItemState::Present, "{ignored}");
        let tree = scan("shop", &Tracked(MemFiles::new(&files)), &NoSpawn);
        let state = item_state(job(SIZE).unwrap(), &tree);
        assert_eq!(state, ItemState::Partial, "{ignored}");
    }
    let kept = ("src/generated/big.ts", big.as_str());
    let files = [root, ESLINT, own, kept, ci];
    assert_eq!(found(SIZE, &files), ItemState::Partial, "anchored");
    let config = ("generated/eslint.config.js", ESLINT.1);
    assert_eq!(found(SIZE, &[root, config, ci]), ItemState::Partial);
    let nested = ("web/.gitignore", "types/\n");
    let inside = ("web/types/big.ts", big.as_str());
    let files = [nested, ESLINT, own, inside, ci];
    assert_eq!(found(SIZE, &files), ItemState::Present);
    let beside = ("types/big.ts", big.as_str());
    let files = [nested, ESLINT, own, beside, ci];
    assert_eq!(found(SIZE, &files), ItemState::Partial);
    let back = ("web/.gitignore", "!keep.gen.ts\n");
    let kept = ("web/keep.gen.ts", big.as_str());
    let files = [root, back, ESLINT, own, kept, ci];
    assert_eq!(found(SIZE, &files), ItemState::Partial);
}

#[test]
fn every_linter_that_runs_counts_not_only_the_first_config() {
    let source = ("Sources/A.swift", "let x = 1\n");
    let state = |command: &str| {
        let ci = runs(command);
        found(SIZE, &[SWIFT, ESLINT, PYLINT, source, (CI, &ci)])
    };
    assert_eq!(state("swiftlint"), ItemState::Present);
    for command in ["npx eslint .", "pylint src", "npm run build"] {
        assert_eq!(state(command), ItemState::Partial, "{command}");
    }
}

#[test]
fn a_generic_file_name_is_run_only_by_its_own_path() {
    let list = ("tools/size-baseline.json", LIST);
    let check = ("tools/linesize/main.py", CHECK);
    let other = ("app/main.py", "x = 1\n");
    let state = |command: &str, files: &[(&str, &str)]| {
        let ci = runs(command);
        let mut all = files.to_vec();
        all.push((CI, &ci));
        found(SIZE, &all)
    };
    let two = [list, check, other];
    for command in [
        "python3 app/main.py",
        "python3 main.py",
        "python3 x/main.py",
    ] {
        assert_eq!(state(command, &two), ItemState::Partial, "{command}");
    }
    for command in [
        "python3 tools/linesize/main.py",
        "python3 ./tools/linesize/main.py",
        "python3 $GITHUB_WORKSPACE/tools/linesize/main.py",
        "cd tools && python3 linesize/main.py",
    ] {
        assert_eq!(state(command, &two), ItemState::Present, "{command}");
    }
    let alone = "cd tools/linesize && python3 main.py";
    assert_eq!(state(alone, &[list, check]), ItemState::Present);
    let top = ("main.py", CHECK);
    let nested = [list, top, other];
    assert_eq!(state("python3 app/main.py", &nested), ItemState::Partial);
}
