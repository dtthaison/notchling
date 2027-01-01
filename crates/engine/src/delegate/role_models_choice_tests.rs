pub(super) use super::super::quota_tests::put;
pub(super) use super::super::quota_tests::NOW;
use super::super::quota_tests::{codex, room, setup};
use super::*;
use crate::delegate::addresses::Keys;
use crate::delegate::command::{models_listing, models_listing_json};
use crate::delegate::pool::Pool;
use crate::delegate::record;
use crate::delegate::test_support::Rig;
use std::sync::Arc;

pub(super) const DAY: f64 = 86_400.0;
const PICKS: &str = "code.codex=gpt-6-sol high; code.agy=gemini-4-hydrogen high; \
                     code.claude=opus high";

struct Seats(Vec<(Tool, PoolAccount)>);

impl Pool for Seats {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        self.0
            .iter()
            .filter(|(of, _)| *of == tool)
            .map(|(_, account)| account.clone())
            .collect()
    }
}

pub(super) fn account(id: &str, week: f64, resets_in_days: f64) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.com"),
        reachable: true,
        session: Some(5.0),
        week: Some(week),
        session_resets_at: Some(NOW + 3.0 * 3_600.0),
        week_resets_at: Some(NOW + resets_in_days * DAY),
        ..PoolAccount::default()
    }
}

pub(super) fn rig(seats: Vec<(Tool, PoolAccount)>) -> Rig {
    let mut rig = setup();
    rig.deps.new_choice = true;
    rig.deps.agy_binary = Some("agy".into());
    let mut store = crate::settings::Settings::open(&rig.deps.settings_file().unwrap()).unwrap();
    store.set("costPicks", json!(PICKS)).unwrap();
    store
        .set("delegateClaudeAccounts", json!(["main", "second"]))
        .unwrap();
    put(&rig, "antigravity", &room());
    put(&rig, "codex", &codex(None));
    rig.deps.pool = Some(Arc::new(Seats(seats)));
    rig
}

pub(super) fn three() -> Vec<(Tool, PoolAccount)> {
    let mut main = account("main", 50.0, 1.0);
    main.active = true;
    let mut codex = account("cx", 10.0, 5.0);
    codex.active = true;
    vec![
        (Tool::Claude, main),
        (Tool::Claude, account("second", 10.0, 2.0)),
        (Tool::Codex, codex),
        (Tool::Agy, account("ag", 10.0, 3.0)),
    ]
}

pub(super) fn ask(rig: &Rig, args: &[&str]) -> (i32, Value) {
    let mut out = Vec::new();
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let code = models_listing_json(&args, &rig.deps, &mut out);
    (code, serde_json::from_slice(&out).unwrap_or_default())
}

pub(super) fn text(rig: &Rig, args: &[&str]) -> (i32, String) {
    let mut out = Vec::new();
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let code = models_listing(&args, &rig.deps, &mut out);
    (code, String::from_utf8(out).unwrap())
}

fn state_of<'a>(v: &'a Value, account: &str, model: &str) -> &'a str {
    v["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["account"] == account && c["model"] == model)
        .and_then(|c| c["state"].as_str())
        .unwrap_or("none")
}

#[test]
fn code_goes_to_the_account_whose_week_is_lost_first() {
    let mut seats = three();
    let (code, v) = ask(&rig(seats.clone()), &["--for", "code"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["picks"][0]["account"], "main", "{v}");
    assert!(v.get("candidates").is_none());
    seats[0].1.week = Some(69.0);
    let (_, v) = ask(&rig(seats), &["--for", "code", "--explain"]);
    assert_eq!(v["picks"][0]["account"], "second", "{v}");
    assert_eq!(v["choiceInUse"], true);
    assert_eq!(state_of(&v, "main", "opus"), "keptBack");
    assert_eq!(state_of(&v, "second", "opus"), "taken");
    assert_eq!(state_of(&v, "ag", "gemini-4-hydrogen"), "fits");
}

#[test]
fn the_line_leaves_the_claude_account_to_the_claim() {
    let mut seats = three();
    seats[0].1.week = Some(69.0);
    let (code, said) = text(&rig(seats), &["--for", "code"]);
    assert_eq!(code, 0);
    let first = said.lines().next().unwrap();
    assert_eq!(first, "claude --model opus --effort high --account auto");
    assert!(said.contains("its week resets first"), "{said}");
}

#[test]
fn the_line_leaves_it_to_the_claim_with_one_account_too() {
    for (new_choice, account) in [(true, "auto"), (false, "second")] {
        let mut seats = three();
        seats.remove(0);
        let mut rig = rig(seats);
        rig.deps.new_choice = new_choice;
        let file = rig.deps.settings_file().unwrap();
        let mut store = crate::settings::Settings::open(&file).unwrap();
        store
            .set("delegateClaudeAccounts", json!(["second"]))
            .unwrap();
        for key in ["delegateCodex", "delegateAgy"] {
            store.set(key, json!(false)).unwrap();
        }
        let (code, said) = text(&rig, &["--for", "code"]);
        assert_eq!(code, 0, "{said}");
        let line = said.lines().find(|line| line.starts_with("claude"));
        let wanted = format!("claude --model opus --effort high --account {account}");
        assert_eq!(line, Some(wanted.as_str()), "{said}");
    }
}

#[test]
fn the_line_names_another_login_only_where_a_job_can_be_given_one() {
    let first = |tool: Tool, active: bool| {
        let mut own = account("own", 10.0, 3.0);
        own.active = active;
        let mut out = account("out", 10.0, 3.0);
        out.active = !active;
        out.signed_out = true;
        let seats = vec![(tool, out), (tool, own)];
        let (code, said) = text(&rig(seats), &["--for", "code"]);
        assert_eq!(code, 0, "{said}");
        said.lines().next().unwrap_or_default().to_string()
    };
    let agy = "agy --model gemini-4-hydrogen --effort high";
    assert_eq!(first(Tool::Agy, true), agy);
    assert_eq!(first(Tool::Agy, false), format!("{agy} --account own"));
    let codex = "codex --model gpt-6-sol --effort high";
    assert_eq!(first(Tool::Codex, false), codex);
}

#[test]
fn a_review_goes_to_another_provider_than_the_writer() {
    let mut rig = rig(three());
    let (_, v) = ask(&rig, &["--for", "review", "--written-by", "claude:opus"]);
    assert_eq!(v["picks"][0]["tool"], "agy", "{v}");
    let gemini = "agy:gemini-4-hydrogen";
    let (_, v) = ask(
        &rig,
        &["--for", "review", "--written-by", gemini, "--explain"],
    );
    assert_ne!(v["picks"][0]["tool"], "agy", "{v}");
    assert_eq!(state_of(&v, "ag", "gemini-4-hydrogen"), "wroteIt");
    rig.deps.caller_tool = Some(Tool::Claude);
    let (_, v) = ask(&rig, &["--for", "review"]);
    assert_eq!(v["picks"][0]["tool"], "agy", "{v}");
}

#[test]
fn a_review_never_goes_to_the_model_that_wrote_the_code() {
    let mut seats = three();
    seats[2].1.week = Some(95.0);
    seats[3].1.week = Some(95.0);
    let rig = rig(seats);
    let (code, v) = ask(&rig, &["--for", "review", "--written-by", "claude:opus"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["picks"][0]["model"], "sonnet", "{v}");
}

#[test]
fn a_writer_that_is_no_tool_is_refused() {
    let rig = rig(three());
    for wrong in ["", "nobody", "claude:"] {
        let (code, said) = text(&rig, &["--for", "review", "--written-by", wrong]);
        assert_eq!(code, 2, "{wrong}");
        assert!(said.contains("--written-by"), "{said}");
    }
}

#[test]
fn nothing_fits_says_when_to_try_again_and_an_urgent_job_borrows() {
    let mut seats = three();
    seats[0].1.week = Some(69.0);
    seats[1].1.week = Some(90.0);
    seats[2].1.week = Some(75.0);
    seats[3].1.week = Some(75.0);
    let rig = rig(seats);
    let (code, v) = ask(&rig, &["--for", "code"]);
    assert_eq!(code, 1, "{v}");
    assert_eq!(v["tryAgainAt"], json!(NOW + 3.0 * 3_600.0), "{v}");
    assert!(v["error"].as_str().unwrap().contains("try again"), "{v}");
    let (code, v) = ask(&rig, &["--for", "code", "--urgent"]);
    assert_eq!(code, 0, "{v}");
    assert_ne!(v["picks"][0]["tool"], "claude", "{v}");
    let reason = v["picks"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("urgent"), "{v}");
}

#[test]
fn an_image_goes_to_a_tool_that_makes_images() {
    let rig = rig(three());
    let (code, v) = ask(&rig, &["--for", "image", "--explain"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["picks"][0]["tool"], "agy", "{v}");
    assert_eq!(v["candidates"].as_array().unwrap().len(), 2, "{v}");
    let (_, said) = text(&rig, &["--for", "image"]);
    let first = said.lines().next().unwrap();
    assert!(first.starts_with("agy --effort "), "{said}");
}

#[test]
fn a_role_with_two_picks_names_two_models_of_two_providers() {
    let rig = rig(three());
    let (code, v) = ask(&rig, &["--for", "review-secrets"]);
    assert_eq!(code, 0, "{v}");
    let picks = v["picks"].as_array().unwrap();
    assert_eq!(picks.len(), 2, "{v}");
    assert_ne!(picks[0]["tool"], picks[1]["tool"], "{v}");
}

#[test]
fn a_tool_that_is_off_and_an_unknown_role_are_refused_as_before() {
    let rig = rig(three());
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set("delegateAgy", json!(false)).unwrap();
    let (_, v) = ask(&rig, &["--for", "code", "--explain"]);
    let rows = v["candidates"].as_array().unwrap();
    assert!(rows.iter().all(|row| row["tool"] != "agy"), "{v}");
    assert_eq!(v["notes"], json!([switches::note(Tool::Agy)]));
    let (code, v) = ask(&rig, &["--for", "nothing"]);
    assert_eq!(code, 1);
    let error = v["error"].as_str().unwrap();
    assert!(error.starts_with("no model marked for nothing"), "{v}");
}

#[test]
fn while_the_switch_is_off_the_pick_stays_and_explain_only_shows() {
    let mut seats = three();
    seats[0].1.week = Some(69.0);
    let mut rig = rig(seats);
    rig.deps.new_choice = false;
    let (_, before) = ask(&rig, &["--for", "code"]);
    assert_eq!(before["picks"][0]["tool"], "agy", "{before}");
    let (_, v) = ask(&rig, &["--for", "code", "--explain"]);
    assert_eq!(v["picks"], before["picks"]);
    assert_eq!(v["choiceInUse"], false);
    assert_eq!(state_of(&v, "second", "opus"), "taken");
    let (_, said) = text(&rig, &["--for", "code", "--explain"]);
    assert!(said.contains("isn't in use yet"), "{said}");
}

#[test]
fn the_bots_get_the_same_choice_and_the_reason_when_nothing_has_room() {
    let mut seats = three();
    let roles = Roles::load(None);
    seats[0].1.week = Some(69.0);
    let picks = room::with_room("code", &roles, &rig(seats.clone()).deps).unwrap();
    assert_eq!(picks, [("claude".into(), "opus".into(), "high".into())]);
    for (_, account) in &mut seats {
        account.week = Some(95.0);
    }
    let full = room::with_room("code", &roles, &rig(seats).deps).unwrap_err();
    assert_eq!(full.len(), 1, "{full:?}");
}

pub(super) fn job(
    started: f64,
    model: &str,
    write: bool,
    outcome: record::End,
) -> record::Delegation {
    let rig = setup();
    let mut options = rig.options(Tool::Codex, "work");
    options.write = write;
    options.model = Some(model.into());
    let mut job = record::Delegation::new("parent", "", &options, started, 1);
    job.session = Some(format!("s-{started}"));
    job.ended = Some(started + 60.0);
    job.outcome = Some(outcome);
    job
}

#[test]
fn the_records_of_past_jobs_become_rows() {
    use crate::delegate::choice::learn::End;
    let mut limited = job(3.0, "gpt-6-sol", true, record::End::Failed);
    limited.tried_accounts = vec!["cx".into()];
    let jobs = [
        job(1.0, "gpt-6-sol", true, record::End::Ok),
        job(2.0, "gpt-6-astra", false, record::End::Failed),
        limited,
        job(4.0, "gpt-6-sol", false, record::End::Stopped),
    ];
    let costs = [("s-1".to_string(), 2.5)].into_iter().collect();
    let whole = (&Keys::default(), NOW);
    let rows = log::rows_of(&jobs, &costs, &["gpt-6-astra".to_string()], whole).jobs;
    let seen: Vec<(&str, bool, End, Option<f64>)> = rows
        .iter()
        .map(|row| (row.role.as_str(), row.special, row.end, row.work))
        .collect();
    assert_eq!(
        seen,
        [
            ("code", false, End::Well, Some(2.5)),
            ("review", true, End::Badly, None),
            ("code", false, End::Limit, None),
            ("read", false, End::Stopped, None),
        ]
    );
    assert!(rows.iter().all(|row| row.maker == "codex"));
}
