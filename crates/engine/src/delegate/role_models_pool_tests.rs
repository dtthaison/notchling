use super::*;
use crate::delegate::command::{models_listing, models_listing_json};
use crate::delegate::pool::{Pool, PoolAccount};
use crate::delegate::quota::Out;
use crate::delegate::quota_switch::ModelQuota;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use serde_json::json;
use std::sync::Arc;

const AGY: &str = "gemini-4-hydrogen-high\tH\ngemini-4-argon-high\tA\n";

struct Fake(Vec<(Tool, Vec<PoolAccount>)>);

impl Pool for Fake {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        self.0
            .iter()
            .find(|(t, _)| *t == tool)
            .map(|(_, accounts)| accounts.clone())
            .unwrap_or_default()
    }
}

fn account(id: &str, session: Option<f64>, week: Option<f64>) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.invalid"),
        active: false,
        reachable: true,
        signed_out: false,
        session,
        week,
        hits: Vec::new(),
        ..PoolAccount::default()
    }
}

fn hit(pool: &str) -> ModelQuota {
    ModelQuota {
        model: None,
        out: Out {
            pool: pool.into(),
            what: "limit reached".into(),
            resets_at: None,
        },
        expires_at: crate::transcript::util::now_secs() + 3600.0,
        recorded_at: None,
    }
}

fn setup(pool: Vec<(Tool, Vec<PoolAccount>)>) -> Rig {
    let mut rig = rig(AcpFake::new());
    rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
    rig.deps.pool = Some(Arc::new(Fake(pool)));
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store
        .set("costPicks", json!("code.claude=opus high"))
        .unwrap();
    store
        .set("delegateClaudeAccounts", json!(["a", "b"]))
        .unwrap();
    rig
}

fn found(rig: &Rig, role: &str) -> (i32, Value) {
    let mut out = Vec::new();
    let args = vec!["--for".to_string(), role.to_string()];
    let code = models_listing_json(&args, &rig.deps, &mut out);
    (code, serde_json::from_slice(&out).unwrap())
}

#[test]
fn a_claude_job_goes_to_the_account_with_the_most_room_and_says_why() {
    let rig = setup(vec![(
        Tool::Claude,
        vec![
            account("a", Some(60.0), Some(40.0)),
            account("b", Some(10.0), Some(25.0)),
        ],
    )]);
    let (code, v) = found(&rig, "code");
    assert_eq!(code, 0);
    assert_eq!(
        v["picks"],
        json!([{
            "tool": "claude", "model": "opus", "effort": "high", "account": "b",
            "accountLabel": "b@example.invalid", "active": false,
            "reason": "b@example.invalid: 5h 10%, week 25%",
        }])
    );
}

#[test]
fn a_claude_job_with_every_account_at_its_limit_names_no_model() {
    let mut stopped = account("a", Some(0.0), Some(0.0));
    stopped.hits = vec![hit("Claude Code")];
    let rig = setup(vec![(
        Tool::Claude,
        vec![stopped, account("b", Some(90.0), Some(10.0))],
    )]);
    let (code, v) = found(&rig, "code");
    assert_eq!(code, 1);
    assert_eq!(v["picks"], json!([]));
}

#[test]
fn an_antigravity_pick_moves_to_another_login_when_the_active_one_is_at_its_limit() {
    let mut active = account("first", Some(30.0), None);
    active.active = true;
    active.hits = vec![hit("Antigravity CLI")];
    let rig = setup(vec![(
        Tool::Agy,
        vec![active, account("second", Some(20.0), None)],
    )]);
    let (code, v) = found(&rig, "review");
    assert_eq!(code, 0);
    assert_eq!(v["picks"][0]["tool"], "agy");
    assert_eq!(v["picks"][0]["account"], "second");
    assert_eq!(v["picks"][0]["active"], false);
}

#[test]
fn without_a_pool_the_picks_carry_no_reason() {
    let mut rig = setup(Vec::new());
    rig.deps.pool = None;
    let (code, v) = found(&rig, "code");
    assert_eq!(code, 0);
    assert_eq!(v["picks"][0]["account"], "auto");
    assert!(v["picks"][0].get("reason").is_none());
}

#[test]
fn the_text_pick_names_the_account_and_the_reason() {
    let rig = setup(vec![(
        Tool::Claude,
        vec![
            account("a", Some(60.0), None),
            account("b", Some(5.0), None),
        ],
    )]);
    let mut out = Vec::new();
    let args = vec!["--for".to_string(), "code".to_string()];
    assert_eq!(models_listing(&args, &rig.deps, &mut out), 0);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "claude --model opus --effort high --account auto\nnote: opus: b@example.invalid: 5h 5%\n"
    );
}

fn printed(rig: &Rig) -> String {
    let mut out = Vec::new();
    let args = vec!["--for".to_string(), "code".to_string()];
    assert_eq!(models_listing(&args, &rig.deps, &mut out), 0);
    String::from_utf8(out).unwrap()
}

fn main_and_helper() -> Rig {
    let now = crate::transcript::util::now_secs();
    let mut main = account("a", Some(5.0), Some(10.0));
    main.active = true;
    main.week_resets_at = Some(now + 3_600.0);
    let mut helper = account("b", Some(60.0), Some(60.0));
    helper.week_resets_at = Some(now + 6.0 * 86_400.0);
    setup(vec![(Tool::Claude, vec![main, helper])])
}

#[test]
fn the_line_to_run_leaves_the_account_to_the_claim_and_the_json_names_todays() {
    let rig = main_and_helper();
    let text = printed(&rig);
    assert!(
        text.starts_with("claude --model opus --effort high --account auto\n"),
        "{text}"
    );
    let (_, v) = found(&rig, "code");
    assert_eq!(v["picks"][0]["account"], "b", "{v}");
    assert_eq!(v["picks"][0]["active"], false, "{v}");
}

#[test]
fn the_only_account_turned_on_is_named_in_the_line_to_run() {
    let mut main = account("a", Some(5.0), Some(10.0));
    main.active = true;
    main.off = true;
    let helper = account("b", Some(60.0), Some(60.0));
    let rig = setup(vec![(Tool::Claude, vec![main, helper])]);
    let file = rig.deps.settings_file().unwrap();
    crate::settings::Settings::open(&file)
        .unwrap()
        .set("delegateClaudeAccounts", json!(["b"]))
        .unwrap();
    let text = printed(&rig);
    assert!(
        text.starts_with("claude --model opus --effort high --account b\n"),
        "{text}"
    );
}

#[test]
fn the_only_account_turned_on_is_named_by_the_id_the_pool_shows() {
    let rig = setup(vec![(
        Tool::Claude,
        vec![account("acct-4f2a", Some(10.0), Some(10.0))],
    )]);
    let file = rig.deps.settings_file().unwrap();
    crate::settings::Settings::open(&file)
        .unwrap()
        .set("delegateClaudeAccounts", json!(["raw-uuid:raw-org"]))
        .unwrap();
    let text = printed(&rig);
    assert!(
        text.starts_with("claude --model opus --effort high --account acct-4f2a\n"),
        "{text}"
    );
    assert!(!text.contains("raw-uuid"), "{text}");
}

fn full_file_rig(second: PoolAccount) -> Rig {
    use super::quota_tests::{card, codex, put, set, setup as quota_setup};
    use crate::providers::usage::Reached;
    let mut active = account("first", Some(100.0), Some(99.4));
    active.active = true;
    let mut rig = quota_setup();
    rig.deps.pool = Some(Arc::new(Fake(vec![(Tool::Agy, vec![active, second])])));
    let mut q = card();
    set(&mut q, "Gemini Models", "Week", 99.4);
    set(&mut q, "Claude and GPT models", "Week", 100.0);
    put(&rig, "antigravity", &q);
    put(&rig, "codex", &codex(Some(Reached::Credits)));
    rig
}

fn agy_seats(v: &Value) -> Vec<String> {
    v["picks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["tool"] == "agy")
        .filter_map(|p| p["account"].as_str().map(str::to_string))
        .collect()
}

fn codex_picks(v: &Value) -> usize {
    v["picks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["tool"] == "codex")
        .count()
}

#[test]
fn a_codex_pool_the_quota_file_says_is_full_stays_out_though_another_login_has_room() {
    use super::quota_tests::{codex, put, room, setup as quota_setup};
    use crate::providers::usage::Reached;
    let mut active = account("first", Some(100.0), Some(100.0));
    active.active = true;
    let mut rig = quota_setup();
    rig.deps.pool = Some(Arc::new(Fake(vec![(
        Tool::Codex,
        vec![active, account("second", Some(0.0), Some(0.0))],
    )])));
    put(&rig, "antigravity", &room());
    put(&rig, "codex", &codex(None));
    let (_, v) = found(&rig, "review-final");
    assert_eq!(codex_picks(&v), 1, "{v}");
    put(&rig, "codex", &codex(Some(Reached::Credits)));
    let (_, v) = found(&rig, "review-final");
    assert_eq!(codex_picks(&v), 0, "{v}");
    assert_eq!(v["picks"][0]["tool"], "agy", "{v}");
}

#[test]
fn an_antigravity_pool_the_quota_file_says_is_full_stays_out_when_no_allowed_login_has_room() {
    let off = PoolAccount {
        off: true,
        ..account("second", Some(0.0), Some(0.0))
    };
    let (_, v) = found(&full_file_rig(off), "review");
    assert!(agy_seats(&v).is_empty(), "{v}");
    let unreachable = PoolAccount {
        reachable: false,
        ..account("second", Some(0.0), Some(0.0))
    };
    let (_, v) = found(&full_file_rig(unreachable), "review");
    assert!(agy_seats(&v).is_empty(), "{v}");
}

#[test]
fn an_antigravity_pool_the_quota_file_says_is_full_moves_to_an_allowed_login_with_room() {
    let (_, v) = found(
        &full_file_rig(account("second", Some(0.0), Some(0.0))),
        "review",
    );
    assert_eq!(agy_seats(&v), vec!["second".to_string()], "{v}");
}

#[test]
fn an_antigravity_login_full_in_the_gemini_pool_is_no_seat_for_a_gemini_model() {
    use super::pool::PoolUse;
    let pools = ["Gemini Models", "Gemini 4 Argon"]
        .into_iter()
        .map(|name| PoolUse {
            session_resets_at: None,
            name: name.into(),
            session: Some(97.0),
            week: None,
            week_resets_at: None,
        })
        .chain(std::iter::once(PoolUse {
            session_resets_at: None,
            name: "Claude and GPT models".into(),
            session: Some(0.0),
            week: None,
            week_resets_at: None,
        }))
        .collect();
    let second = PoolAccount {
        pools,
        ..account("second", Some(0.0), Some(0.0))
    };
    let (_, v) = found(&full_file_rig(second), "review");
    assert!(agy_seats(&v).is_empty(), "{v}");
}
