use super::copy::EVENTS;
use super::*;
use crate::activity::{ActivityRow, EventsDb};
use crate::cost::account_log::{account_at, Entry};
use crate::delegate::choice::replay::{old_choice, one_login, STEP};
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Switches = Vec<(Tool, Vec<Entry>)>;

type Days = BTreeMap<i64, BTreeMap<String, usize>>;

pub(super) struct Logins<'a> {
    switches: &'a [(Tool, Vec<Entry>)],
    seats: Vec<(String, String)>,
    jobs: HashMap<&'static str, Days>,
}

fn day(at: f64) -> i64 {
    (at / DAY).floor() as i64
}

fn uses_seats(tool: &str) -> bool {
    Tool::from_name(tool).is_some_and(|tool| target::of(tool).uses_seats())
}

impl<'a> Logins<'a> {
    pub fn of(switches: &'a [(Tool, Vec<Entry>)], seats: &[Place], asked: &[Asked]) -> Logins<'a> {
        let own = |seat: &Place| (seat.tool.clone(), seat.key.clone());
        let mut logins = Logins {
            switches,
            seats: seats.iter().map(own).collect(),
            jobs: HashMap::new(),
        };
        for one in asked {
            if logins.has(one.tool.raw(), &one.account) {
                let days = logins.jobs.entry(one.tool.raw()).or_default();
                let jobs = days.entry(day(one.due.at)).or_default();
                *jobs.entry(one.account.clone()).or_default() += 1;
            }
        }
        logins
    }

    fn has(&self, tool: &str, login: &str) -> bool {
        let mut seats = self.seats.iter();
        seats.any(|(of, key)| of == tool && key == login)
    }

    fn busiest(&self, tool: &str, at: f64) -> Option<String> {
        let days = self.jobs.get(tool)?;
        let near = |own: &&i64| (**own - day(at)).abs();
        let jobs = &days[days.keys().min_by_key(near)?];
        let most = jobs.values().max()?;
        let first = jobs.iter().find(|(_, count)| *count == most);
        first.map(|(login, _)| login.clone())
    }

    pub fn in_use(&self, tool: &str, at: f64) -> Option<String> {
        let log = self.switches.iter().find(|(of, _)| of.raw() == tool);
        let said = log.map(|(_, log)| account_at(at, log));
        let fallback = || uses_seats(tool).then(|| self.busiest(tool, at)).flatten();
        said.filter(|login| self.has(tool, login)).or_else(fallback)
    }

    pub fn days_open(&self, (from, to): (f64, f64)) -> Vec<(&str, f64)> {
        let tools: BTreeSet<&str> = self.seats.iter().map(|(tool, _)| tool.as_str()).collect();
        let steps = ((to - from) / STEP).ceil() as usize;
        let open = |tool: &str| {
            let times = (0..steps).map(|step| from + step as f64 * STEP);
            times.filter(|at| self.in_use(tool, *at).is_none()).count()
        };
        let told = tools.into_iter().filter(|tool| !uses_seats(tool));
        told.map(|tool| (tool, open(tool) as f64 * STEP / DAY))
            .collect()
    }

    fn uses(&self, seat: &Place, at: f64) -> bool {
        self.in_use(&seat.tool, at).as_deref() == Some(seat.key.as_str())
    }

    fn one_job_on_the_others(&self, seats: &mut [Place], at: f64) {
        let jobs: Vec<(String, String, u32)> = seats
            .iter()
            .map(|seat| (seat.tool.clone(), seat.key.clone(), seat.running))
            .collect();
        for seat in seats {
            let tool = Tool::from_name(&seat.tool);
            let takes_account = tool.is_some_and(|tool| target::of(tool).takes_account());
            if !takes_account || !uses_seats(&seat.tool) || self.uses(seat, at) {
                continue;
            }
            let own = jobs
                .iter()
                .filter(|(tool, key, _)| *tool == seat.tool && *key == seat.key);
            let all: u32 = own.map(|(.., running)| running).sum();
            seat.most = Some(1_u32.saturating_sub(all - seat.running));
        }
    }

    pub fn for_the_old(&self, seats: &mut [Place], at: f64) {
        self.one_job_on_the_others(seats, at);
        for seat in seats {
            seat.main = self.uses(seat, at);
        }
    }

    pub fn for_the_new(&self, seats: &mut [Place], chat: Option<Tool>, at: f64) {
        self.one_job_on_the_others(seats, at);
        one_login(seats, &|seat| self.uses(seat, at), at);
        for seat in seats {
            let of_chat = chat.is_some_and(|tool| tool.raw() == seat.tool);
            seat.main = of_chat && self.uses(seat, at);
        }
    }
}

fn to(at: f64, id: &str) -> Entry {
    Entry { at, id: id.into() }
}

#[test]
fn the_login_in_use_is_the_one_the_log_names_and_only_a_tool_with_seats_falls_back_to_the_busiest()
{
    let job = |tool: &str, model: &str, account: &str, at: f64| {
        let mut one = done(tool, model, at, 10.0);
        one.account = Some(account.into());
        one.description = format!("{account} {at}");
        one
    };
    let codex = |account: &str, at: f64| job("codex", "gpt-6-sol", account, START + at * DAY);
    let asked = Case::of(vec![
        codex("a", 0.1),
        codex("b", 0.2),
        codex("b", 0.25),
        codex("a", 3.1),
        codex("gone", 3.15),
        codex("gone", 3.2),
        job("claude", "opus", "c", START + HOUR),
    ])
    .asked();
    let seats = [
        seat(Tool::Codex, "a"),
        seat(Tool::Codex, "b"),
        seat(Tool::Codex, "logged"),
        seat(Tool::Claude, "c"),
    ];
    let log = vec![to(START + 5.0 * DAY, "logged"), to(START + 9.0 * DAY, "x")];
    let claude = vec![to(START + 2.0 * DAY, "c")];
    let switches = [(Tool::Codex, log), (Tool::Claude, claude)];
    let logins = Logins::of(&switches, &seats, &asked);
    let codex = |at: f64| logins.in_use("codex", START + at * DAY);
    assert_eq!(codex(0.3).as_deref(), Some("b"), "two of three jobs");
    assert_eq!(codex(3.3).as_deref(), Some("a"), "the only one with a plan");
    assert_eq!(codex(6.0).as_deref(), Some("logged"));
    let unknown = codex(9.5);
    assert_eq!(unknown.as_deref(), Some("a"), "the nearest day with jobs");
    let claude = |at: f64| logins.in_use("claude", START + at * DAY);
    assert_eq!(claude(0.1), None, "the busiest is probably not it");
    assert_eq!(claude(2.0).as_deref(), Some("c"));
    assert_eq!(logins.in_use("agy", START), None);
    let mains = |seats: &[Place]| -> Vec<bool> { seats.iter().map(|seat| seat.main).collect() };
    let mut old = seats.to_vec();
    logins.for_the_old(&mut old, START + 6.0 * DAY);
    assert_eq!(mains(&old), [false, false, true, true]);
    let mut new = seats.to_vec();
    logins.for_the_new(&mut new, Some(Tool::Claude), START + 6.0 * DAY);
    assert_eq!(mains(&new), [false, false, false, true]);
}

fn two_codex_logins() -> TempDir {
    let data = TempDir::new("replay-real-logins");
    data.write("data/settings.json", &settings(&[]));
    for turn in 0..28 {
        let at = START + (f64::from(turn) * 12.0 + 1.0) * HOUR;
        let (account, resets_in) = match turn % 14 {
            13 => (MAIL, 1.0),
            _ => (OTHER_MAIL, 6.0),
        };
        let mut one = done("codex", "gpt-6-sol", at, 30.0);
        one.account = Some(account.into());
        let week = ((at - START) / (7.0 * DAY)).floor();
        let seen = |read_at: f64| PlanUse {
            account: account.into(),
            week_resets_at: Some(START + (week * 7.0 + resets_in) * DAY),
            session_resets_at: Some(at + 4.0 * HOUR),
            ..used(5.0, 5.0, read_at)
        };
        one.use_at_start = Some(seen(at - 1.0));
        one.use_at_end = Some(seen(at + 1_801.0));
        saved(&data, &one);
    }
    data
}

fn jobs_by_login(data: &TempDir) -> [[String; 3]; 2] {
    let text = run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap();
    says_nothing_private(&text);
    ["account 1 (codex)", "account 2 (codex)"].map(|name| {
        let row = text.lines().find(|line| line.starts_with(name));
        let row = row.unwrap_or_else(|| panic!("{name} in {text}"));
        let mut cells = row.split_whitespace().skip(3).map(str::to_string);
        [(); 3].map(|()| cells.next().unwrap())
    })
}

#[test]
fn both_choices_stay_on_the_codex_login_in_use() {
    let data = two_codex_logins();
    let [other, mail] = jobs_by_login(&data);
    assert_eq!(other, ["26", "28", "28"], "it did the most jobs each day");
    assert_eq!(mail, ["2", "0", "0"]);
    let daemon = data.path("data/daemon");
    std::fs::create_dir_all(&daemon).unwrap();
    let mut events = EventsDb::open(&daemon.join(EVENTS)).unwrap();
    for (row, days, login) in [(1, 0.0, OTHER_MAIL), (2, 7.0, MAIL)] {
        let at = ((START + days * DAY) as i64 - 60) * 1_000;
        let mut switched = ActivityRow::blank(row, at, "account.switched");
        switched.f = json!({ "provider": "codex", "to": login }).to_string();
        events.insert(&[switched]).unwrap();
    }
    drop(events);
    let [other, mail] = jobs_by_login(&data);
    assert_eq!(other, ["26", "14", "14"], "until the switch");
    assert_eq!(mail, ["2", "14", "14"], "from the switch on");
}

#[test]
fn the_days_without_a_claude_login_in_use_are_told() {
    let data = folder_with_jobs();
    let told = || run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap();
    let line = |days: f64| {
        format!(
            "days on which the log names no login in use, so none counts as it: claude {days:.1}\n"
        )
    };
    let text = told();
    assert!(text.contains(&line(14.0)), "{text}");
    let daemon = data.path("data/daemon");
    std::fs::create_dir_all(&daemon).unwrap();
    let mut events = EventsDb::open(&daemon.join(EVENTS)).unwrap();
    let at = ((START + 4.5 * DAY) * 1_000.0) as i64;
    let mut switched = ActivityRow::blank(1, at, "account.switched");
    switched.f = json!({ "provider": "claude", "to": MAIL }).to_string();
    events.insert(&[switched]).unwrap();
    drop(events);
    let text = told();
    assert!(text.contains(&line(4.5)), "{text}");
}

const GEMINI: &str = "gemini-4-hydrogen";
const AGY_STEPS: [(&str, &str); 1] = [("agy", GEMINI)];

fn agy_seat(key: &str, model: &str, running: u32) -> Place {
    Place {
        pool: model.into(),
        offers: vec![Offer {
            model: model.into(),
            maker: target::maker_of(model).unwrap_or_default().into(),
            roles: vec!["code".into()],
            ..Offer::default()
        }],
        session: Some(Window {
            used: 10.0,
            resets_at: None,
            worth: None,
        }),
        most: (model == GEMINI).then_some(2),
        running,
        ..seat(Tool::Agy, key)
    }
}

#[test]
fn an_antigravity_login_not_in_use_runs_one_job_in_both_choices() {
    let switches = [(Tool::Agy, vec![to(START, "in-use")])];
    let wanted = Job {
        role: "code".into(),
        ..Job::default()
    };
    let old = old_choice(|_| &AGY_STEPS);
    for (in_use, other, others_opus, taken) in [
        (2, 0, 0, Some("other")),
        (2, 1, 0, None),
        (2, 0, 1, None),
        (1, 1, 0, Some("in-use")),
    ] {
        let mut opus = agy_seat("other", "opus", others_opus);
        opus.offers[0].roles.clear();
        let seats = [
            agy_seat("in-use", GEMINI, in_use),
            agy_seat("other", GEMINI, other),
            opus,
        ];
        let logins = Logins::of(&switches, &seats, &[]);
        let shown = format!("{in_use} {other} {others_opus}");
        let mut own = seats.to_vec();
        logins.for_the_old(&mut own, START);
        let by_old = old(&wanted, &mut own, START).ok();
        let by_old = by_old.map(|(seat, _)| own[seat].key.as_str());
        assert_eq!(by_old, taken, "the old choice, {shown}");
        let mut own = seats.to_vec();
        logins.for_the_new(&mut own, None, START);
        let by_new = match choice::choose(&wanted, &own, START).decision {
            Decision::Take { seat, .. } => Some(own[seat].key.as_str()),
            _ => None,
        };
        assert_eq!(by_new, taken, "the new choice, {shown}");
    }
}
