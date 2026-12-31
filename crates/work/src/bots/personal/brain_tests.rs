use super::brain::{narrow, pick, settled, spare, BrainPick, Choice, Hold, Move};
use super::def::{Brain, BrainTool, BrainUse};
use super::turns::BrainEvent;

fn c(tool: &str, account: &str) -> Choice {
    Choice {
        tool: tool.into(),
        account: account.into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    }
}

fn hold(tool: &str, account: &str, until: i64) -> Hold {
    Hold {
        tool: tool.into(),
        account: account.into(),
        model: None,
        until,
    }
}

#[test]
fn the_first_choice_serves_when_nothing_is_held() {
    let got = pick(&[c("claude", "work"), c("codex", "a")], &[], None, 10);
    assert_eq!(
        got,
        BrainPick::Use {
            choice: Box::new(c("claude", "work")),
            moved: Box::new(Move::Stay)
        }
    );
}

#[test]
fn a_known_hold_switches_before_the_turn_and_says_what_moved() {
    let got = pick(
        &[c("claude", "work"), c("codex", "a")],
        &[hold("claude", "work", 100)],
        None,
        10,
    );
    assert_eq!(
        got,
        BrainPick::Use {
            choice: Box::new(c("codex", "a")),
            moved: Box::new(Move::Took {
                held: c("claude", "work"),
                until: 100
            })
        }
    );
    let again = pick(
        &[c("claude", "work"), c("codex", "a")],
        &[hold("claude", "work", 100)],
        Some("codex:a"),
        20,
    );
    assert!(matches!(
        again,
        BrainPick::Use { ref moved, .. } if **moved == Move::Stay
    ));
}

#[test]
fn after_the_reset_the_run_goes_back_to_the_first_choice() {
    let got = pick(
        &[c("claude", "work"), c("codex", "a")],
        &[hold("claude", "work", 100)],
        Some("codex:a"),
        100,
    );
    assert_eq!(
        got,
        BrainPick::Use {
            choice: Box::new(c("claude", "work")),
            moved: Box::new(Move::Back)
        }
    );
}

#[test]
fn with_every_choice_held_the_bot_waits_for_the_first_reset() {
    let got = pick(
        &[c("claude", "work"), c("codex", "a")],
        &[hold("claude", "work", 300), hold("codex", "a", 200)],
        None,
        10,
    );
    assert_eq!(got, BrainPick::Wait { until: 200 });
    assert_eq!(pick(&[], &[], None, 10), BrainPick::NoBrain);
}

#[test]
fn a_hold_on_another_model_leaves_the_choice_free() {
    let mut h = hold("claude", "work", 100);
    h.model = Some("other".into());
    let got = pick(&[c("claude", "work")], &[h], None, 10);
    assert!(matches!(
        got,
        BrainPick::Use { ref moved, .. } if **moved == Move::Stay
    ));
}

fn brain(using: BrainUse, tools: &[(&str, &[&str])]) -> Brain {
    Brain {
        using,
        role: "judge".into(),
        routine_role: "read".into(),
        tools: tools
            .iter()
            .map(|(name, accounts)| BrainTool {
                name: (*name).into(),
                accounts: accounts.iter().map(|a| (*a).into()).collect(),
            })
            .collect(),
    }
}

#[test]
fn delegation_use_keeps_the_pool_and_an_override_only_narrows_it() {
    let pool = vec![c("claude", "work"), c("claude", "home"), c("codex", "a")];
    assert_eq!(narrow(&pool, &brain(BrainUse::Delegation, &[])), pool);
    let only = brain(
        BrainUse::Override,
        &[("codex", &[]), ("claude", &["home", "off-in-delegation"])],
    );
    assert_eq!(
        narrow(&pool, &only),
        vec![c("codex", "a"), c("claude", "home")]
    );
    let missing = brain(BrainUse::Override, &[("agy", &[])]);
    assert!(narrow(&pool, &missing).is_empty());
}

#[test]
fn an_account_the_owner_pins_is_claimed_by_name_where_the_pool_names_none() {
    let pool = vec![c("claude", "auto"), c("codex", "a")];
    let only = brain(BrainUse::Override, &[("claude", &["home", "work"])]);
    assert_eq!(
        narrow(&pool, &only),
        vec![c("claude", "home"), c("claude", "work")]
    );
}

#[test]
fn the_spare_pins_are_the_ones_after_the_pick_that_are_not_held() {
    let pins = [
        c("claude", "home"),
        c("claude", "work"),
        c("codex", "a"),
        c("claude", "last"),
    ];
    let holds = [hold("codex", "a", 100)];
    let after = |first: &Choice, now: i64| spare(&pins, &holds, first, now);
    assert_eq!(
        after(&pins[0], 10),
        vec![c("claude", "work"), c("claude", "last")]
    );
    assert_eq!(
        after(&pins[1], 100),
        vec![c("codex", "a"), c("claude", "last")]
    );
    assert!(after(&pins[3], 10).is_empty());
}

#[test]
fn refusals_settle_as_the_limit_that_resets_first_or_else_as_the_first_one() {
    let limit = |account: &str, reset_at: Option<i64>| {
        (c("claude", account), BrainEvent::Limit { reset_at })
    };
    let signed_out = |account: &str| {
        let reason = "signed_out".to_string();
        (c("claude", account), BrainEvent::Refused { reason })
    };
    let ends = [
        signed_out("a"),
        limit("b", None),
        limit("c", Some(9)),
        limit("d", Some(7)),
    ];
    assert_eq!(settled(&ends), Some(&ends[3]));
    assert_eq!(settled(&ends[..2]), Some(&ends[1]));
    let out = [signed_out("a"), signed_out("b")];
    assert_eq!(settled(&out), Some(&out[0]));
    assert_eq!(settled(&[]), None);
}
