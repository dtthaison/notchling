use super::super::tests::*;
use super::*;
use crate::delegate::pool::Caps;
use crate::delegate::test_support::Rig;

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
        write: true,
        urgent: false,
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
    let urgent = Claim {
        urgent: true,
        ..claim(&rig, &seats)
    };
    assert_eq!(taken(&urgent, &rows).as_deref(), Some("main"));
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
