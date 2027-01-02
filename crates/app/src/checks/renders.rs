use notchling_engine::checks::files::MemFiles;
use notchling_engine::checks::model::Scorecard;

use super::lessons::Today;
use super::model::{ChecksModel, Load};
use super::sets::{parse, SetsModel};
use crate::actions::SendFailure;
use crate::views::ViewSpec;
use notchling_locale as t;
use serde_json::{json, Value};

pub const VIEWS: [ViewSpec; 8] = [
    ViewSpec {
        name: "checks",
        size: (620.0, 2800.0),
        about: "Settings > Checks: four check sets (approved with a passed run, changed since approval with a run of an earlier version, never approved, approved with a failed run), an Upgrades card of the jobs that fit with one running, and a monorepo's scorecard by layer with dots, notes and evidence (made-up files)",
    },
    lessons_view(
        "checks-lessons-off",
        "the lessons that are off: one the user turned off, one an agent asked for, each with the reason, the day and Turn On",
    ),
    lessons_view(
        "checks-lessons-offered",
        "the lessons on offer with Set Up and Turn Off: one with the reason it was off before, one whose builder runs",
    ),
    lessons_view(
        "checks-lessons-unknown",
        "the lessons Notchling can't tell about, each with what it couldn't read",
    ),
    lessons_view(
        "checks-lessons-on",
        "the lessons that are on, behind one open line with their count",
    ),
    lessons_view(
        "checks-lesson-sheet",
        "the sheet that asks for the reason, after a refused Turn Off",
    ),
    lessons_view(
        "checks-undo-plan",
        "Settings > Checks, Undo Setup after the first press: what goes back, what stays and why, with Undo Setup and Cancel",
    ),
    lessons_view(
        "checks-undo-failed",
        "Settings > Checks, Undo Setup after a part failed: what went back, what couldn't, and Try Again",
    ),
];

pub fn undo_of(name: &str) -> Option<(Value, Option<SendFailure>)> {
    let back = [
        "remove Claude Code's Stop hook",
        "delete .notchling/checks.json",
    ];
    let rows = |line: fn(&str) -> String| back.map(|part| json!({ "text": line(part) }));
    let stays = t::settings::checks_undo_stays(
        t::settings::checks_undo_gate_retries(),
        t::settings::checks_undo_why_changed(),
    );
    let plan = json!({"canUndo": true, "setup": "s1", "plan": "h1",
        "goesBack": rows(t::settings::checks_undo_goes_back),
        "stays": [{ "text": stays }]});
    let went = rows(t::settings::checks_undo_went_back);
    let failed = SendFailure {
        message: String::new(),
        data: Some(json!({"reason": "undo_failed", "wentBack": [went[1]],
            "failed": [{ "text": format!("{} (it changed just now)", back[0]) }]})),
    };
    match name {
        "checks-undo-plan" => Some((plan, None)),
        "checks-undo-failed" => Some((plan, Some(failed))),
        _ => None,
    }
}

const fn lessons_view(name: &'static str, about: &'static str) -> ViewSpec {
    ViewSpec {
        name,
        size: (620.0, 2000.0),
        about,
    }
}

pub const TODAY: Today = Today {
    now: 1_798_700_000.0,
    offset: 0,
};

pub struct LessonsShown {
    pub states: &'static [&'static str],
    pub sheet: bool,
}

pub fn lessons_of(name: &str) -> Option<LessonsShown> {
    let (states, sheet): (&[&str], bool) = match name {
        "checks-lessons-off" => (&["off"], false),
        "checks-lessons-offered" => (&["offered"], false),
        "checks-lessons-unknown" => (&["unknown"], false),
        "checks-lessons-on" => (&["on"], false),
        "checks-lesson-sheet" => (&["off", "offered", "unknown", "on"], true),
        _ => return None,
    };
    Some(LessonsShown { states, sheet })
}

pub fn lessons(states: &[&str]) -> Value {
    let all: Value = serde_json::from_str(include_str!("fixtures/lessons.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
    let rows = states.iter().filter_map(|state| all.get(state)?.as_array());
    let rows: Vec<&Value> = rows.flatten().collect();
    json!({"project": "/Users/me/src/app", "lessons": rows, "filesCut": true})
}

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
    let card = serde_json::from_str::<Scorecard>(include_str!("fixtures/scorecard.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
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
    let jobs: Vec<Value> = serde_json::from_str(include_str!("fixtures/upgrade-jobs.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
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
        can_draft: false,
        setup_busy: false,
        setup_note: None,
        load: Load::Ready,
        busy: None,
        note: None,
    }
}
