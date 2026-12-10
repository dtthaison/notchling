use notchling_engine::checks::files::MemFiles;
use notchling_engine::checks::{scan, NoSpawn};

use super::model::{ChecksModel, Load};
use crate::views::ViewSpec;

pub const VIEWS: [ViewSpec; 1] = [ViewSpec {
    name: "checks",
    size: (620.0, 1700.0),
    about: "the Checks section of Settings > Delivery: a monorepo's scorecard by layer with dots, notes and evidence (made-up files)",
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
    model
}
