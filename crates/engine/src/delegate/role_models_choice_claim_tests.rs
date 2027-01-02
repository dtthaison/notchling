use super::super::tests::*;
use super::*;
use crate::accounts::ids::AccountIds;
use crate::delegate::pool::Caps;
use crate::delegate::record::{self, PlanUse};
use crate::delegate::test_support::Rig;
use crate::providers::ProviderId;

fn claude(seats: &[(Tool, PoolAccount)]) -> Vec<PoolAccount> {
    let own = seats.iter().filter(|(tool, _)| *tool == Tool::Claude);
    own.map(|(_, account)| account.clone()).collect()
}

fn claim<'a>(rig: &'a Rig, seats: &[(Tool, PoolAccount)]) -> Claim<'a> {
    let others = [Tool::Codex, Tool::Agy].map(|tool| {
        let own = seats.iter().filter(|(of, _)| *of == tool);
        (tool, own.map(|(_, account)| account.clone()).collect())
    });
    Claim {
        catalog_file: rig.deps.catalog_file.as_deref().unwrap(),
        asked: Asked::default(),
        write: true,
        chat: None,
        others: others.to_vec(),
    }
}

fn own(caps: Caps) -> Asker<'static> {
    Asker {
        caller: None,
        model: "opus",
        caps,
    }
}

fn taken(claim: &Claim<'_>, rows: &[PoolAccount]) -> Option<String> {
    let ranking = claim.rank(Tool::Claude, rows, own(Caps::OWN), NOW);
    ranking.best.map(|seat| seat.id)
}

#[test]
fn the_claim_takes_the_account_that_explain_names() {
    for (main, second) in [(50.0, 10.0), (69.0, 10.0), (20.0, 60.0), (50.0, 84.0)] {
        let mut seats = three();
        seats[0].1.week = Some(main);
        seats[1].1.week = Some(second);
        let rows = claude(&seats);
        let rig = rig(seats.clone());
        let (_, v) = ask(&rig, &["--for", "code", "--explain"]);
        let candidates = v["candidates"].as_array().unwrap();
        let named = candidates
            .iter()
            .filter(|row| row["tool"] == "claude" && row["model"] == "opus")
            .find(|row| row["state"] == "taken")
            .and_then(|row| row["account"].as_str().map(String::from));
        if let Some(named) = named {
            assert_eq!(taken(&claim(&rig, &seats), &rows), Some(named), "{v}");
        }
    }
}

#[test]
fn a_job_already_claimed_moves_the_next_claim_on() {
    let mut seats = three();
    seats[1].1.week_resets_at = Some(NOW + 0.5 * DAY);
    seats[1].1.session = Some(65.0);
    let rig = rig(seats.clone());
    let mut rows = claude(&seats);
    let claim = claim(&rig, &seats);
    assert_eq!(taken(&claim, &rows).as_deref(), Some("second"));
    rows[1].jobs = 1;
    assert_eq!(taken(&claim, &rows).as_deref(), Some("main"));
}

#[test]
fn a_claim_leaves_the_chat_its_share_unless_it_is_urgent_or_the_chat_is_elsewhere() {
    let mut seats = three();
    seats[0].1.week = Some(60.0);
    seats[0].1.week_resets_at = Some(NOW + 3.0 * DAY);
    seats[1].1.week = Some(95.0);
    let rig = rig(seats.clone());
    let rows = claude(&seats);
    let plain = claim(&rig, &seats);
    let refused = plain.rank(Tool::Claude, &rows, own(Caps::OWN), NOW);
    assert!(refused.best.is_none());
    assert_eq!(refused.next_reset, Some(NOW + 2.0 * DAY));
    let asking = |asked: Asked| Claim {
        asked,
        ..claim(&rig, &seats)
    };
    let urgent = asking(Asked {
        urgent: true,
        ..Asked::default()
    });
    assert_eq!(taken(&urgent, &rows).as_deref(), Some("main"));
    let waited = |hours: f64| {
        asking(Asked {
            waiting_since: Some(NOW - hours * 3_600.0),
            ..Asked::default()
        })
    };
    assert_eq!(taken(&waited(4.0), &rows), None);
    assert_eq!(taken(&waited(5.0), &rows).as_deref(), Some("main"));
    assert_eq!(plain.since(NOW), Some(NOW), "a refusal names it");
    assert_eq!(waited(4.0).since(NOW), Some(NOW - 4.0 * 3_600.0));
    assert_eq!(urgent.since(NOW), None);
    let elsewhere = Claim {
        chat: Some(Tool::Codex),
        ..claim(&rig, &seats)
    };
    assert_eq!(taken(&elsewhere, &rows).as_deref(), Some("main"));
}

#[test]
fn a_bots_claim_never_takes_an_account_with_unknown_use() {
    let mut seats = three();
    for (_, account) in &mut seats {
        (account.session, account.week) = (None, None);
    }
    let rig = rig(seats.clone());
    let rows = claude(&seats);
    let claim = claim(&rig, &seats);
    assert_eq!(taken(&claim, &rows).as_deref(), Some("second"));
    let bot = claim.rank(Tool::Claude, &rows, own(Caps::BOTS), NOW);
    assert!(bot.best.is_none());
}

#[test]
fn a_job_that_only_reads_is_no_review_unless_it_says_so() {
    let mut seats = three();
    seats[0].1.week = Some(60.0);
    seats[1].1.week_resets_at = Some(NOW + 3.0 * DAY);
    let rig = rig(seats.clone());
    let rows = claude(&seats);
    let of = |role: Option<&'static str>, write: bool| {
        let claim = Claim {
            asked: Asked {
                role: role.map(String::from),
                ..Asked::default()
            },
            write,
            ..claim(&rig, &seats)
        };
        taken(&claim, &rows).unwrap_or_default()
    };
    assert_eq!(of(None, false), "second");
    assert_eq!(of(Some("read"), false), "second");
    assert_eq!(of(Some("review"), false), "main");
    assert_eq!(of(Some("review"), true), "second", "a job that writes");
}

#[test]
fn a_second_job_on_the_only_account_leaves_the_chat_its_share() {
    let mut seats = three();
    seats.truncate(1);
    seats[0].1.session = Some(40.0);
    seats[0].1.week = Some(20.0);
    let rig = rig(seats.clone());
    let mut rows = claude(&seats);
    let claim = claim(&rig, &seats);
    assert_eq!(taken(&claim, &rows).as_deref(), Some("main"));
    rows[0].jobs = 1;
    assert_eq!(taken(&claim, &rows), None);
}

fn dear_jobs(rig: &Rig, account: &str) {
    let dir = rig.root.join(record::FOLDER);
    for day in 1..7 {
        let mut job = job(NOW - f64::from(day) * DAY, "opus", true, record::End::Ok);
        let seen = |session: f64, at: f64| PlanUse {
            account: account.into(),
            session: Some(session),
            read_at: Some(at),
            session_resets_at: Some(NOW + DAY),
            ..PlanUse::default()
        };
        job.tool = "claude".into();
        job.use_at_start = Some(seen(10.0, job.started));
        job.use_at_end = Some(seen(50.0, job.started + 60.0));
        record::write(&dir, &job).unwrap();
    }
}

#[test]
fn the_claim_and_explain_learn_the_same_whichever_id_the_log_holds() {
    let mut seats = three();
    seats[0].1.week = Some(20.0);
    seats[1].1.week_resets_at = Some(NOW + 0.5 * DAY);
    seats[1].1.session = Some(50.0);
    let rows = claude(&seats);
    let named = |rig: &Rig| {
        let (_, v) = ask(rig, &["--for", "code"]);
        v["picks"][0]["account"].as_str().unwrap().to_string()
    };
    let plain = rig(seats.clone());
    assert_eq!(named(&plain), "second");
    for public in [false, true] {
        let rig = rig(seats.clone());
        let ids = AccountIds::in_dir(&rig.root.join("daemon"));
        let key = ids.id(ProviderId::CLAUDE_CODE, "second").unwrap();
        dear_jobs(&rig, if public { &key } else { "second" });
        assert_eq!(named(&rig), "main", "{public}");
        assert_eq!(taken(&claim(&rig, &seats), &rows).as_deref(), Some("main"));
        let mut shown = seats.clone();
        shown[1].1.id = key;
        let rows = claude(&shown);
        let claim = claim(&rig, &shown);
        assert_eq!(taken(&claim, &rows).as_deref(), Some("main"), "{public}");
    }
}
