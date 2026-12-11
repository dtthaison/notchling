use notchling_engine::checks::files::MemFiles;
use notchling_engine::checks::{scan, NoSpawn};

use super::model::{ChecksModel, Load};
use super::sets::{parse, SetsModel};
use crate::views::ViewSpec;
use serde_json::{json, Value};

pub const VIEWS: [ViewSpec; 1] = [ViewSpec {
    name: "checks",
    size: (620.0, 2800.0),
    about: "Settings > Checks: four check sets (approved with a passed run, changed since approval with a run of an earlier version, never approved, approved with a failed run), an Upgrades card of the jobs that fit with one running, and a monorepo's scorecard by layer with dots, notes and evidence (made-up files)",
}];

pub fn files() -> MemFiles {
    MemFiles::new(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        ("Cargo.lock", "version = 3\n"),
        ("rustfmt.toml", "max_width = 100\n"),
        ("crates/core/Cargo.toml", "[package]\nname = \"core\"\n\n[dependencies]\ntracing = \"0.1\"\n"),
        ("crates/core/src/lib_tests.rs", "#[test]\nfn one() {}\n"),
        ("crates/cli/Cargo.toml", "[package]\nname = \"cli\"\n"),
        ("apps/phone/pubspec.yaml", "name: phone\ndev_dependencies:\n  flutter_lints: ^5.0.0\n"),
        ("apps/phone/pubspec.lock", "packages: {}\n"),
        ("apps/phone/test/a_test.dart", "void main() {}\n"),
        (".github/workflows/ci.yml", "on:\n  pull_request:\njobs:\n  rust:\n    steps:\n      - run: cargo clippy --workspace --locked -- -D warnings\n      - run: cargo test --workspace --locked\n"),
        ("AGENTS.md", "# App\n"),
        (".claude/rules/no-comments.md", "No comments.\n"),
    ])
}

pub fn model() -> ChecksModel {
    let mut card = scan("/Users/me/src/app", &files(), &NoSpawn);
    card.scanned_at = Some("2026-12-09T09:00:00Z".to_owned());
    let mut model = ChecksModel {
        chosen: Some(card.project.clone()),
        cards: vec![card],
        load: Load::Ready,
        scanning: false,
        ..ChecksModel::default()
    };
    model.set_mistakes(&serde_json::json!({"mistakes": [
        {"project": "/Users/me/src/app", "fingerprint": "clippy:needless_borrow", "count": 5, "threshold": 3, "sessions": 4, "state": "proposed"},
        {"project": "/Users/me/src/app", "fingerprint": "cargo-test:parse::tests::bom", "count": 2, "threshold": 3, "sessions": 1, "state": "seen"}
    ]}));
    let jobs: Vec<Value> = model
        .card()
        .map(notchling_engine::checks::upgrades::fitting)
        .unwrap_or_default()
        .into_iter()
        .take(4)
        .map(notchling_engine::checks::upgrades::job_json)
        .collect();
    let first = jobs
        .first()
        .and_then(|j| j.get("id").cloned())
        .unwrap_or_default();
    model.set_upgrades(
        "/Users/me/src/app",
        &json!({"jobs": jobs, "runs": [{"job": first, "item": "", "state": "running"}]}),
    );
    model
}

pub fn config() -> Value {
    json!({
        "project": "/Users/me/src/app",
        "found": true,
        "sets": [
            {
                "name": "fast",
                "hash": "a".repeat(64),
                "state": "approved",
                "steps": [
                    {"id": "fmt", "run": ["cargo", "fmt", "--check"]},
                    {"id": "lint", "run": ["cargo", "clippy", "--workspace"]},
                ],
                "lastRun": {"at": "2026-12-10T09:12:30Z", "hash": "a".repeat(64), "verdict": "pass", "ms": 4200, "sandboxed": true, "steps": []},
            },
            {
                "name": "full",
                "hash": "b".repeat(64),
                "state": "changed",
                "steps": [{"id": "test", "run": ["cargo", "test", "--workspace"]}],
                "lastRun": {"at": "2026-12-09T18:00:00Z", "hash": "c".repeat(64), "verdict": "fail", "ms": 185000, "sandboxed": true, "steps": []},
            },
            {
                "name": "phone",
                "hash": "d".repeat(64),
                "state": "not_approved",
                "steps": [{"id": "test", "run": ["flutter", "test"]}],
            },
            {
                "name": "nightly",
                "hash": "e".repeat(64),
                "state": "approved",
                "steps": [{"id": "e2e", "run": ["tools/e2e.sh"]}],
                "lastRun": {"at": "2026-12-09T18:00:00Z", "hash": "e".repeat(64), "verdict": "fail", "ms": 185000, "sandboxed": true, "steps": []},
            },
        ],
    })
}

pub fn sets() -> SetsModel {
    SetsModel {
        project: Some("/Users/me/src/app".to_owned()),
        sets: parse(&config()),
        found: true,
        load: Load::Ready,
        busy: None,
        note: None,
    }
}
