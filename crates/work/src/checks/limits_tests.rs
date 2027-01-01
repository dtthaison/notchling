use crate::checks::files::{Files, Listing, MemFiles, MAX_READ};
use crate::checks::model::{Evidence, ItemState, Scorecard};
use crate::checks::upgrades::{item_state, job};
use crate::checks::{scan, scan_dir, NoSpawn};
use std::path::Path;

const SIZE: &str = "files.size-limit";
const TIME: &str = "tests.time-limit";

fn card(files: &[(&str, &str)]) -> Scorecard {
    scan("shop", &MemFiles::new(files), &NoSpawn)
}

fn found(id: &str, files: &[(&str, &str)]) -> ItemState {
    item_state(job(id).unwrap(), &card(files))
}

fn evidence(id: &str, card: &Scorecard) -> Vec<Evidence> {
    let item = &job(id).unwrap().item;
    let items = card.layers.iter().flat_map(|l| &l.items);
    let mut of_it = items.filter(|i| i.item == *item);
    of_it.next().unwrap().evidence.clone()
}

const LIST: &str = "{\"note\": \"may only shrink\", \"src/big.py\": 1400}";
const CHECK: &str = "LIST = 'tools/size-baseline.json'\nMAX_LINES = 1000\n";

#[test]
fn a_line_limit_with_a_list_that_shrinks_is_there() {
    let files = [
        ("tools/size-baseline.json", LIST),
        ("tools/size.py", CHECK),
        ("src/big.py", "x = 1\n"),
    ];
    assert_eq!(found(SIZE, &files), ItemState::Present);
    let at = &evidence(SIZE, &card(&files))[0];
    assert_eq!((at.file.as_str(), at.line), ("tools/size.py", Some(2)));
    let eslint = [(
        "eslint-suppressions.json",
        "{\"src/a.ts\": {\"max-lines\": {\"count\": 1}}}",
    )];
    assert_eq!(found(SIZE, &eslint), ItemState::Present);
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
    let grows = [
        ("tools/size-baseline.json", "{\"src/big.py\": 1400}"),
        ("tools/size.py", CHECK),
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

fn workflow(jobs: &str) -> String {
    format!("on:\n  pull_request:\njobs:\n{jobs}")
}

fn time(jobs: &str) -> ItemState {
    found(TIME, &[(".github/workflows/ci.yml", &workflow(jobs))])
}

const LIMITED: &str = "  unit:\n    runs-on: x\n    timeout-minutes: 10\n    steps:\n      - uses: actions/checkout@v4\n      - run: cargo test --locked\n";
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
fn another_ci_with_a_limit_somewhere_is_only_partly_sure() {
    let gitlab = |text| found(TIME, &[(".gitlab-ci.yml", text)]);
    let timed = "unit:\n  timeout: 10m\n  script:\n    - pytest\n";
    assert_eq!(gitlab(timed), ItemState::Partial);
    assert_eq!(
        gitlab("unit:\n  script:\n    - pytest\n"),
        ItemState::Missing
    );
}

#[test]
fn a_check_set_with_tests_always_has_its_budget() {
    let set = r#"{"version":1,"sets":{"full":{"steps":[{"id":"t","run":["make","test"],"layer":"L3-tests"}]}}}"#;
    let checks = (".notchling/checks.json", set);
    assert_eq!(found(TIME, &[checks]), ItemState::Present);
    let free = workflow(FREE);
    let both = [checks, (".github/workflows/ci.yml", free.as_str())];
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
    let files = [
        (".github/workflows/ci.yml", limited.as_str()),
        (other, limited.as_str()),
    ];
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
