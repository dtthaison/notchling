use super::catalogue::{item_def, CATALOGUE};
use super::detect::{clip, matches, wildcard};
use super::files::{DiskFiles, Files, MemFiles};
use super::model::{ItemState, Layer, LayerState, Scorecard, Stack};
use super::*;

#[test]
fn every_catalogue_item_has_a_title_and_others_none() {
    for def in CATALOGUE {
        assert!(item_title(def.id).is_some(), "{}", def.id);
    }
    assert_eq!(item_title("build-entry"), Some("One Build Entry"));
    assert_eq!(item_title("nope"), None);
}

struct PanicSpawner;

impl Spawner for PanicSpawner {
    fn spawn(&self, program: &str, _args: &[String], _folder: &str) -> Result<Spawned, String> {
        panic!("the scan spawned {program}");
    }
}

fn card(files: &[(&str, &str)]) -> Scorecard {
    scan("demo", &MemFiles::new(files), &PanicSpawner)
}

fn item<'a>(card: &'a Scorecard, id: &str) -> &'a model::ItemCard {
    card.layers
        .iter()
        .flat_map(|l| l.items.iter())
        .find(|i| i.item == id)
        .unwrap_or_else(|| panic!("no item {id}"))
}

#[test]
fn wildcards_match_names_and_anchored_paths() {
    assert!(wildcard("*_test.go", "a_test.go"));
    assert!(!wildcard("*_test.go", "a_test.go.bak"));
    assert!(wildcard("a*b*c", "aXXbYYc"));
    assert!(matches("*_tests.rs", "src/x/y_tests.rs"));
    assert!(matches("/tests/*.rs", "tests/a.rs"));
    assert!(!matches("/tests/*.rs", "src/tests/a.rs"));
    assert!(matches("*/__tests__/*", "src/__tests__/a.ts"));
    assert!(matches("a|b.toml", "x/b.toml"));
}

#[test]
fn every_item_has_rules_and_a_unique_id() {
    let mut ids: Vec<&str> = CATALOGUE.iter().map(|d| d.id).collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);
    assert!(CATALOGUE.iter().all(|d| !d.rules.is_empty()));
    for layer in Layer::ALL {
        assert!(CATALOGUE.iter().any(|d| d.layer == layer), "{layer:?}");
    }
    assert!(item_def("format").is_some_and(|d| d.core));
    assert!(CATALOGUE
        .iter()
        .filter(|d| matches!(d.layer, Layer::Formal | Layer::Runtime))
        .all(|d| !d.core));
}

#[test]
fn every_core_stack_item_has_a_rule_for_each_stack() {
    for def in CATALOGUE.iter().filter(|d| d.core && !d.repo) {
        for stack in Stack::ALL {
            assert!(
                def.rules.iter().any(|r| r.stack == Some(stack)),
                "{} has no rule for {}",
                def.id,
                stack.id()
            );
        }
    }
}

#[test]
fn the_scan_is_pure() {
    let files = [
        ("Cargo.toml", "[package]\nname = \"a\"\n"),
        ("src/lib.rs", "#[test]\nfn t() {}\n"),
        ("AGENTS.md", "# a\n"),
    ];
    let a = card(&files);
    let b = card(&files);
    assert_eq!(a, b);
    assert_eq!(
        serde_json::to_string(&a).ok(),
        serde_json::to_string(&b).ok()
    );
}

#[test]
fn the_scan_never_spawns_a_process() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/checks/monorepo/repo");
    let found = scan("mono", &DiskFiles::new(&root), &PanicSpawner);
    assert!(!found.packages.is_empty());
}

#[test]
fn an_empty_folder_has_no_stacks_and_no_good_layers() {
    let found = card(&[]);
    assert!(found.stacks.is_empty());
    assert_eq!(found.summary.good, 0);
    assert_eq!(item(&found, "format").state, ItemState::NotApplicable);
    assert_eq!(item(&found, "agent-index").state, ItemState::Missing);
    assert_eq!(found.layers[0].state, LayerState::None);
    assert_eq!(found.layers[3].state, LayerState::Optional);
}

#[test]
fn a_typescript_config_without_strict_is_partial() {
    let loose = card(&[("package.json", "{}"), ("tsconfig.json", "{}")]);
    assert_eq!(item(&loose, "types").state, ItemState::Partial);
    let strict = card(&[
        ("package.json", "{}"),
        ("tsconfig.json", "{\n  \"strict\": true\n}"),
    ]);
    let types = item(&strict, "types");
    assert_eq!(types.state, ItemState::Present);
    assert_eq!(types.evidence[0].line, Some(2));
}

#[test]
fn race_and_strict_concurrency_read_commands_and_values_not_mentions() {
    let ci = |run: &str| {
        let card = card(&[("go.mod", "module x\n"), (".github/workflows/ci.yml", run)]);
        item(&card, "race").state
    };
    assert_eq!(
        ci("on: pull_request\n# go test -race ./...\n"),
        ItemState::Missing
    );
    assert_eq!(
        ci("on: pull_request\nrun: go build -race ./...\n"),
        ItemState::Missing
    );
    assert_eq!(
        ci("on: pull_request\nrun: go test ./... # -race later\n"),
        ItemState::Missing
    );
    assert_eq!(
        ci("on: pull_request\nrun: go test -race ./...\n"),
        ItemState::Present
    );
    assert_eq!(
        ci("on: pull_request\nrun: go test \\\n  -race ./...\n"),
        ItemState::Present
    );
    assert_eq!(
        ci("on: pull_request\nrun: go test \\\n  ./...\nrun: echo -race\n"),
        ItemState::Missing
    );
    let swift = |text: &str| {
        let card = card(&[("Package.swift", text)]);
        item(&card, "strict-concurrency").state
    };
    let minimal = ".enableExperimentalFeature(\"StrictConcurrency=minimal\")\n";
    assert_eq!(swift(minimal), ItemState::Missing);
    let said = "// .enableUpcomingFeature(\"StrictConcurrency\")\n";
    assert_eq!(swift(said), ItemState::Missing);
    assert_eq!(swift("// swift-tools-version:6.0\n"), ItemState::Present);
    assert_eq!(
        swift("// swift-tools-version: 6.1\nlet p = 1\n"),
        ItemState::Present
    );
    assert_eq!(swift("// swift-tools-version:5.9\n"), ItemState::Missing);
    let later = "// swift-tools-version:5.9\n// swift-tools-version:6.0 soon\n";
    assert_eq!(swift(later), ItemState::Missing);
    let xcode = |setting: &str| {
        let card = card(&[
            ("Package.swift", "\n"),
            ("App.xcodeproj/project.pbxproj", setting),
        ]);
        item(&card, "strict-concurrency").state
    };
    assert_eq!(xcode("SWIFT_VERSION = 6.0;\n"), ItemState::Present);
    assert_eq!(xcode("SWIFT_VERSION = 5.0;\n"), ItemState::Missing);
    let flags = ".unsafeFlags([\"-strict-concurrency=complete\"])\n";
    assert_eq!(swift(flags), ItemState::Present);
}

#[test]
fn race_and_strict_concurrency_flip_only_on_their_own_stack() {
    let go = card(&[
        ("go.mod", "module x\n"),
        (".github/workflows/ci.yml", "on: pull_request\n"),
    ]);
    assert_eq!(item(&go, "race").state, ItemState::Missing);
    assert_eq!(
        item(&go, "strict-concurrency").state,
        ItemState::NotApplicable
    );
    let raced = card(&[
        ("go.mod", "module x\n"),
        (
            ".github/workflows/ci.yml",
            "on: pull_request\nrun: go test -race ./...\n",
        ),
    ]);
    assert_eq!(item(&raced, "race").state, ItemState::Present);
    let swift = card(&[("Package.swift", "// swift-tools-version:5.9\n")]);
    assert_eq!(item(&swift, "strict-concurrency").state, ItemState::Missing);
    assert_eq!(item(&swift, "race").state, ItemState::NotApplicable);
    let strict = card(&[(
        "Package.swift",
        "// swift-tools-version:5.9\n.enableUpcomingFeature(\"StrictConcurrency\")\n",
    )]);
    assert_eq!(
        item(&strict, "strict-concurrency").state,
        ItemState::Present
    );
}

#[test]
fn a_workspace_only_cargo_file_is_not_a_package() {
    let found = card(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
        ("a/Cargo.toml", "[package]\nname = \"a\"\n"),
    ]);
    assert_eq!(found.packages.len(), 1);
    assert_eq!(found.packages[0].path, "a");
}

#[test]
fn root_config_reaches_nested_packages_and_ci_counts_for_each() {
    let found = card(&[
        ("rustfmt.toml", ""),
        ("a/Cargo.toml", "[package]\n"),
        ("b/Cargo.toml", "[package]\n"),
        (".github/workflows/ci.yml", "      - run: cargo clippy\n"),
    ]);
    let format = item(&found, "format");
    assert_eq!(format.state, ItemState::Present);
    assert_eq!(format.packages_with, Some(2));
    let lint = item(&found, "lint");
    assert_eq!(lint.state, ItemState::Present);
    assert_eq!(lint.evidence[0].line, Some(1));
}

#[test]
fn fixture_folders_are_never_read_as_packages() {
    let found = card(&[("tests/fixtures/x/package.json", "{}")]);
    assert!(found.packages.is_empty());
}

#[test]
fn evidence_text_is_at_most_120_characters() {
    let long = "x".repeat(400);
    assert_eq!(clip(&long).chars().count(), 120);
    assert_eq!(clip("  a  "), "a");
}

#[test]
fn assertions_skip_test_files() {
    let found = card(&[
        ("Cargo.toml", "[package]\n"),
        ("src/a_tests.rs", "assert!(true);\n"),
    ]);
    assert_eq!(item(&found, "assertions").state, ItemState::Missing);
}

#[test]
fn disk_reads_refuse_paths_that_leave_the_root() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/checks/rust/repo");
    let files = DiskFiles::new(&root);
    assert!(files.read("../../../../../Cargo.toml", 100).is_none());
    assert!(files.read("Cargo.toml", 9).is_some_and(|t| t.len() == 9));
}

#[test]
fn the_fast_loop_waits_for_an_approved_set() {
    let found = card(&[("AGENTS.md", "")]);
    assert_eq!(item(&found, "fast-loop").state, ItemState::NotApplicable);
    assert!(!found.gate_ready);
}
