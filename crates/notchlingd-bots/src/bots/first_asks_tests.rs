use super::*;
use crate::bots_personal_brain::Run;
use crate::bots_personal_wire::{pool_from, telling_first_ask};
use crate::bots_review_ports::Delegate;
use crate::bots_review_real::{MakeDeps, RealReviewer, ROLE as REVIEW};
use crate::checks_mistakes_build::{Picker, PoolPicker};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{Pool, PoolAccount};
use notchling_engine::delegate::quota;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::switches;
use notchling_engine::settings::Settings;
use serde_json::{json, Value};
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const NOW: f64 = 1_800_000_000.0;
const HOUR: f64 = 3_600.0;
const PICKS: &str = "code.claude=opus high; review.claude=opus high; judge.claude=opus high; \
                     code.antigravity=gemini-4-hydrogen high; \
                     review.antigravity=gemini-4-hydrogen high; \
                     judge.antigravity=gemini-4-hydrogen high; code.codex=gpt-6-sol high; \
                     review.codex=gpt-6-sol high; judge.codex=gpt-6-sol high";

thread_local! {
    static CLOCK: Cell<f64> = const { Cell::new(NOW) };
}

struct Logins(Tool);

impl Pool for Logins {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let session = match tool {
            Tool::Claude => 74.9,
            other if other == self.0 => 100.0,
            _ => return Vec::new(),
        };
        vec![PoolAccount {
            id: "in-use".into(),
            label: "in-use".into(),
            active: true,
            reachable: true,
            session: Some(session),
            week: Some(20.0),
            session_resets_at: Some(CLOCK.get() + 2.0 * HOUR),
            ..PoolAccount::default()
        }]
    }
}

fn folders(root: &Path) -> Folders {
    Folders {
        home: root.join("home"),
        codex_home: root.join("codex"),
        antigravity: root.join("agy"),
        claude_json: root.join("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: false,
        catalog_file: root.join("catalog.json"),
        quota_dir: Some(root.join("quota")),
    }
}

fn set_up(root: &Path, new_choice: bool) -> MakeDeps {
    beside(root, Tool::Agy, new_choice)
}

fn beside(root: &Path, other: Tool, new_choice: bool) -> MakeDeps {
    std::fs::create_dir_all(root.join("codex")).unwrap();
    let models = r#"{"models":[{"slug":"gpt-6-sol","priority":1,"visibility":"list"}]}"#;
    std::fs::write(root.join("codex/models_cache.json"), models).unwrap();
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    settings
        .set("delegateClaudeAccounts", json!(["in-use"]))
        .unwrap();
    for tool in [Tool::Codex, Tool::Agy] {
        let on = json!(tool == other);
        settings.set(switches::key_of(tool), on).unwrap();
    }
    let (made, binary) = (folders(root), root.join("claude"));
    Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.new_choice = new_choice;
        deps.capture = Arc::new(|_, _| Some("gemini-4-hydrogen-high\tH\n".to_string()));
        deps.agy_binary = Some(made.home.join("agy-bin").display().to_string());
        deps.codex_binary = None;
        deps.claude_binary = Some(binary.clone());
        deps.pool = Some(Arc::new(Logins(other)));
        deps.quota = Some(quota::Source {
            dir: made.home.join("quota"),
            clock: || CLOCK.get(),
        });
        deps
    })
}

fn at(root: &Path, hours: f64) {
    CLOCK.set(NOW + hours * HOUR);
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    let asked_at = format!("{PICKS}{}", " ".repeat((hours * 10.0) as usize));
    settings.set("costPicks", json!(asked_at)).unwrap();
}

fn found_at(root: &Path, hours: [f64; 4], ask: &dyn Fn() -> bool) -> [bool; 4] {
    hours.map(|hour| {
        at(root, hour);
        ask()
    })
}

const HOURS: [f64; 4] = [0.0, 2.5, 4.9, 5.0];
const AFTER_FIVE: [bool; 4] = [false, false, false, true];

#[test]
fn a_bot_that_waited_five_hours_gets_what_was_kept_back() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let make = set_up(root, true);
    let reviewer = RealReviewer::with_deps(folders(root), make.clone(), root.join("work"));
    for role in [REVIEW, "code"] {
        let asked = || !reviewer.picks(role).is_empty();
        assert_eq!(found_at(root, HOURS, &asked), AFTER_FIVE, "{role}");
    }
    let picker = PoolPicker::with_deps(make.clone(), make.clone());
    let asked = || !picker.picks("code").is_empty();
    assert_eq!(found_at(root, HOURS, &asked), AFTER_FIVE, "the builder");
    let asked = || {
        picker
            .with_room("code")
            .is_ok_and(|picks| !picks.is_empty())
    };
    assert_eq!(found_at(root, HOURS, &asked), AFTER_FIVE, "with room");
}

#[test]
fn a_bot_does_not_wait_for_a_tool_it_may_not_use() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    for (other, at_once) in [(Tool::Codex, true), (Tool::Agy, false)] {
        let make = beside(root, other, true);
        let reviewer = RealReviewer::with_deps(folders(root), make, root.join("work"));
        at(root, 0.0);
        let picks = reviewer.picks(REVIEW);
        let claude = picks.iter().any(|pick| pick.0 == Tool::Claude.raw());
        assert_eq!(claude, at_once, "beside {other:?}: {picks:?}");
    }
}

#[test]
fn a_job_that_a_bot_starts_carries_the_first_ask_too() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let told = ["--waiting-since".to_string(), format!("{NOW:.0}")];
    for with_room in [false, true] {
        let started = |new_choice: bool| {
            let make = set_up(root, new_choice);
            let picker = PoolPicker::with_deps(make.clone(), make);
            let ask = || match with_room {
                true => picker.with_room("code").is_ok(),
                false => !picker.picks("code").is_empty(),
            };
            found_at(root, HOURS, &ask);
            picker.first_ask("code")
        };
        assert_eq!(started(true), told);
        assert!(started(false).is_empty(), "nothing new with the switch off");
    }
}

#[test]
fn the_first_ask_is_kept_while_the_job_waits_and_for_an_hour_after_a_pick() {
    let asks = FirstAsks::default();
    assert_eq!(asks.of("code", NOW), None);
    asks.opens("code", NOW);
    assert_eq!(asks.of("code", NOW), None);
    asks.waits("code", NOW + 0.7, NOW + 0.7);
    asks.waits("code", NOW + 3.0 * HOUR, NOW + 3.0 * HOUR);
    assert_eq!(asks.of("code", NOW + 5.0 * HOUR), Some(NOW));
    assert_eq!(asks.of("review", NOW + 5.0 * HOUR), None);
    asks.opens("code", NOW + 5.0 * HOUR);
    asks.opens("code", NOW + 5.5 * HOUR);
    assert_eq!(asks.of("code", NOW + 5.9 * HOUR), Some(NOW));
    assert_eq!(asks.of("code", NOW + 6.0 * HOUR), None);
    asks.waits("code", NOW + 7.0 * HOUR, NOW + 7.0 * HOUR);
    assert_eq!(asks.of("code", NOW + 30.9 * HOUR), Some(NOW + 7.0 * HOUR));
    assert_eq!(asks.of("code", NOW + 31.0 * HOUR), None);
}

type Seen = Arc<Mutex<Vec<Vec<String>>>>;

fn answering(replies: Vec<Value>) -> (Run, Seen) {
    let seen = Seen::default();
    let (keep, left) = (seen.clone(), Mutex::new(replies));
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        keep.lock().unwrap().push(args.to_vec());
        let mut left = left.lock().unwrap();
        Ok(match left.is_empty() {
            true => String::new(),
            false => left.remove(0).to_string(),
        })
    });
    (run, seen)
}

#[test]
fn an_assistant_tells_the_pool_and_its_turn_when_it_first_asked() {
    let none = json!({"picks": [], "error": "nothing has room", "waitingSince": NOW as i64});
    let found = json!({"picks": [{"tool": "codex", "model": "gpt-6-sol", "effort": "high"}]});
    let (run, seen) = answering(vec![none, found]);
    let asks = Arc::new(FirstAsks::default());
    let ask = |now: f64| pool_from(&run, "code", (&asks, now), &|_, _| None).unwrap();
    assert!(ask(NOW).is_empty());
    assert_eq!(ask(NOW + 5.0 * HOUR).len(), 1);
    let (turns, begun) = answering(Vec::new());
    let turns = telling_first_ask(turns, asks.clone(), || NOW + 5.1 * HOUR);
    for model in ["gpt-6-sol", "another"] {
        let args = ["delegate", "codex", "--model", model, "--json"].map(String::from);
        turns(&args, &|_| {}).unwrap();
    }
    let since = |args: &[String]| {
        let at = args.iter().position(|arg| arg == "--waiting-since")?;
        args.get(at + 1).cloned()
    };
    let told = |seen: &Seen| -> Vec<Option<String>> {
        seen.lock()
            .unwrap()
            .iter()
            .map(|args| since(args))
            .collect()
    };
    let first = Some(format!("{NOW:.0}"));
    assert_eq!(told(&seen), [None, first.clone()]);
    assert_eq!(told(&begun), [first, None]);
}

#[test]
fn an_assistant_says_nothing_new_with_the_switch_off() {
    let none = json!({"picks": [], "error": "no model for code"});
    let (run, seen) = answering(vec![none.clone(), none]);
    let asks = FirstAsks::default();
    for hours in [0.0, 5.0] {
        let now = NOW + hours * HOUR;
        pool_from(&run, "code", (&asks, now), &|_, _| None).unwrap();
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0], seen[1]);
}
