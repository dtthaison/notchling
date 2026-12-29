use super::config;
use super::draft::draft_dir;
use super::files::Probe;
use super::runner::{run_set, sandbox_available, RunPlan, Verdict};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let id = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("nl-draft-real-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn has_tool(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run_drafted(tag: &str, tool: &str, files: &[(&str, &str)]) -> Option<Verdict> {
    if !sandbox_available() {
        eprintln!("skipped {tag}: sandbox-exec is missing");
        return None;
    }
    if !has_tool(tool) {
        eprintln!("skipped {tag}: {tool} is missing");
        return None;
    }
    let dir = Scratch::new(tag);
    let project = dir.0.join("project");
    let temp = dir.0.join("temp");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&temp).unwrap();
    for (rel, body) in files {
        let full = project.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(full, body).unwrap();
    }
    let drafted = draft_dir(&project).expect("drafted");
    let loaded = config::load_from(Some(drafted.text.as_bytes().to_vec()), &|_| Probe::Missing);
    assert!(loaded.error.is_none(), "{:?}", loaded.error);
    let (set, _) = loaded
        .sets
        .into_iter()
        .find_map(|entry| entry.ok().filter(|(s, _)| s.name == "fast"))
        .expect("fast set");
    let plan = RunPlan {
        project: std::fs::canonicalize(&project).unwrap_or(project),
        temp: std::fs::canonicalize(&temp).unwrap_or(temp),
        home: std::env::var_os("HOME").map(PathBuf::from),
        sandbox: true,
        deny: Vec::new(),
        build: None,
    };
    let result = run_set(&set, &plan, &|k| std::env::var(k).ok(), &|| Ok(()));
    assert_eq!(result.verdict, Verdict::Pass, "{tag}: {result:#?}");
    Some(result.verdict)
}

#[test]
fn real_runner_rust_draft_passes() {
    let _ = run_drafted(
        "rust",
        "cargo",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            (
                "src/lib.rs",
                "pub fn ok() -> i32 { 1 }\n#[test]\nfn works() { assert_eq!(ok(), 1); }\n",
            ),
        ],
    );
}

#[test]
fn real_runner_js_draft_passes() {
    let _ = run_drafted(
        "js",
        "npm",
        &[(
            "package.json",
            r#"{"name":"demo","scripts":{"test":"node -e \"process.exit(0)\""}}"#,
        )],
    );
}

#[test]
fn real_runner_go_draft_passes() {
    let _ = run_drafted(
        "go",
        "go",
        &[
            ("go.mod", "module example.com/demo\n\ngo 1.21\n"),
            ("main.go", "package demo\n\nfunc Ok() int { return 1 }\n"),
            (
                "main_test.go",
                "package demo\n\nimport \"testing\"\n\nfunc TestOk(t *testing.T) { if Ok() != 1 { t.Fatal() } }\n",
            ),
        ],
    );
}

#[test]
fn real_runner_python_draft_passes() {
    if !has_tool("pytest") {
        eprintln!("skipped python: pytest is missing");
        return;
    }
    let _ = run_drafted(
        "python",
        "pytest",
        &[
            ("pyproject.toml", "[tool.pytest.ini_options]\n"),
            ("test_ok.py", "def test_ok():\n    assert 1 == 1\n"),
        ],
    );
}

#[test]
fn real_runner_swift_draft_passes() {
    let _ = run_drafted(
        "swift",
        "swift",
        &[
            (
                "Package.swift",
                "// swift-tools-version: 5.9\nimport PackageDescription\nlet package = Package(name: \"Demo\", targets: [.target(name: \"Demo\"), .testTarget(name: \"DemoTests\", dependencies: [\"Demo\"])])\n",
            ),
            ("Sources/Demo/Demo.swift", "public func ok() -> Int { 1 }\n"),
            (
                "Tests/DemoTests/DemoTests.swift",
                "import XCTest\n@testable import Demo\nfinal class DemoTests: XCTestCase { func testOk() { XCTAssertEqual(ok(), 1) } }\n",
            ),
        ],
    );
}

#[test]
fn real_runner_dart_draft_passes() {
    let _ = run_drafted(
        "dart",
        "dart",
        &[
            (
                "pubspec.yaml",
                "name: demo\nenvironment:\n  sdk: '>=3.0.0 <4.0.0'\n",
            ),
            ("lib/demo.dart", "int ok() => 1;\n"),
        ],
    );
}
