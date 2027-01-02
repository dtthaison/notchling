use super::ci_walk::{Ci, What, MAX_WALK};
use super::limits::{Named, MAX_TRIED};
use super::limits_review_tests::{lesson, ESLINT, PYLINT};
use super::limits_tests::{runs, workflow, CI, LIMITED, SIZE, TIME};
use super::linters::linter_limit;
use crate::checks::detect::repo_scope;
use crate::checks::files::{MemFiles, MAX_READ};
use crate::checks::lessons::State;
use std::sync::mpsc::channel;
use std::thread::spawn;
use std::time::Duration;

type Project = Vec<(String, String)>;

const GITLAB: &str = ".gitlab-ci.yml";
const GUARD: Duration = Duration::from_secs(20);

fn one(path: &str, text: String) -> Project {
    vec![(path.to_string(), text)]
}

fn files(project: &Project) -> Vec<(&str, &str)> {
    let files = project.iter().map(|(path, text)| {
        assert!(text.len() < MAX_READ, "{path}: {}", text.len());
        (path.as_str(), text.as_str())
    });
    files.chain([ESLINT, ("src/a.ts", "x\n")]).collect()
}

fn walked(project: &Project) -> (usize, usize) {
    let files = files(project);
    let paths: Vec<String> = files.iter().map(|(path, _)| path.to_string()).collect();
    let files = MemFiles::new(&files);
    let scope = repo_scope(&paths, &paths);
    let ci = Ci::of(&scope, &files);
    (MAX_WALK - ci.left, ci.said.len())
}

fn time(project: &Project) -> (State, Option<String>) {
    lesson(TIME, &files(project))
}

fn told(file: &str) -> (State, Option<String>) {
    (State::Unknown, Some(file.to_string()))
}

fn own_name() -> Project {
    let matrix = "    strategy:\n      matrix:\n        v: ['{{matrix.v}}{{matrix.v}}$$']\n";
    let steps = "    steps:\n      - run: '${{matrix.v}}{{matrix.v}}'\n";
    one(CI, workflow(&format!("{LIMITED}  b:\n{matrix}{steps}")))
}

fn templates() -> Project {
    let names: Vec<String> = (0..5000).map(|n| format!("a{n}")).collect();
    let jobs = (0..1700).map(|n| format!("j{n}: {{extends: .b}}\n"));
    let jobs: String = jobs.collect();
    let text = format!(".b: {{extends: [{}]}}\n{jobs}", names.join(","));
    one(GITLAB, text)
}

fn orbs() -> Project {
    let orbs: String = (0..4000).map(|n| format!("  o{n}: x\n")).collect();
    let names = "a,".repeat(4000);
    let uses = "*names, ".repeat(10);
    let jobs = format!("jobs:\n  b:\n    steps: [{uses}]\n");
    let text = format!("names: &names [{names}]\norbs:\n{orbs}{jobs}");
    one(".circleci/config.yml", text)
}

fn many_files() -> Project {
    let values: Vec<String> = (0..16).map(|n| format!("v{n}")).collect();
    let values = values.join(", ");
    let matrix = format!("      matrix:\n        a: [{values}]\n        b: [{values}]\n");
    let steps = "      - run: make ${{matrix.a}} ${{matrix.b}}\n".repeat(1200);
    let ci = workflow(&format!("  b:\n    strategy:\n{matrix}    steps:\n{steps}"));
    let file = |n: usize| (format!(".github/workflows/{n}.yml"), ci.clone());
    (0..60).map(file).collect()
}

fn long_target() -> Project {
    let steps = (0..2000).map(|n| format!("      - run: make a N={n}\n"));
    let ci = runs(&format!("make a\n{}", steps.collect::<String>()));
    let target = format!("a:\n{}", "\tmypy app\n".repeat(4000));
    vec![(CI.to_string(), ci), ("Makefile".to_string(), target)]
}

fn many_files_of(text: impl Fn(usize) -> String) -> Project {
    let file = |n: usize| (format!(".github/workflows/{n}.yml"), runs(&text(n)));
    (0..25).map(file).collect()
}

fn deep_folders() -> Project {
    many_files_of(|n| format!("|{}", format!("\n          cd aaaaa{n}").repeat(2500)))
}

fn many_targets() -> Project {
    let mut project = many_files_of(|n| format!("make N={n}{}", " a".repeat(30_000)));
    let target = format!("a:\n{}", "\tmypy app\n".repeat(5500));
    project.push(("Makefile".to_string(), target));
    project
}

fn many_runs() -> Project {
    let long = format!("npx eslint src{}", " src/b".repeat(4000));
    let mut project = many_files_of(|n| format!("{long} {n}; {}", "npx eslint a|".repeat(2500)));
    project.extend((0..3000).map(|n| (format!("src/{n}.ts"), "x\n".to_string())));
    project
}

fn many_hooks() -> Project {
    let hook = |n: usize| (format!(".husky/{n}"), "mypy app\n".repeat(7000));
    (0..20).map(hook).collect()
}

fn shapes() -> Vec<Project> {
    let each =
        |count: usize, line: &dyn Fn(usize) -> String| -> String { (0..count).map(line).collect() };
    let jobs = each(1500, &|n| format!("j{n}:\n  extends: .b\n"));
    let script = "    - npm test\n".repeat(1500);
    let chain = each(1500, &|n| format!(".c{n}: {{extends: .c{}}}\n", n + 1));
    let ends = each(1000, &|n| format!("e{n}: {{extends: .c0}}\n"));
    let merged = each(1500, &|n| format!("m{n}: {{<<: *k}}\n"));
    let keys = each(1500, &|n| format!("  k{n}: 1\n"));
    let anchors = each(3000, &|n| format!("- &a{n} x\n- *a{n}\n"));
    let (long, used) = ("npm test; ".repeat(2000), "*a, ".repeat(9000));
    let texts = [
        "[".repeat(MAX_READ - 1),
        "{a: ".repeat(15_000),
        "- ".repeat(MAX_READ / 2 - 1),
        format!(".b:\n  script:\n{script}{jobs}"),
        format!("{chain}{ends}"),
        format!(".k: &k\n{keys}{merged}"),
        format!(".a: &a {long}\nb:\n  script: [{used}]\n"),
        anchors,
    ];
    texts.map(|text| one(GITLAB, text)).into()
}

#[test]
fn a_matrix_value_that_makes_its_own_name_is_filled_once() {
    let (spent, said) = walked(&own_name());
    assert!(spent < 100 && said < 10, "{spent} units, {said} said");
    assert_eq!(time(&own_name()), (State::On, None));
}

#[test]
fn a_long_list_of_templates_is_paid_for_by_every_job() {
    let (spent, said) = walked(&templates());
    assert_eq!(spent, MAX_WALK);
    assert!(said < 10_000, "{said} said");
    assert_eq!(time(&templates()), told(GITLAB));
}

#[test]
fn names_are_paid_for_once_however_many_orbs_there_are() {
    let (spent, said) = walked(&orbs());
    assert!(
        spent < MAX_WALK / 2 && said < 10,
        "{spent} units, {said} said"
    );
    assert_eq!(time(&orbs()), (State::Offered, None));
}

#[test]
fn many_crafted_files_share_one_budget() {
    let (spent, said) = walked(&many_files());
    assert_eq!(spent, MAX_WALK);
    assert!(said < MAX_WALK, "{said} said");
    assert_eq!(time(&many_files()), told(".github/workflows/0.yml"));
}

#[test]
fn every_shape_stays_in_the_budget() {
    for project in shapes() {
        let (spent, said) = walked(&project);
        let head: String = project[0].1.chars().take(40).collect();
        assert!(said <= spent + 1, "{spent} units, {said} said: {head}");
        assert_ne!(time(&project).0, State::On, "{head}");
    }
}

#[test]
fn a_long_target_is_not_followed_for_ever() {
    let found = lesson(SIZE, &files(&long_target()));
    assert_eq!(found, told(ESLINT.0), "what is left out may run a linter");
}

#[test]
fn a_folder_stays_short_however_often_it_is_changed() {
    let project = deep_folders();
    let files = files(&project);
    let paths: Vec<String> = files.iter().map(|(path, _)| path.to_string()).collect();
    let files = MemFiles::new(&files);
    let scope = repo_scope(&paths, &paths);
    let folders = Ci::of(&scope, &files).said.iter();
    let folders = folders.filter_map(|said| match &said.what {
        What::Command(step) => Some(step.folder.as_deref().unwrap_or_default().len()),
        _ => None,
    });
    let (most, count) = (folders.clone().max().unwrap(), folders.count());
    assert!(
        most <= 1024 && count > 10_000,
        "{most} bytes, {count} steps"
    );
}

#[test]
fn hooks_are_read_within_the_same_budget() {
    let (state, file) = lesson(SIZE, &files(&many_hooks()));
    assert_eq!(state, State::Unknown);
    assert!(file.as_ref().unwrap().starts_with(".husky/"), "{file:?}");
    let one = &many_hooks()[..1].to_vec();
    assert_eq!(lesson(SIZE, &files(one)), (State::Offered, None));
}

const OLD: (&str, &str) = (
    ".eslintrc.json",
    "{\"rules\": {\"max-lines\": [\"error\", 1000]}}\n",
);

fn linted(config: (&str, &str), many: &str, last: &str, source: &str) -> Project {
    let mut project = many_files_of(|n| if n < 24 { many } else { last }.to_string());
    project.push((config.0.to_string(), config.1.to_string()));
    let file = |n: usize| (source.replace("{n}", &n.to_string()), "x\n".to_string());
    project.extend((0..3000).map(file));
    project
}

fn tried(project: &Project) -> (usize, bool) {
    let paths: Vec<String> = project.iter().map(|(path, _)| path.clone()).collect();
    let files = project.iter().map(|(path, text)| {
        assert!(text.len() < MAX_READ, "{path}: {}", text.len());
        (path.as_str(), text.as_str())
    });
    let files = MemFiles::new(&files.collect::<Vec<_>>());
    let scope = repo_scope(&paths, &paths);
    let on = linter_limit(&scope, &files).is_some();
    (MAX_TRIED - Named::of(&scope, &files).left.get(), on)
}

#[test]
fn a_repeated_extension_or_glob_is_tried_once() {
    let ends = format!("npx eslint . --ext {}a", "a,".repeat(18_000));
    let ends = linted(OLD, &ends, "npx eslint . --ext .ts", "src/{n}.ts");
    let globs = format!("pylint $(git ls-files{})", " '*.a'".repeat(6000));
    let all = "pylint $(git ls-files '*.py')";
    let globs = linted(PYLINT, &globs, all, "app/{n}.py");
    for project in [ends, globs] {
        let (spent, on) = tried(&project);
        assert!(on && spent < MAX_TRIED / 16, "{spent} tries, on: {on}");
    }
}

#[test]
fn too_many_extensions_are_not_told() {
    let ends: Vec<String> = (0..5000).map(|n| format!("a{n}")).collect();
    let many = format!("npx eslint . --ext {}", ends.join(","));
    let project = linted(OLD, &many, "npx eslint . --ext .ts", "src/{n}.ts");
    assert_eq!(tried(&project), (MAX_TRIED, false));
}

#[test]
fn the_packages_above_a_file_are_looked_up_once() {
    let folder = |depth: usize| format!("app{}", "/d".repeat(depth));
    let above: Vec<String> = (0..30).map(folder).collect();
    let many = format!("pylint {}", above.join(" "));
    let source = format!("{}/{{n}}.py", folder(60));
    let mut project = linted(PYLINT, &many, "pylint $(git ls-files '*.py')", &source);
    let marked = (31..=60).map(|depth| format!("{}/__init__.py", folder(depth)));
    project.extend(marked.map(|path| (path, String::new())));
    let (spent, on) = tried(&project);
    assert!(on && spent < MAX_TRIED / 4, "{spent} tries, on: {on}");
}

#[test]
fn no_crafted_project_takes_long() {
    let mut all = shapes();
    all.extend([own_name(), templates(), orbs(), many_files(), long_target()]);
    all.extend([deep_folders(), many_targets(), many_runs(), many_hooks()]);
    let count = all.len();
    let (done, end) = channel();
    spawn(move || {
        for project in all {
            done.send(lesson(SIZE, &files(&project))).ok();
        }
    });
    for at in 0..count {
        assert!(end.recv_timeout(GUARD).is_ok(), "project {at} takes long");
    }
}
