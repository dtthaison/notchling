use serde_json::json;

use super::super::model::{Action, ActionId, Item, Kind, Outcome, OutcomeState, Source, State};
use super::NEVER_ENDS_KEY;

fn card(kind: Kind, id: &str, actions: &[ActionId]) -> Item {
    Item {
        id: id.to_string(),
        kind,
        actions: actions
            .iter()
            .map(|id| Action {
                id: *id,
                label: String::new(),
                primary: false,
            })
            .collect(),
        state: State::Open,
        ..Item::default()
    }
}

fn notice(id: &str, actions: &[ActionId]) -> Item {
    card(Kind::Notice, id, actions)
}

#[test]
fn every_kind_that_asks_for_something_needs_the_user() {
    for kind in [
        Kind::SecretApproval,
        Kind::SecretRequest,
        Kind::SettingChange,
        Kind::Consent,
        Kind::Question,
        Kind::SessionWaits,
        Kind::NodeJoin,
        Kind::LoginNeeded,
        Kind::PausedStep,
        Kind::OutboxUnsent,
        Kind::PrimaryUnreachable,
        Kind::NoPrimary,
        Kind::PrimaryBack,
    ] {
        assert!(card(kind, "x", &[]).needs_user(), "{kind:?}");
    }
}

#[test]
fn a_kind_that_only_reports_does_not_need_the_user() {
    for kind in [
        Kind::LimitNotice,
        Kind::Failover,
        Kind::VersionCheckFailed,
        Kind::VersionDrift,
    ] {
        let item = card(kind, "x", &[ActionId::Open]);
        assert!(!item.needs_user(), "{kind:?}");
    }
}

#[test]
fn a_failed_action_needs_the_user_only_with_something_to_decide() {
    assert!(card(Kind::ActionFailed, "checks-gate:s:1", &[ActionId::Stop]).needs_user());
    assert!(!card(
        Kind::ActionFailed,
        "checks-gate-slow:p:1",
        &[ActionId::Done]
    )
    .needs_user());
    assert!(!card(Kind::ActionFailed, "cluster-move-resume-s", &[]).needs_user());
}

#[test]
fn a_quiet_shell_informs_and_one_that_never_ends_needs_the_user() {
    let actions = [ActionId::Stop, ActionId::KeepWaiting];
    let quiet = card(Kind::ShellStuck, "shell-stuck:s:b:1", &actions);
    assert!(!quiet.needs_user());
    let never = Item {
        open: Some(json!({ NEVER_ENDS_KEY: true })),
        ..quiet
    };
    assert!(never.needs_user());
}

#[test]
fn a_notice_is_judged_by_what_it_is() {
    let done = [ActionId::Done];
    for id in [
        "bot-action:o/b:1",
        "bot-build:stuck:i:1",
        "bot-build:waiting-too_big:i:1",
        "bot-plan:question:i:1",
        "bot-reminder:o/b:r",
        "bot-secret-leak:b:e:c",
        "bot-setup:repo:1",
        "bots-channel-pair-o-b-1",
        "checks-upgrade-pull:abc:review:def",
        "delegate-stuck:abc",
        "delivery-train:broken:p:1",
        "delivery-train:held:p:1",
        "github-app-missing:o:1:k",
        "github-watch:signed-out:a/b:1",
        "grant-wait:j",
        "log-warning:1",
        "verify-post-notice:a/b:paused:1",
        "verify-post-notice:a/b:permission",
        "work-status-notice:a/b:credentials",
        "work-status-notice:a/b:failed:5:in-progress",
        "work-status-notice:a/b:no-app",
        "work-status-notice:a/b:token",
    ] {
        assert!(notice(id, &done).needs_user(), "{id}");
    }
    for id in [
        "bot-budget:p:1",
        "bot-build:parked-limit:i:1",
        "bot-digest:o/b:1",
        "bot-secret-ending:r",
        "bots-channel-paired-o-b-1",
        "delegate-claude:a:1",
        "delivery-train:landed:p:abc:1",
        "github-watch:capped:a/b:1",
        "invite-joined:n:1",
        "machine-update:r",
        "verify-post-notice:a/b:comments:1",
        "work-status-notice:a/b:limit:1",
        "work-status-notice:a/b:unreadable",
    ] {
        assert!(!notice(id, &done).needs_user(), "{id}");
    }
    assert!(!notice("disk-low:1", &[ActionId::Discard]).needs_user());
    assert!(!notice("github-app-extra:o:1:p", &[ActionId::Open]).needs_user());
    assert!(!notice("open-files", &[ActionId::Open]).needs_user());
    assert!(!notice("switch-off:acting:1", &[ActionId::Continue]).needs_user());
}

#[test]
fn a_notice_nobody_listed_needs_the_user_when_it_offers_a_decision() {
    assert!(notice("new:1", &[ActionId::Allow, ActionId::Deny]).needs_user());
    assert!(notice("new:2", &[ActionId::Open]).needs_user());
    assert!(!notice("new:3", &[ActionId::Done]).needs_user());
    assert!(!notice("new:4", &[]).needs_user());
}

#[test]
fn a_card_from_another_machine_is_judged_by_its_own_id() {
    let mirrored = Item {
        source: Source {
            node: Some("0123456789abcdef".to_string()),
            ..Source::default()
        },
        ..notice("0123456789abcdef/grant-wait:j", &[ActionId::Done])
    };
    assert!(mirrored.needs_user());
}

#[test]
fn anything_something_waits_on_needs_the_user() {
    let waited = Item {
        blocking: Some(true),
        ..card(Kind::LimitNotice, "limit:1", &[ActionId::Done])
    };
    assert!(waited.needs_user());
}

#[test]
fn a_closed_or_applying_card_needs_nobody() {
    let mut closed = card(Kind::Consent, "c", &[]);
    closed.state = State::Answered;
    assert!(!closed.needs_user());
    let mut applying = card(Kind::Consent, "c", &[]);
    applying.outcome = Some(Outcome {
        state: OutcomeState::Applying,
        reason: None,
        at_ms: 1,
    });
    assert!(!applying.needs_user());
}
