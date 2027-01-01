use super::tests::*;
use super::*;
use crate::delegate::command::{run, Context};
use crate::delegate::options;
use crate::delegate::outcome::NO_ROOM;
use crate::delegate::pool::{Asker, Caps, PoolUse};
use crate::delegate::quota;
use crate::delegate::quota_switch::{ModelQuota, Progress, QuotaSwitch, Report};
use crate::delegate::record::{self, PlanUse};
use crate::delegate::target;
use crate::delegate::test_support::Rig;
use std::collections::BTreeSet;
use std::sync::Arc;

const PICKS: &str = "code.codex=gpt-6-sol high; code.agy=gemini-4-hydrogen high; \
                     code.claude=opus high; read.codex=gpt-6-sol high; \
                     read.agy=gemini-4-hydrogen high; read.claude=sonnet high";
const TOOLS: [Tool; 3] = [Tool::Codex, Tool::Agy, Tool::Claude];
const ROLES: [&str; 4] = ["code", "read", "review", "image"];

type Logins = Vec<(Tool, PoolAccount)>;
type Shape = fn(Tool, &mut Logins);

fn as_they_are(_: Tool, _: &mut Logins) {}

fn another_pool_is_full(_: Tool, rows: &mut Logins) {
    for (_, own) in rows.iter_mut().filter(|(of, _)| *of == Tool::Agy) {
        let pool = |name: &str, week: Option<f64>| PoolUse {
            name: name.into(),
            session: own.session,
            week,
            week_resets_at: own.week_resets_at,
            session_resets_at: own.session_resets_at,
        };
        own.pools = vec![
            pool("Gemini Models", own.week),
            pool("Claude and GPT models", Some(95.0)),
            pool("Gemini 4 Argon", Some(90.0)),
        ];
        own.week = Some(95.0);
    }
}

fn five_hours_are_nearly_over(tool: Tool, rows: &mut Logins) {
    for (_, own) in rows.iter_mut().filter(|(of, _)| *of == tool) {
        own.session = Some(90.0);
        own.session_resets_at = Some(NOW + 600.0);
    }
}

fn the_others_list_no_login(tool: Tool, rows: &mut Logins) {
    rows.retain(|(of, _)| *of == tool || target::of(*of).claims_account());
}

const SHAPES: [(&str, Shape); 4] = [
    ("as they are", as_they_are),
    ("another pool is full", another_pool_is_full),
    ("five hours are nearly over", five_hours_are_nearly_over),
    ("the others list no login", the_others_list_no_login),
];

struct InUse(Logins);

impl QuotaSwitch for InUse {
    fn current(&self, tool: Tool, _: Instant) -> Option<AccountQuota> {
        let mut own = self.0.iter().filter(|(of, _)| *of == tool);
        let (_, account) = own.find(|(_, account)| account.active)?;
        Some(AccountQuota {
            account: account.id.clone(),
            hits: account.hits.clone(),
        })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Ignored
    }
}

fn logins(tool: Tool, in_use: f64, more: &[f64], elsewhere: f64) -> Logins {
    let mut rows: Logins = Vec::new();
    for of in TOOLS {
        let week = if of == tool { in_use } else { elsewhere };
        let id = match of {
            Tool::Claude => "main",
            _ => of.raw(),
        };
        let mut first = account(id, week, 1.5);
        first.active = true;
        rows.push((of, first));
    }
    for (at, week) in more.iter().enumerate() {
        let id = ["second", "third"][at];
        rows.push((tool, account(id, *week, 4.0 + at as f64)));
    }
    rows
}

fn rig_of(rows: &Logins, chat: Option<Tool>) -> Rig {
    let mut rig = rig(rows.clone());
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set("costPicks", json!(PICKS)).unwrap();
    let on = json!(["main", "second", "third"]);
    store.set("delegateClaudeAccounts", on).unwrap();
    rig.deps.quota_switch = Some(Arc::new(InUse(rows.clone())));
    rig.deps.caller_tool = chat;
    rig.agy.refuse_with("gone");
    for (tool, provider) in [(Tool::Codex, "codex"), (Tool::Agy, "antigravity")] {
        if rows.iter().all(|(of, _)| *of != tool) {
            put(&rig, provider, &nearly_used(tool));
        }
    }
    rig
}

fn nearly_used(tool: Tool) -> quota::Quota {
    let week = quota::Window {
        label: "Week".into(),
        percent: 80.0,
        resets_at: Some(NOW + 3.0 * DAY),
        projected: false,
    };
    let model = target::spends(tool, "");
    quota::Quota {
        fetched: NOW,
        signed_in: true,
        reached: None,
        pools: vec![quota::Pool {
            name: quota::pool_name(tool, model).unwrap().into(),
            windows: vec![week],
        }],
    }
}

fn claimed(rig: &Rig, rows: &Logins, parsed: &options::Parsed) -> bool {
    let of = |tool: Tool| -> Vec<PoolAccount> {
        let own = rows.iter().filter(|(of, _)| *of == tool);
        own.map(|(_, account)| account.clone()).collect()
    };
    let claim = Claim {
        catalog_file: rig.deps.catalog_file.as_deref().unwrap(),
        role: parsed.role.as_deref(),
        write: parsed.options.write,
        urgent: parsed.urgent,
        waiting_since: parsed.waiting_since,
        chat: rig.deps.caller_tool,
        others: [Tool::Codex, Tool::Agy].map(|tool| (tool, of(tool))).into(),
    };
    let asker = Asker {
        caller: None,
        model: parsed.options.model.as_deref().unwrap_or_default(),
        caps: Caps::OWN,
    };
    let tool = parsed.options.tool;
    claim.rank(tool, &of(tool), asker, NOW).best.is_some()
}

fn refused(rig: &Rig, rows: &Logins, line: &str, role: &str) -> Option<String> {
    let write = ["code", "fix"].contains(&role).then_some("--write");
    let fixed = ["--no-checks", "--timeout", "30", "--json", "--", "do it"];
    let words = line.split_whitespace().chain(write).chain(fixed);
    let args: Vec<String> = words.map(String::from).collect();
    let parsed = options::parse(&args, &rig.folder, Some(&rig.root)).unwrap();
    if target::of(parsed.options.tool).claims_account() {
        return (!claimed(rig, rows, &parsed)).then(|| "no account".to_string());
    }
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run(&args, &ctx, rig.deps.clone(), &mut out, &mut err);
    let out: Value = serde_json::from_slice(&out).unwrap();
    (out["code"] == NO_ROOM).then(|| out["error"].to_string())
}

fn lines_of(rig: &Rig, args: &[&str]) -> Vec<String> {
    let (_, said) = text(rig, args);
    let is_line = |line: &&str| line.split(' ').next().and_then(Tool::from_name).is_some();
    said.lines().filter(is_line).map(String::from).collect()
}

fn asks() -> [Vec<String>; 3] {
    let old = NOW - 5.0 * 3_600.0;
    [
        Vec::new(),
        vec!["--urgent".to_string()],
        vec!["--waiting-since".to_string(), format!("{old:.0}")],
    ]
}

fn named_lets_it_start(tool: Tool, seen: usize) {
    let mut wrong: Vec<String> = Vec::new();
    let mut named = BTreeSet::new();
    let states = [
        (60.0, &[][..], 95.0, None),
        (72.0, &[40.0, 40.0], 95.0, None),
        (72.0, &[], 40.0, Some(tool)),
        (20.0, &[], 95.0, None),
        (83.0, &[95.0], 95.0, None),
        (83.0, &[95.0, 95.0], 95.0, Some(tool)),
    ];
    let plain = states.iter().map(|state| (&SHAPES[0], state));
    let changed = SHAPES[1..].iter();
    let changed = changed.flat_map(|shape| states[..3].iter().map(move |state| (shape, state)));
    for ((shape, change), &(in_use, more, elsewhere, chat)) in plain.chain(changed) {
        let mut rows = logins(tool, in_use, more, elsewhere);
        change(tool, &mut rows);
        let rig = rig_of(&rows, chat);
        for (role, ask) in ROLES.iter().flat_map(|role| asks().map(|ask| (role, ask))) {
            let mut args = vec!["--for", role];
            args.extend(ask.iter().map(String::as_str));
            for line in lines_of(&rig, &args) {
                if line.starts_with(tool.raw()) {
                    named.insert((*shape, *role));
                }
                if let Some(why) = refused(&rig, &rows, &line, role) {
                    wrong.push(format!("{shape}: {in_use} {more:?} {ask:?}: {line}: {why}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(named.len(), seen, "{named:?}");
}

#[test]
fn a_codex_login_that_is_named_for_a_job_lets_it_start() {
    named_lets_it_start(Tool::Codex, 15);
}

#[test]
fn an_antigravity_login_that_is_named_for_a_job_lets_it_start() {
    named_lets_it_start(Tool::Agy, 16);
}

#[test]
fn a_claude_account_that_is_named_for_a_job_lets_it_start() {
    named_lets_it_start(Tool::Claude, 11);
}

#[test]
fn a_tool_that_is_not_installed_is_no_reviewer_at_a_start_either() {
    let mut rows = logins(Tool::Codex, 60.0, &[], 95.0);
    the_others_list_no_login(Tool::Codex, &mut rows);
    let mut rig = rig_of(&rows, None);
    let named = lines_of(&rig, &["--for", "code"]);
    assert_eq!(named, ["codex --model gpt-6-sol --effort high"]);
    assert_eq!(refused(&rig, &rows, &named[0], "code"), None);
    rig.deps.agy_binary = None;
    assert!(lines_of(&rig, &["--for", "code"]).is_empty());
    assert!(refused(&rig, &rows, &named[0], "code").is_some());
}

#[test]
fn a_tool_whose_models_are_still_listed_is_a_reviewer_at_a_start_too() {
    let mut rows = logins(Tool::Agy, 60.0, &[], 95.0);
    the_others_list_no_login(Tool::Agy, &mut rows);
    let mut rig = rig_of(&rows, None);
    rig.deps.codex_binary = None;
    let named = lines_of(&rig, &["--for", "code"]);
    assert_eq!(named, ["agy --model gemini-4-hydrogen --effort high"]);
    assert_eq!(refused(&rig, &rows, &named[0], "code"), None);
}

#[test]
fn a_start_finds_the_login_that_was_named_after_an_old_limit() {
    let mut rows = logins(Tool::Codex, 72.0, &[40.0], 95.0);
    rows[0].1.hits = vec![ModelQuota {
        model: None,
        out: quota::Out {
            pool: "Codex".into(),
            what: "limit reached".into(),
            resets_at: None,
        },
        expires_at: NOW + 1_800.0,
        recorded_at: Some(NOW - 600.0),
    }];
    let rig = rig_of(&rows, None);
    let named = lines_of(&rig, &["--for", "code"]);
    assert_eq!(named, ["codex --model gpt-6-sol --effort high"]);
    assert_eq!(refused(&rig, &rows, &named[0], "code"), None);
}

#[test]
fn a_fix_is_as_large_at_its_start_as_when_it_was_named() {
    let mut rows = logins(Tool::Codex, 20.0, &[], 95.0);
    rows[0].1.session = Some(65.0);
    let rig = rig_of(&rows, None);
    let file = rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    let picks = "code.codex=gpt-6-sol high; fix.codex=gpt-6-sol high";
    store.set("costPicks", json!(picks)).unwrap();
    for day in 1..7 {
        let began = NOW - f64::from(day) * DAY;
        let mut job = job(began, "gpt-6-sol", true, record::End::Ok);
        let seen = |session: f64, at: f64| PlanUse {
            account: "codex".into(),
            session: Some(session),
            read_at: Some(at),
            session_resets_at: Some(NOW + DAY),
            ..PlanUse::default()
        };
        job.tool = "codex".into();
        job.use_at_start = Some(seen(10.0, job.started));
        job.use_at_end = Some(seen(50.0, job.started + 60.0));
        record::write(&rig.root.join(record::FOLDER), &job).unwrap();
    }
    assert!(lines_of(&rig, &["--for", "code", "--urgent"]).is_empty());
    let named = lines_of(&rig, &["--for", "fix", "--urgent"]);
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(refused(&rig, &rows, &named[0], "fix"), None, "{named:?}");
}
