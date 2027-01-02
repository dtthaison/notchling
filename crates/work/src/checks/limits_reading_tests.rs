use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{
    card, evidence, found, runs, workflow, CHECK, CI, LIMITED, LIST, SIZE, TIME,
};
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
fn a_limit_written_over_other_lines_or_by_name_is_not_told() {
    let ci = runs("npm run lint");
    for rule in [
        "  max-lines:\n    - error\n    - *limit\n",
        "  max-lines:\n  - 2\n  - max: *limit\n",
        "  max-lines: *limit\n",
    ] {
        let text = format!("rules:\n{rule}");
        let config = (".eslintrc.yml", text.as_str());
        for count in [200, 400] {
            let source = rows(count);
            let files = [config, ("src/a.ts", source.as_str()), (CI, ci.as_str())];
            assert_eq!(lesson(SIZE, &files), told(".eslintrc.yml"), "{rule}");
        }
        let unrun = runs("npm run build");
        let files = [config, ("src/a.ts", "x\n"), (CI, unrun.as_str())];
        assert_eq!(lesson(SIZE, &files), (State::Offered, None), "{rule}");
    }
}

#[test]
fn a_nested_config_covers_only_its_folder() {
    let ci = runs("npm run lint && pylint api");
    let web = ("web/eslint.config.js", ESLINT.1);
    let api = ("api/.pylintrc", PYLINT.1);
    let (page, other) = (("web/a.ts", "x\n"), ("src/b.ts", "x\n"));
    let ci = (CI, ci.as_str());
    assert_eq!(found(SIZE, &[web, page, ci]), ItemState::Present);
    assert_eq!(found(SIZE, &[web, page, other, ci]), ItemState::Partial);
    let both = [web, api, page, ("api/a.py", "x = 1\n"), ci];
    assert_eq!(found(SIZE, &both), ItemState::Present);
    for folder in [".github/.pylintrc", ".config/.pylintrc"] {
        let files = [(folder, PYLINT.1), ("src/a.py", "x = 1\n"), ci];
        assert_eq!(found(SIZE, &files), ItemState::Present, "{folder}");
    }
}

#[test]
fn a_nested_config_named_by_a_command_is_not_told() {
    let config = ("config/eslint.config.js", ESLINT.1);
    for command in [
        "npx eslint -c config/eslint.config.js src",
        "npx eslint --config=./config/eslint.config.js src",
    ] {
        let ci = runs(command);
        let files = [config, ("src/a.ts", "x\n"), (CI, ci.as_str())];
        assert_eq!(lesson(SIZE, &files), told(config.0), "{command}");
    }
    let ci = runs("cd web && npx eslint -c ./eslint.config.js .");
    let web = ("web/eslint.config.js", ESLINT.1);
    let files = [web, ("web/a.ts", "x\n"), (CI, ci.as_str())];
    assert_eq!(lesson(SIZE, &files), (State::On, None));
}

#[test]
fn vendored_folders_never_count() {
    let ci = runs("npm run lint");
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
    let ci = runs("npm run lint");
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
fn each_language_is_held_to_its_own_linter() {
    let eslint = (
        "eslint.config.js",
        "export default [{ rules: {\n \"max-lines\": \"error\"\n } }];\n",
    );
    let ci = runs("swiftlint && npx eslint .");
    let file = rows(400);
    let state = |source: &str| {
        let files = [SWIFT, eslint, (source, file.as_str()), (CI, ci.as_str())];
        found(SIZE, &files)
    };
    assert_eq!(state("Sources/A.swift"), ItemState::Present);
    assert_eq!(state("src/a.ts"), ItemState::Partial);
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

#[test]
fn the_evidence_points_at_the_rule_that_was_read() {
    let eslint = (
        "eslint.config.js",
        "export default [{ rules: {\n \"max-lines-per-function\": [\"error\", 50],\n \"max-lines\": [\"error\", 500]\n } }];\n",
    );
    let swift = (
        ".swiftlint.yml",
        "disabled_rules:\n  - file_length_of_old\nfile_length:\n  error: 500\n",
    );
    let script = (eslint, "src/a.ts", "npx eslint .");
    let app = (swift, "Sources/A.swift", "swiftlint");
    for (config, source, command) in [script, app] {
        let ci = runs(command);
        let files = [config, (source, "x\n"), (CI, ci.as_str())];
        let at = &evidence(SIZE, &card(&files))[0];
        assert_eq!((at.file.as_str(), at.line), (config.0, Some(3)));
    }
}
