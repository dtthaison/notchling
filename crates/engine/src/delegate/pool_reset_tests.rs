use super::*;
use crate::limits::text::{clock, Zone};

const NOW: f64 = 1_794_400_000.0;
const HOUR: f64 = 3600.0;
const DAY: f64 = 86_400.0;

fn account(id: &str, session: f64, week: f64, resets_in: Option<f64>) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.invalid"),
        reachable: true,
        session: Some(session),
        week: Some(week),
        week_resets_at: resets_in.map(|secs| NOW + secs),
        ..PoolAccount::default()
    }
}

fn table() -> [PoolAccount; 3] {
    [
        account("a", 10.0, 20.0, Some(6.0 * DAY)),
        account("b", 46.0, 68.0, Some(2.0 * DAY)),
        account("c", 0.0, 100.0, Some(14.0 * HOUR)),
    ]
}

fn seat(tool: Tool, model: &str, accounts: &[PoolAccount]) -> Option<Seat> {
    rank(tool, model, accounts, None, true, NOW).best
}

fn picked(accounts: &[PoolAccount]) -> String {
    seat(Tool::Claude, "", accounts)
        .map(|s| s.id)
        .unwrap_or_default()
}

fn reason(accounts: &[PoolAccount]) -> String {
    seat(Tool::Claude, "", accounts)
        .map(|s| s.reason)
        .unwrap_or_default()
}

fn week_text(resets_in: f64) -> String {
    format!(", week resets {}", clock(NOW + resets_in, NOW, Zone::LOCAL))
}

#[test]
fn the_account_whose_week_resets_first_is_taken() {
    assert_eq!(picked(&table()), "b");
    let why = reason(&table());
    assert!(
        why.starts_with("b@example.invalid: 5h 46%, week 68%"),
        "{why}"
    );
    assert!(why.ends_with(&week_text(2.0 * DAY)), "{why}");
}

#[test]
fn an_account_near_its_five_hour_limit_waits_for_that_reset() {
    let mut accounts = table();
    accounts[1].session = Some(75.0);
    assert_eq!(picked(&accounts), "a");
    assert!(!reason(&accounts).contains("week resets"));
}

#[test]
fn a_busy_account_past_the_mark_takes_no_second_job() {
    let mut accounts = table();
    accounts[1].week = Some(72.0);
    assert_eq!(picked(&accounts), "b");
    accounts[1].jobs = 1;
    assert_eq!(picked(&accounts), "a");
}

#[test]
fn jobs_started_together_move_on_when_the_first_account_fills() {
    let taken = started(&mut table(), 13);
    let expected = [
        "b", "b", "b", "a", "a", "a", "a", "a", "a", "a", "b", "a", "b",
    ];
    assert_eq!(taken, expected);
}

fn started(accounts: &mut [PoolAccount], jobs: usize) -> Vec<String> {
    (0..jobs)
        .map(|_| {
            let id = picked(accounts);
            for row in accounts.iter_mut().filter(|row| row.id == id) {
                row.jobs += 1;
            }
            id
        })
        .collect()
}

#[test]
fn once_every_account_is_near_jobs_still_go_to_the_one_with_more_room() {
    let mut accounts = [
        account("a", 72.0, 10.0, Some(6.0 * DAY)),
        account("b", 40.0, 40.0, Some(2.0 * DAY)),
    ];
    assert_eq!(started(&mut accounts, 6), ["b", "b", "b", "b", "a", "b"]);
}

#[test]
fn among_accounts_near_their_five_hour_limit_room_counts_before_the_reset() {
    let near = [
        account("sooner", 84.0, 10.0, Some(2.0 * DAY)),
        account("roomier", 71.0, 10.0, Some(5.0 * DAY)),
    ];
    assert_eq!(picked(&near), "roomier");
    assert!(!reason(&near).contains("week resets"));
    let level = [
        account("later", 74.0, 10.0, Some(5.0 * DAY)),
        account("sooner", 71.0, 10.0, Some(2.0 * DAY)),
    ];
    assert_eq!(picked(&level), "sooner");
    assert!(reason(&level).ends_with(&week_text(2.0 * DAY)));
}

fn suggested(tool: Tool, accounts: &[PoolAccount]) -> String {
    settle(tool, "", accounts, Verdict::Room, NOW)
        .1
        .map(|s| s.id)
        .unwrap_or_default()
}

#[test]
fn a_tool_whose_plain_run_stays_on_the_active_login_suggests_it_while_it_has_room() {
    let active = PoolAccount {
        active: true,
        ..account("active", 40.0, 40.0, Some(6.0 * DAY))
    };
    let sooner = account("sooner", 10.0, 10.0, Some(DAY));
    for tool in [Tool::Codex, Tool::Agy] {
        let stays = [active.clone(), sooner.clone()];
        assert_eq!(suggested(tool, &stays), "active");
        let seat = settle(tool, "", &stays, Verdict::Room, NOW).1;
        assert!(seat.is_some_and(|s| !s.reason.contains("week resets")));
        let full = PoolAccount {
            session: Some(FULL_AT),
            ..active.clone()
        };
        assert_eq!(suggested(tool, &[full, sooner.clone()]), "sooner");
        let busy = PoolAccount {
            session: Some(BUSY_AT),
            jobs: 1,
            ..active.clone()
        };
        assert_eq!(suggested(tool, &[busy, sooner.clone()]), "sooner");
    }
}

#[test]
fn a_tool_that_claims_its_account_at_the_start_suggests_the_main_one_last() {
    let main = PoolAccount {
        active: true,
        ..account("main", 5.0, 10.0, Some(HOUR))
    };
    let helper = account("helper", 60.0, 60.0, Some(6.0 * DAY));
    let full = account("full", 0.0, 100.0, Some(DAY));
    assert_eq!(suggested(Tool::Claude, &[main.clone(), helper]), "helper");
    assert_eq!(
        suggested(Tool::Claude, &[main.clone(), full.clone()]),
        "main"
    );
    let out = Verdict::Out(Out {
        pool: "Claude Code".into(),
        what: "limit reached".into(),
        resets_at: None,
    });
    let (verdict, seat) = settle(Tool::Claude, "", &[main, full], out.clone(), NOW);
    assert_eq!((verdict, seat), (out, None));
}

#[test]
fn resets_within_an_hour_fall_back_to_the_lower_use() {
    let close = [
        account("a", 40.0, 40.0, Some(DAY)),
        account("b", 10.0, 10.0, Some(DAY + HOUR)),
    ];
    assert_eq!(picked(&close), "b");
    assert!(!reason(&close).contains("week resets"));
    let apart = [
        account("a", 40.0, 40.0, Some(DAY)),
        account("b", 10.0, 10.0, Some(DAY + HOUR + 1.0)),
    ];
    assert_eq!(picked(&apart), "a");
    assert!(reason(&apart).ends_with(&week_text(DAY)));
}

#[test]
fn a_tie_is_measured_from_the_first_reset_and_not_from_the_neighbour() {
    let chain = [
        account("a", 50.0, 50.0, Some(DAY)),
        account("b", 30.0, 30.0, Some(DAY + 3_000.0)),
        account("c", 10.0, 10.0, Some(DAY + 6_000.0)),
    ];
    assert_eq!(picked(&chain), "b");
}

#[test]
fn an_account_near_its_five_hour_limit_does_not_split_a_tie_among_the_others() {
    let accounts = [
        account("near", 80.0, 10.0, Some(DAY)),
        account("a", 40.0, 40.0, Some(DAY + 3_000.0)),
        account("b", 10.0, 10.0, Some(DAY + 4_000.0)),
    ];
    assert_eq!(picked(&accounts), "b");
}

#[test]
fn an_unknown_or_past_week_reset_comes_last() {
    let unknown = [
        account("a", 0.0, 0.0, None),
        account("b", 60.0, 60.0, Some(6.0 * DAY)),
    ];
    assert_eq!(picked(&unknown), "b");
    assert!(reason(&unknown).ends_with(&week_text(6.0 * DAY)));
    let past = [
        account("a", 0.0, 0.0, Some(-HOUR)),
        account("b", 60.0, 60.0, Some(6.0 * DAY)),
    ];
    assert_eq!(picked(&past), "b");
    let neither = [account("a", 30.0, 30.0, None), account("b", 5.0, 5.0, None)];
    assert_eq!(picked(&neither), "b");
    assert!(!reason(&neither).contains("week resets"));
}

#[test]
fn the_next_reset_never_outranks_the_weekly_one() {
    let mut first = account("a", 10.0, 10.0, Some(6.0 * DAY));
    first.resets_at = Some(NOW + 60.0);
    let mut second = account("b", 10.0, 10.0, Some(DAY));
    second.resets_at = Some(NOW + 4.0 * HOUR);
    assert_eq!(picked(&[first, second]), "b");
}

#[test]
fn a_lone_account_names_no_week_reset() {
    assert!(!reason(&table()[..1]).contains("week resets"));
}

#[test]
fn an_account_nothing_is_known_about_stays_behind_a_nearly_full_one() {
    let unknown = PoolAccount {
        session: None,
        week: None,
        ..account("a", 0.0, 0.0, None)
    };
    let near = account("b", 80.0, 80.0, None);
    assert_eq!(picked(&[unknown, near]), "b");
}

#[test]
fn the_caller_is_still_left_out() {
    let ranked = rank(Tool::Claude, "", &table(), Some("b"), true, NOW);
    assert_eq!(ranked.best.map(|s| s.id), Some("a".into()));
}

fn two_pools(id: &str, gemini: (f64, f64), third: (f64, f64)) -> PoolAccount {
    let pool = |name: &str, session: f64, resets_in: f64| PoolUse {
        session_resets_at: None,
        name: name.into(),
        session: Some(session),
        week: Some(20.0),
        week_resets_at: Some(NOW + resets_in),
    };
    PoolAccount {
        pools: vec![
            pool("Gemini Models", gemini.0, gemini.1),
            pool("Claude and GPT models", third.0, third.1),
        ],
        ..account(id, gemini.0.max(third.0), 20.0, Some(gemini.1.min(third.1)))
    }
}

#[test]
fn an_antigravity_model_goes_by_the_numbers_of_its_own_pool() {
    let accounts = [
        two_pools("a", (10.0, DAY), (10.0, 6.0 * DAY)),
        two_pools("b", (10.0, 3.0 * DAY), (10.0, 2.0 * DAY)),
    ];
    let taken = |model: &str| seat(Tool::Agy, model, &accounts).map(|s| s.id);
    assert_eq!(taken("gemini-4-hydrogen"), Some("a".into()));
    assert_eq!(taken("claude-sonnet-5-5"), Some("b".into()));
    let why = seat(Tool::Agy, "claude-sonnet-5-5", &accounts).map(|s| s.reason);
    assert!(why.is_some_and(|why| why.ends_with(&week_text(2.0 * DAY))));
    let near = [
        two_pools("a", (75.0, DAY), (10.0, DAY)),
        two_pools("b", (10.0, 3.0 * DAY), (75.0, 3.0 * DAY)),
    ];
    let gemini = seat(Tool::Agy, "gemini-4-hydrogen", &near).map(|s| s.id);
    assert_eq!(gemini, Some("b".into()));
    let claude = seat(Tool::Agy, "claude-sonnet-5-5", &near).map(|s| s.id);
    assert_eq!(claude, Some("a".into()));
}

#[test]
fn a_row_without_the_week_reset_still_reads_and_writes_as_before() {
    let old = r#"{"id":"a","label":"a","active":false,"reachable":true,"signedOut":false,
        "session":1.0,"week":2.0,"hits":[],"resetsAt":5.0,
        "pools":[{"name":"Gemini Models","session":1.0,"week":null}]}"#;
    let row: Option<PoolAccount> = serde_json::from_str(old).ok();
    let read = row.as_ref().map(|row| (row.resets_at, row.week_resets_at));
    assert_eq!(read, Some((Some(5.0), None)));
    assert_eq!(
        row.as_ref().map(|row| row.pools[0].week_resets_at),
        Some(None)
    );
    let written = serde_json::to_string(&row).unwrap_or_default();
    assert!(!written.contains("weekResetsAt"), "{written}");
    let new = serde_json::to_string(&two_pools("a", (1.0, DAY), (1.0, DAY))).unwrap_or_default();
    assert_eq!(new.matches("weekResetsAt").count(), 3, "{new}");
}

fn asked_by(caller: Option<&str>) -> Asker<'_> {
    Asker {
        caller,
        model: "",
        caps: Caps::OWN,
    }
}

fn main_last(accounts: &[PoolAccount]) -> String {
    rank_main_last(Tool::Claude, accounts, asked_by(None), NOW)
        .best
        .map(|s| s.id)
        .unwrap_or_default()
}

#[test]
fn the_main_account_is_taken_only_when_no_other_has_room() {
    let main = PoolAccount {
        active: true,
        ..account("main", 5.0, 10.0, Some(HOUR))
    };
    let helper = account("helper", 60.0, 60.0, Some(6.0 * DAY));
    let full = account("full", 0.0, 100.0, Some(DAY));
    assert_eq!(picked(&[main.clone(), helper.clone()]), "main");
    assert_eq!(main_last(&[main.clone(), helper]), "helper");
    assert_eq!(main_last(&[main.clone(), full]), "main");
    assert_eq!(main_last(&[main]), "main");
}

#[test]
fn a_helper_that_asks_is_not_given_its_own_job_while_another_has_room() {
    let main = PoolAccount {
        active: true,
        ..account("main", 5.0, 10.0, Some(HOUR))
    };
    let asks = account("asks", 5.0, 5.0, Some(DAY));
    let other = account("other", 60.0, 60.0, Some(6.0 * DAY));
    let pick = |accounts: &[PoolAccount]| {
        rank_main_last(Tool::Claude, accounts, asked_by(Some("asks")), NOW)
            .best
            .map(|s| s.id)
            .unwrap_or_default()
    };
    assert_eq!(pick(&[main.clone(), asks.clone(), other]), "other");
    assert_eq!(pick(&[main, asks.clone()]), "main");
    assert_eq!(pick(&[asks]), "asks");
}

#[test]
fn bot_caps_leave_an_account_out_before_the_order_is_applied() {
    for past in [
        account("b", 10.0, 72.0, Some(2.0 * DAY)),
        account("b", 65.0, 20.0, Some(2.0 * DAY)),
    ] {
        let accounts = [past, account("c", 5.0, 5.0, Some(6.0 * DAY))];
        let taken = |caps| {
            let asker = Asker {
                caps,
                ..asked_by(None)
            };
            rank_main_last(Tool::Claude, &accounts, asker, NOW)
                .best
                .map(|s| s.id)
                .unwrap_or_default()
        };
        assert_eq!(taken(Caps::OWN), "b");
        assert_eq!(taken(Caps::BOTS), "c");
    }
}

#[test]
fn the_suggestion_leaves_out_the_account_that_asks_as_the_claim_does() {
    let asks = PoolAccount {
        asking: true,
        ..account("b", 5.0, 5.0, Some(DAY))
    };
    let other = account("c", 5.0, 5.0, Some(6.0 * DAY));
    assert_eq!(suggested(Tool::Claude, &[asks.clone(), other.clone()]), "c");
    assert_eq!(suggested(Tool::Claude, std::slice::from_ref(&asks)), "b");
    let claimed = rank_main_last(Tool::Claude, &[asks, other], asked_by(Some("b")), NOW);
    assert_eq!(claimed.best.map(|s| s.id).as_deref(), Some("c"));
}

#[test]
fn a_models_own_week_does_not_keep_out_a_job_with_another_model() {
    let first = PoolAccount {
        model_weeks: vec![ModelWeek {
            model: "opus".into(),
            used: 90.0,
        }],
        ..account("b", 5.0, 30.0, Some(DAY))
    };
    let accounts = [first, account("c", 5.0, 5.0, Some(6.0 * DAY))];
    let taken = |model| seat(Tool::Claude, model, &accounts);
    for model in ["", "claude-opus-5-6"] {
        assert_eq!(taken(model).map(|s| s.id).as_deref(), Some("c"), "{model}");
    }
    let found = taken("sonnet").map(|s| (s.id, s.reason));
    let (id, reason) = found.unwrap_or_default();
    assert_eq!(id, "b");
    assert!(reason.contains("week 30%"), "{reason}");
}
