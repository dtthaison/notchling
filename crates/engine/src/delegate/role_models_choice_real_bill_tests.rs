use super::copy::{copied, EVENTS};
use super::run::{seats_of, Bill};
use super::*;
use crate::activity::{ActivityRow, EventsDb};
use crate::catalog::Catalog;
use crate::cost::account_log::Entry;
use crate::cost::ledger::{self, Call, TOOL_CLAUDE, TOOL_CODEX};
use crate::delegate::choice::Closed;
use crate::delegate::test_support;
use crate::tools::acp::fake::FakeSpawner;

fn call(tool: &str, session: &str, ts: f64, cost: Option<f64>) -> Call {
    Call {
        ts,
        tool: tool.into(),
        session: session.into(),
        agent: String::new(),
        sub: false,
        agent_type: None,
        model: "opus".into(),
        effort: None,
        input: 1,
        output: 1,
        cache_read: 0,
        write_5m: 0,
        write_1h: 0,
        split: false,
        cost,
    }
}

fn to(at: f64, id: &str) -> Entry {
    Entry { at, id: id.into() }
}

#[test]
fn chat_is_paid_by_the_account_in_use_and_a_job_by_its_own() {
    let jobs = vec![done("claude", "opus", START + HOUR, 10.0)];
    let session = jobs[0].session.clone().unwrap();
    let calls = [
        call(TOOL_CLAUDE, "chat", START + 60.0, Some(1.0)),
        call(TOOL_CLAUDE, "chat", START + 2.0 * HOUR, Some(2.0)),
        call(TOOL_CLAUDE, &session, START + HOUR + 9.0, Some(4.0)),
        call(TOOL_CLAUDE, "chat", START - DAY, Some(8.0)),
        call(TOOL_CLAUDE, "chat", START + 61.0, None),
        call(TOOL_CODEX, "chat", START + 60.0, Some(16.0)),
    ];
    let log = vec![to(START, "first"), to(START + HOUR, "second")];
    let bill = Bill {
        calls: &calls,
        logged: &[],
        switches: &[(Tool::Claude, log)],
    };
    assert_eq!(bill.of_sessions()[&session], 4.0);
    let case = Case::of(jobs);
    let (spent, unplaced) = case.with(|records| bill.chat(records, &bill.payers(records)));
    let told: Vec<(&str, f64, bool)> = spent
        .iter()
        .map(|one| (one.account.as_str(), one.work, one.chat))
        .collect();
    let paid = [
        ("first", 1.0, true),
        ("second", 2.0, true),
        ("one", 8.0, true),
    ];
    assert_eq!(told, paid, "the only account of a tool pays before the log");
    assert_eq!(unplaced, 16.0);
    let paid = jobs::work_of(&case.cost(0, 4.0).asked());
    assert!(paid.iter().all(|one| one.account == "one" && !one.chat));
    assert_eq!(paid.iter().map(|one| one.work).sum::<f64>(), 4.0);
}

fn logged(session: &str, account: &str, cost: Option<f64>) -> claude_log::Entry {
    claude_log::Entry {
        at: START + 3.0 * HOUR,
        account: account.into(),
        email: MAIL.into(),
        model: None,
        session: Some(session.into()),
        tokens: None,
        cost_usd: cost,
        ok: true,
        unknown: false,
    }
}

#[test]
fn a_job_only_the_log_knows_is_paid_once_by_the_account_it_names() {
    let calls = [
        call(TOOL_CLAUDE, "gone", START + HOUR, Some(1.0)),
        call(TOOL_CLAUDE, "free", START + HOUR, Some(2.0)),
    ];
    let logged = [
        logged("gone", "two", Some(5.0)),
        logged("free", "two", None),
    ];
    let mut lost = done("claude", "opus", START + HOUR, 10.0);
    (lost.account, lost.session) = (None, Some("gone".into()));
    let mut seated = done("codex", "gpt-6-sol", START + HOUR, 10.0);
    seated.account = None;
    let none = Case::of(Vec::new());
    let main = [(Tool::Claude, vec![to(START, "main")])];
    let bill = Bill {
        calls: &calls,
        logged: &logged,
        switches: &main,
    };
    none.with(|records| {
        let payers = bill.payers(records);
        let (spent, unplaced) = bill.chat(records, &payers);
        let told: Vec<(&str, f64)> = spent
            .iter()
            .map(|one| (one.account.as_str(), one.work))
            .collect();
        assert_eq!((told, unplaced), (vec![("two", 2.0), ("two", 5.0)], 0.0));
        assert_eq!(payers.of_job(&lost, START + HOUR), "two");
        lost.session = None;
        let own = payers.of_job(&lost, START + HOUR);
        assert_eq!(own, "", "the login of the chat isn't the job's");
        assert_eq!(payers.of_job(&seated, START + HOUR), "");
    });
    let seat = [(Tool::Codex, vec![to(START, "seat")])];
    let bill = Bill {
        switches: &seat,
        ..bill
    };
    let placed = none.with(|records| bill.payers(records).of_job(&seated, START + HOUR));
    assert_eq!(placed, "seat");
}

#[test]
fn a_call_without_a_price_is_priced_from_its_tokens_or_left_out() {
    let million = |tool: &str, session: &str, model: &str| Call {
        model: model.into(),
        input: 1_000_000,
        output: 0,
        ..call(tool, session, START, None)
    };
    let mut job = done("codex", "gpt-6.2-sol", START, 10.0);
    job.session = Some("job".into());
    let mut calls = [
        million(TOOL_CODEX, "chat", "gpt-6.2-sol"),
        million(TOOL_CODEX, "job", "codex"),
        million(TOOL_CODEX, "chat", "codex"),
        million(TOOL_CODEX, "job", "no-such-model"),
        million(TOOL_CLAUDE, "told", "no-such-model"),
        call(TOOL_CLAUDE, "chat", START, Some(7.0)),
    ];
    let logged = [logged("told", "one", Some(5.0))];
    let told = run::priced(&mut calls, &logged, &[job], &Catalog::built_in());
    let costs: Vec<Option<f64>> = calls.iter().map(|call| call.cost).collect();
    let priced = [Some(2.0), Some(2.0), None, None, None, Some(7.0)];
    assert_eq!(costs, priced, "a price is never made up");
    let count = |of: &jobs::ByTool, tool: Tool| of.get(tool.raw()).copied().unwrap_or(0);
    let counts = |tool: Tool| {
        let all = [&told.came, &told.priced, &told.said, &told.left];
        all.map(|of| count(of, tool))
    };
    assert_eq!(counts(Tool::Codex), [4, 2, 0, 2]);
    assert_eq!(counts(Tool::Claude), [1, 0, 1, 0]);
    assert_eq!(told.unnamed, 1);
}

#[cfg(unix)]
#[test]
fn a_database_in_use_is_copied_with_its_last_rows_and_not_touched() {
    let data = TempDir::new("replay-real-wal");
    let from = data.write("data/daemon/usage.db", "");
    std::fs::remove_file(&from).unwrap();
    let db = ledger::db::open_file(&from).unwrap();
    for turn in 0..50 {
        let one = call(TOOL_CLAUDE, "chat", START + f64::from(turn), Some(1.0));
        ledger::db::insert(&db, turn as u64, &one, "2026-12-24").unwrap();
    }
    let before = files(data.root());
    let to = data.path("copy.db");
    copy::copy_database(&from, &to).unwrap();
    let copy = ledger::db::open_file(&to).unwrap();
    assert_eq!(ledger::db::calls_since(&copy, START).len(), 50);
    let own = |all: Vec<(std::path::PathBuf, Vec<u8>)>| -> Vec<_> {
        let inside = |path: &Path| path.starts_with(data.path("data"));
        all.into_iter().filter(|(path, _)| inside(path)).collect()
    };
    assert!(own(before) == own(files(data.root())), "the source changed");
}

fn pooled(account: &str, pool: &str, at: f64) -> Read {
    let seen = PlanUse {
        pool: pool.into(),
        ..used(1.0, 1.0, at)
    };
    read(Tool::Agy, seen, account)
}

#[test]
fn an_account_has_a_plan_for_each_pool_and_an_account_turned_off_is_closed() {
    let rig = test_support::rig(FakeSpawner::new());
    let settings = settings(&["one"]);
    std::fs::write(rig.deps.settings_file().unwrap(), settings).unwrap();
    let offer = |model: &str| Offer {
        model: model.into(),
        ..Offer::default()
    };
    let mut offers = offers();
    offers.push((
        Tool::Agy,
        vec![offer("gemini-4-hydrogen"), offer("claude-opus-5-6")],
    ));
    let accounts = [
        (Tool::Claude, "one".to_string()),
        (Tool::Claude, "two".to_string()),
        (Tool::Codex, "cx".to_string()),
        (Tool::Agy, "ag".to_string()),
    ];
    let reads = [
        pooled("ag", "Gemini Models", START),
        pooled("other", "Claude and GPT models", START),
        read(
            Tool::Claude,
            PlanUse {
                pool: "opus".into(),
                ..used(1.0, 1.0, START)
            },
            "one",
        ),
    ];
    let with = (&rig.deps, &Keys::default(), START);
    let seats = seats_of(&accounts, &offers, &reads, with);
    let told: Vec<(&str, &str, bool, &str)> = seats
        .iter()
        .map(|seat| {
            let off = seat.closed == Some(Closed::Off);
            let model = seat.offers[0].model.as_str();
            (seat.key.as_str(), seat.pool.as_str(), off, model)
        })
        .collect();
    let plans = [
        ("one", "opus", false, "opus"),
        ("two", "", true, "opus"),
        ("cx", "", false, "gpt-6-sol"),
        ("ag", "Gemini Models", false, "gemini-4-hydrogen"),
        ("ag", "Claude and GPT models", false, "claude-opus-5-6"),
    ];
    assert_eq!(told, plans);
    assert_eq!(seats[3].most, Some(2), "two Gemini jobs on one account");
}

#[test]
fn a_replay_reads_the_chat_and_the_switches_of_the_folder() {
    let data = folder_with_jobs();
    let daemon = data.path("data/daemon");
    std::fs::create_dir_all(&daemon).unwrap();
    let usage = ledger::db::open_file(&daemon.join(ledger::FILE)).unwrap();
    for turn in 0..30 {
        let at = START + f64::from(turn) * 9.0 * HOUR;
        let one = call(TOOL_CLAUDE, "chat", at, Some(3.0));
        ledger::db::insert(&usage, turn as u64, &one, "2026-12-24").unwrap();
    }
    let chat = |line: &str| {
        let text = run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap();
        assert!(text.contains(line), "{line} in {text}");
        says_nothing_private(&text);
    };
    chat("chat without an account, left out: 90.00");
    let mut events = EventsDb::open(&daemon.join(EVENTS)).unwrap();
    let mut switched = ActivityRow::blank(1, (START as i64 - 60) * 1_000, "account.switched");
    switched.f = json!({ "provider": "claude", "to": MAIL }).to_string();
    events.insert(&[switched]).unwrap();
    chat("chat without an account, left out: 0.00");
    assert!(copied(&data.path("data")).is_ok());
}
