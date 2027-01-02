use super::super::tests::{job, DAY};
use super::*;
use crate::delegate::choice::learn::{learn, End, ReadingRow, Rows};
use crate::delegate::claude_log;
use crate::delegate::record::{self, Delegation, PlanUse};
use crate::words::delegate::seat_full;
use notchling_core::testutil::TempDir;
use std::collections::HashMap;

#[path = "role_models_choice_real_bill_tests.rs"]
mod bill;
#[path = "role_models_choice_real_copy_tests.rs"]
mod copy;
#[path = "role_models_choice_real_jobs_tests.rs"]
mod jobs;
#[path = "role_models_choice_real_logins_tests.rs"]
mod logins;
#[path = "role_models_choice_real_plans_tests.rs"]
mod plans;
#[path = "role_models_choice_real_report_tests.rs"]
mod report;
#[path = "role_models_choice_real_run_tests.rs"]
mod run;
#[path = "role_models_choice_real_size_tests.rs"]
mod size;
#[path = "role_models_choice_real_waits_tests.rs"]
mod waits;

use jobs::{asked, Asked, Past, Records, World};
use plans::{plans_of, resets, Found, Read, Sizes, Spent};

const START: f64 = 1_798_000_000.0;
const HOUR: f64 = 3_600.0;
const SPAN: (f64, f64) = (START, START + 14.0 * DAY);
const MAIL: &str = "someone@example.com";
const OTHER_MAIL: &str = "other@example.com";
const PROMPT: &str = "Rename the secret rocket";
const FOLDER: &str = "private-rocket-folder";

fn done(tool: &str, model: &str, at: f64, minutes: f64) -> Delegation {
    let mut one = job(at, model, true, record::End::Ok);
    one.tool = tool.into();
    one.session = Some(format!("{tool}-{}", at as i64));
    one.ended = Some(at + minutes * 60.0);
    one.account = Some("one".into());
    one.description = format!("job {at}");
    one.folder = None;
    one.pid = 0;
    one
}

fn offers() -> Vec<(Tool, Vec<Offer>)> {
    let offer = |model: &str, roles: &[&str]| Offer {
        model: model.into(),
        maker: target::maker_of(model).unwrap_or_default().into(),
        roles: roles.iter().map(|role| role.to_string()).collect(),
        ..Offer::default()
    };
    vec![
        (Tool::Claude, vec![offer("opus", &["code", "review"])]),
        (Tool::Codex, vec![offer("gpt-6-sol", &["code", "review"])]),
    ]
}

struct Case {
    jobs: Vec<Delegation>,
    costs: HashMap<String, f64>,
}

impl Case {
    fn of(jobs: Vec<Delegation>) -> Case {
        Case {
            jobs,
            costs: HashMap::new(),
        }
    }

    fn cost(mut self, at: usize, work: f64) -> Case {
        let session = self.jobs[at].session.clone().unwrap();
        self.costs.insert(session, work);
        self
    }

    fn with<T>(&self, run: impl FnOnce(&Records<'_>) -> T) -> T {
        run(&Records {
            jobs: &self.jobs,
            costs: &self.costs,
            reviewers: &["opus".to_string(), "gpt-6-sol".to_string()],
            keys: &Keys::default(),
            now: SPAN.1,
        })
    }

    fn asked(&self) -> Vec<Asked> {
        let world = World {
            offers: &offers(),
            main_maker: Some("claude"),
            spent: &self.costs,
            payer: &|_, _| String::new(),
        };
        self.with(|records| asked(records, &world, SPAN).0)
    }
}

#[test]
fn a_chain_of_retries_is_one_job_asked_for_once() {
    let again = |tool: &str, model: &str, at: f64, end: record::End| {
        let mut one = done(tool, model, at, 10.0);
        one.description = PROMPT.into();
        one.outcome = Some(end);
        one
    };
    let hour = |at: f64| START + at * HOUR;
    let mut first = again("claude", "opus", hour(1.0), record::End::Failed);
    first.attempt_accounts = vec!["one".into(), "two".into()];
    first.skipped_accounts = ["one", "two"].map(seat_full).to_vec();
    let case = Case::of(vec![
        first,
        again("codex", "gpt-6-sol", hour(2.0), record::End::Stopped),
        again("claude", "opus", hour(3.0), record::End::Ok),
        again("claude", "opus", hour(4.0), record::End::Ok),
        again("claude", "opus", hour(4.1), record::End::Ok),
    ])
    .cost(2, 7.0);
    let asked = case.asked();
    assert_eq!(asked.len(), 3, "a job that ended well is not asked again");
    let one = &asked[0];
    assert_eq!((one.due.at, one.due.work), (hour(1.0), 7.0));
    assert_eq!((one.due.takes, one.limits, one.well), (600.0, 2, true));
    assert_eq!(one.tool, Tool::Claude);
}

#[test]
fn a_follow_up_is_the_same_job_and_lasts_both_times() {
    let mut one = done("claude", "opus", START + HOUR, 10.0);
    one.last_started = Some(START + 5.0 * HOUR);
    one.ended = Some(START + 5.0 * HOUR + 300.0);
    one.followups = 1;
    one.earlier_plans = vec![record::PlanTime {
        account: "one".into(),
        began: START + HOUR,
        ended: START + HOUR + 600.0,
        ..record::PlanTime::default()
    }];
    let asked = Case::of(vec![one]).cost(0, 3.0).asked();
    assert_eq!(asked.len(), 1);
    let due = &asked[0].due;
    assert_eq!((due.at, due.takes), (START + HOUR, 900.0));
}

#[test]
fn a_job_whose_work_is_unknown_gets_the_learned_usual_amount() {
    let mut jobs: Vec<Delegation> = (0..8)
        .map(|turn| done("claude", "opus", START + f64::from(turn) * HOUR, 20.0))
        .collect();
    jobs.push(done("codex", "gpt-6-sol", START + 8.0 * HOUR, 20.0));
    let mut case = Case::of(jobs);
    for (at, work) in [4.0, 4.0, 5.0, 5.0, 5.0, 6.0, 6.0].into_iter().enumerate() {
        case = case.cost(at, work);
    }
    let asked = case.asked();
    let unknown: Vec<&Asked> = asked.iter().filter(|one| !one.known).collect();
    assert_eq!(unknown.len(), 2);
    assert!(unknown.iter().all(|one| one.due.work == 5.0), "{asked:?}");
    let mut open = done("claude", "opus", START + 9.0 * HOUR, 20.0);
    (open.ended, open.outcome) = (None, None);
    case.jobs.push(open);
    let asked = case.asked();
    assert_eq!(asked[9].due.takes, 1_200.0, "as long as the others");
}

#[test]
fn a_review_knows_who_wrote_the_code_only_when_a_record_says_so() {
    let mut wrote = done("codex", "gpt-6-sol", START + HOUR, 10.0);
    wrote.folder = Some(FOLDER.into());
    let review = |at: f64, folder: &str| {
        let mut one = done("claude", "opus", at, 10.0);
        one.write = false;
        one.folder = Some(folder.into());
        one
    };
    let case = Case::of(vec![
        review(START + 1.0, FOLDER),
        wrote,
        review(START + 2.0 * HOUR, FOLDER),
        review(START + 3.0 * HOUR, "elsewhere"),
    ]);
    let asked = case.asked();
    let said = |at: usize| {
        let one = &asked[at];
        let due = &one.due;
        (due.maker.as_deref(), due.author.as_deref(), one.writer)
    };
    assert_eq!(asked[0].due.role, "review");
    assert!(asked[0].due.special);
    assert_eq!(said(0), (Some("claude"), None, false), "written later");
    assert_eq!(said(1), (None, None, false), "not a review");
    assert_eq!(said(2), (Some("codex"), Some("gpt-6-sol"), true));
    assert_eq!(said(3), (Some("claude"), None, false));
}

#[test]
fn a_job_of_a_tool_without_a_plan_is_left_out_and_counted() {
    let mut case = Case::of(vec![done("claude", "opus", START + HOUR, 1.0)]);
    case.jobs.push(done("notchling", "qwen", START + HOUR, 1.0));
    case.jobs.push(done("claude", "opus", START - HOUR, 1.0));
    let world = World {
        offers: &offers(),
        main_maker: None,
        spent: &HashMap::new(),
        payer: &|_, _| String::new(),
    };
    let (asked, left) = case.with(|records| asked(records, &world, SPAN));
    assert_eq!((asked.len(), left.without_plan), (1, 1));
}

fn used(session: f64, week: f64, at: f64) -> PlanUse {
    PlanUse {
        account: "one".into(),
        session: Some(session),
        week: Some(week),
        session_resets_at: Some(START + 5.0 * HOUR),
        week_resets_at: Some(START + 3.0 * DAY),
        read_at: Some(at),
        ..PlanUse::default()
    }
}

#[test]
fn the_new_choice_learns_nothing_from_what_came_later() {
    let jobs: Vec<Delegation> = (0..8)
        .map(|turn| {
            let at = START + f64::from(turn) * HOUR;
            let mut one = done("claude", "opus", at, 30.0);
            one.use_at_start = Some(used(1.0, 1.0, at - 5.0));
            one.use_at_end = Some(used(2.0, 2.0, at + 1_805.0));
            one
        })
        .collect();
    let mut case = Case::of(jobs);
    for at in 0..8 {
        case = case.cost(at, 2.0);
    }
    let cutoff = START + 5.25 * HOUR;
    let rows: Rows = case.with(|records| Past::of(records).before(cutoff));
    assert_eq!(rows.jobs.len(), 6);
    assert!(rows.jobs.iter().all(|job| job.ended <= cutoff));
    assert!(rows.readings.iter().all(|read| read.at <= cutoff));
    let running = &rows.jobs[5];
    assert_eq!((running.work, running.part), (None, 0.0));
    assert_eq!((running.end, running.ended), (End::Stopped, cutoff));

    let mut changed = Case::of(case.jobs.clone());
    changed.costs = case.costs.clone();
    for late in &mut changed.jobs[5..] {
        late.outcome = Some(record::End::Failed);
        late.use_at_end = None;
        let session = late.session.clone().unwrap();
        changed.costs.insert(session, 900.0);
    }
    let other = changed.with(|records| Past::of(records).before(cutoff));
    assert_eq!(rows, other);
    assert_eq!(learn(&rows, cutoff), learn(&other, cutoff));
}

#[test]
fn a_running_job_is_learned_on_the_account_it_had_then() {
    let mut one = done("claude", "opus", START, 60.0);
    one.account = Some("two".into());
    one.earlier_plans = vec![record::PlanTime {
        account: "one".into(),
        began: START,
        ended: START + 1_800.0,
        ..record::PlanTime::default()
    }];
    let case = Case::of(vec![one]);
    let accounts = |cutoff: f64| -> Vec<String> {
        let rows = case.with(|records| Past::of(records).before(cutoff));
        rows.jobs.into_iter().map(|row| row.account).collect()
    };
    assert_eq!(accounts(START + 600.0), ["one"]);
    assert_eq!(accounts(START + 2_400.0), ["one", "two"]);

    let mut without_end = case.jobs.clone();
    without_end[0].ended = None;
    let case = Case::of(without_end);
    let accounts = |cutoff: f64| -> Vec<String> {
        let rows = case.with(|records| Past::of(records).before(cutoff));
        rows.jobs.into_iter().map(|row| row.account).collect()
    };
    assert_eq!(accounts(START + 600.0), ["one"], "no end was recorded");
    assert_eq!(accounts(START + 2_400.0), ["one", "two"]);
}

fn seat(tool: Tool, key: &str) -> Place {
    Place {
        id: key.into(),
        key: key.into(),
        tool: tool.raw().into(),
        ..Place::default()
    }
}

fn read(tool: Tool, seen: PlanUse, account: &str) -> Read {
    Read {
        tool,
        row: ReadingRow {
            at: seen.read_at.unwrap(),
            account: account.into(),
            pool: seen.pool,
            session: seen.session,
            week: seen.week,
            session_resets_at: seen.session_resets_at,
            week_resets_at: seen.week_resets_at,
        },
    }
}

fn spent(tool: Tool, account: &str, at: f64, work: f64, chat: bool) -> Spent {
    Spent {
        tool,
        account: account.into(),
        model: "opus".into(),
        at,
        work,
        chat,
    }
}

const NO_WINDOW_WHOLE: (f64, f64) = (START + 1.0, SPAN.1);

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn a_plan_is_as_big_as_its_readings_and_the_known_work_say() {
    let mut after = used(4.0, 9.0, START + 7.0 * HOUR);
    after.session_resets_at = Some(START + 12.0 * HOUR);
    let all = [
        read(Tool::Claude, used(10.0, 1.0, START + 600.0), "one"),
        read(Tool::Claude, used(30.0, 5.0, START + 7_200.0), "one"),
        read(Tool::Claude, after, "one"),
    ];
    let claude = |at: f64, work: f64, chat: bool| spent(Tool::Claude, "one", at, work, chat);
    let work = [
        claude(START + 900.0, 8.0, false),
        claude(START + 1_200.0, 2.0, true),
        claude(START + 6.5 * HOUR, 10.0, false),
        claude(START + 9.0 * HOUR, 20.0, false),
        spent(Tool::Codex, "one", START + 901.0, 500.0, false),
    ];
    let seats = vec![seat(Tool::Claude, "one")];
    let (plans, sizes) = plans_of(seats, &all, &work, 1.0, (SPAN, NO_WINDOW_WHOLE));
    assert!(close(plans[0].session_work, 50.0), "{plans:?}");
    assert!(close(plans[0].week_work, 250.0), "{plans:?}");
    assert!(close(plans[0].week_used, 2.5), "{plans:?}");
    let found = (sizes.session.rise, sizes.week.rise);
    assert_eq!(found, (1, 1));
    assert_eq!(plans[0].week_resets_at, START + 3.0 * DAY);
    assert_eq!(plans[0].chat, [(START + 1_200.0, 2.0)]);
}

#[test]
fn a_reading_of_the_week_before_says_nothing_about_how_full_this_one_begins() {
    let mut old = used(1.0, 80.0, START + 60.0);
    old.week_resets_at = Some(START);
    let all = [
        read(Tool::Claude, old, "one"),
        read(Tool::Claude, used(1.0, 10.0, START + 120.0), "one"),
    ];
    let seats = vec![seat(Tool::Claude, "one")];
    let (plans, _) = plans_of(seats, &all, &[], 2.0, (SPAN, NO_WINDOW_WHOLE));
    assert!(close(plans[0].week_work, 100.0), "{plans:?}");
    assert!(close(plans[0].week_used, 10.0), "{plans:?}");
}

#[test]
fn an_account_without_readings_gets_the_median_of_its_tool() {
    let (mut all, mut work) = (Vec::new(), Vec::new());
    for (account, amount) in [("a", 10.0), ("b", 20.0), ("c", 90.0)] {
        let claude = |seen: PlanUse| read(Tool::Claude, seen, account);
        all.push(claude(used(0.0, 0.0, START + 60.0)));
        all.push(claude(used(50.0, 10.0, START + 7_200.0)));
        work.push(spent(Tool::Claude, account, START + 900.0, amount, false));
    }
    let mut seats: Vec<Place> = ["a", "b", "c", "unread"]
        .map(|key| seat(Tool::Claude, key))
        .to_vec();
    seats.push(seat(Tool::Codex, "cx"));
    let (plans, sizes) = plans_of(seats, &all, &work, 3.0, (SPAN, NO_WINDOW_WHOLE));
    assert!(close(plans[3].session_work, 40.0), "{plans:?}");
    assert!(close(plans[3].week_work, 200.0), "{plans:?}");
    assert!(close(plans[4].session_work, 30.0), "a usual job is 10 %");
    assert!(close(plans[4].week_work, 150.0), "and 2 % of a week");
    let found = |one: &Found| (one.rise, one.median, one.plain);
    assert_eq!(found(&sizes.session), (3, 1, 1));
    assert_eq!(found(&sizes.week), (3, 1, 1));
    assert_eq!(sizes.resets_unknown, 2);
}

#[test]
fn a_week_ends_when_the_readings_say_so() {
    let day = |at: f64| START + at * DAY;
    let ends = |at: &[f64]| resets(at.iter().map(|at| day(*at)).collect(), SPAN);
    assert_eq!(ends(&[3.0, 3.01, 10.0]).unwrap(), [day(3.01), day(10.0)]);
    let early = "a window that began early ended the one before";
    assert_eq!(ends(&[5.0, 9.0]).unwrap(), [day(2.0), day(9.0)], "{early}");
    assert_eq!(ends(&[12.0]).unwrap(), [day(5.0), day(12.0)]);
    let unread = "no reading for over a week";
    assert_eq!(
        ends(&[3.0, 12.0]).unwrap(),
        [3.0, 5.0, 12.0].map(day),
        "{unread}"
    );
    assert_eq!(
        ends(&[3.0, 25.0]).unwrap(),
        [3.0, 4.0, 11.0, 18.0, 25.0].map(day),
        "{unread}"
    );
    assert_eq!(ends(&[]), None);
}

fn saved(data: &TempDir, job: &Delegation) {
    let text = serde_json::to_string(job).unwrap();
    data.write(&format!("data/delegations/{}", job.file_name()), &text);
}

fn cost_line(job: &Delegation) -> String {
    let entry = claude_log::Entry {
        at: job.ended.unwrap(),
        account: job.account.clone().unwrap(),
        email: MAIL.into(),
        model: job.model.clone(),
        session: job.session.clone(),
        tokens: None,
        cost_usd: Some(2.0),
        ok: true,
        unknown: false,
    };
    serde_json::to_string(&entry).unwrap()
}

fn settings(claude: &[&str]) -> String {
    json!({ "values": { "delegateClaudeAccounts": claude } }).to_string()
}

fn folder_with_jobs() -> TempDir {
    let data = TempDir::new("replay-real");
    data.write("data/settings.json", &settings(&[MAIL, OTHER_MAIL]));
    let mut logged = Vec::new();
    for turn in 0..40 {
        let at = START + f64::from(turn) * 7.5 * HOUR;
        let (tool, model) = match turn % 4 {
            3 => ("codex", "gpt-6-sol"),
            _ => ("claude", "opus"),
        };
        let account = if turn % 2 == 0 { MAIL } else { OTHER_MAIL };
        let mut one = done(tool, model, at, 30.0);
        one.description = format!("{PROMPT} {turn}");
        one.folder = Some(format!("{FOLDER}/{turn}"));
        one.parent_cwd = FOLDER.into();
        one.account = Some(account.into());
        one.account_label = Some(MAIL.into());
        let seen = |week: i32, read_at: f64| PlanUse {
            account: account.into(),
            week_resets_at: Some(START + 20.0 * DAY),
            session_resets_at: Some(at + 4.0 * HOUR),
            ..used(5.0, f64::from(week), read_at)
        };
        one.use_at_start = Some(seen(turn, at - 1.0));
        one.use_at_end = Some(seen(turn + 1, at + 1_801.0));
        saved(&data, &one);
        if tool == "claude" {
            logged.push(cost_line(&one));
        }
    }
    data.write(
        &format!("data/{}", claude_log::FILE_NAME),
        &logged.join("\n"),
    );
    data
}

fn files(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => found.extend(files(&path)),
            false => found.push((path.clone(), std::fs::read(&path).unwrap())),
        }
    }
    found.sort();
    found
}

fn says_nothing_private(text: &str) {
    for word in ["example.com", "someone", "rocket", "acct-", "replay-real"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    assert!(!text.contains(std::path::MAIN_SEPARATOR), "{text}");
}

#[test]
fn a_replay_says_only_numbers_and_leaves_the_folder_as_it_was() {
    let data = folder_with_jobs();
    let before = files(data.root());
    let text = run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap();
    assert!(before == files(data.root()), "the folder changed");
    says_nothing_private(&text);
    for line in [
        "jobs: 40",
        "work not known: 10",
        "accounts: 3, plans: 3",
        "account 3 (codex)",
        "most jobs side by side",
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
    for side in ["old", "new"] {
        let waits = format!("how long the jobs waited, {side} choice, in hours");
        assert!(text.contains(&waits), "{waits} in {text}");
    }
    let last = text.lines().last().unwrap();
    let said = ["can be trusted: ", "can't be trusted: "];
    assert!(said.iter().any(|said| last.starts_with(said)), "{last}");
}

#[test]
fn a_ledger_that_was_never_filled_counts_like_none() {
    let data = folder_with_jobs();
    let replay = || run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap();
    let without = replay();
    data.write("data/daemon/usage.db", "");
    assert_eq!(replay(), without);
}

#[test]
fn an_account_whose_tool_is_not_allowed_today_is_named_as_left_out() {
    let data = folder_with_jobs();
    data.write("data/settings.json", &settings(&[]));
    let replay = || run::replayed(&data.path("data"), 14.0, SPAN.1);
    let line = "accounts without a plan, their tool isn't allowed today: 2";
    let text = replay().unwrap();
    assert!(text.contains(line), "{text}");
    data.write("data/settings.json", MAIL);
    let told = replay().unwrap_err();
    assert_eq!(told, "the settings can't be read");
}

#[test]
fn a_replay_that_fails_names_no_file() {
    let data = TempDir::new("replay-real-none");
    let gone = run::replayed(&data.path("gone"), 14.0, SPAN.1).unwrap_err();
    says_nothing_private(gone);
    data.write("data/delegations/broken.json", "{");
    data.write("data/daemon/usage.db", MAIL);
    let broken = run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap_err();
    says_nothing_private(broken);
    assert_ne!(gone, broken);
}

#[test]
fn the_days_are_a_number() {
    assert_eq!(run::days(None), Ok(14.0));
    assert_eq!(run::days(Some("7")), Ok(7.0));
    for wrong in ["", "0", "-3", "NaN", "many"] {
        assert!(run::days(Some(wrong)).is_err(), "{wrong}");
    }
}

#[test]
#[ignore = "reads the folder in NOTCHLING_REPLAY_DATA; started by hand"]
fn replay_real_jobs() -> Result<(), &'static str> {
    let Some(folder) = std::env::var_os("NOTCHLING_REPLAY_DATA") else {
        return Ok(());
    };
    let days = run::days(std::env::var("NOTCHLING_REPLAY_DAYS").ok().as_deref())?;
    copy::sweep(&std::env::temp_dir());
    let now = crate::transcript::util::now_secs();
    println!("{}", run::replayed(Path::new(&folder), days, now)?);
    Ok(())
}
