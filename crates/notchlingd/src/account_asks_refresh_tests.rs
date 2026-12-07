use super::follow::GRACE_MS;
use super::rig::*;
use super::*;
use crate::refresh_words;
use notchling_local_api::topics;

fn refresh_event(r: &Rig, event: Value) {
    r.asks
        .follow()
        .saw(topics::PROVIDERS, topics::PROVIDERS_CHANGED, &event);
}

fn refreshing(tag: &str) -> (Rig, String) {
    let r = rig(tag);
    let id = r.card("refresh", json!({"account": r.agy(G2)}));
    let reply = r
        .apply(
            &id,
            json!({"state": "refreshing", "provider": "antigravity", "id": G2}),
        )
        .unwrap();
    assert_eq!(reply["state"], "refreshing");
    assert_eq!(r.state(&id), "applying");
    (r, id)
}

#[test]
fn a_refresh_card_names_the_account_by_its_mask_and_runs_providers_refresh() {
    let r = rig("card");
    let id = r.card("refresh", json!({"account": r.agy(G2)}));
    let row = r.row(&id);
    assert_eq!(row.change["action"], "refresh");
    assert_eq!(row.change["apply"]["op"], ops::PROVIDERS_REFRESH);
    assert_eq!(
        row.change["apply"]["args"],
        json!({"provider": "antigravity", "id": r.agy(G2)})
    );
    let text = serde_json::to_string(&row.change).unwrap();
    assert!(!text.contains("hal@work.com"), "{text}");
}

#[test]
fn a_refresh_of_the_account_in_use_is_refused_with_its_code() {
    let r = rig("active");
    r.book.with(|w| w.refresh = Err("active".to_string()));
    let err = r.ask("refresh", json!({"account": r.agy(G1)})).unwrap_err();
    assert_eq!(reason(&err), "active");
    assert_eq!(err.message, refresh_words::words("active"));
    assert_eq!(r.open_count(), 0);
}

#[test]
fn a_refresh_check_error_becomes_the_reason() {
    for code in ["in_use", "busy", "cooldown", "no_agy", "unsupported"] {
        let r = rig(&format!("check-{code}"));
        r.book.with(|w| w.refresh = Err(code.to_string()));
        let err = r.ask("refresh", json!({"account": r.agy(G2)})).unwrap_err();
        assert_eq!(reason(&err), code);
        assert_eq!(err.message, refresh_words::words(code));
        assert_eq!(r.open_count(), 0, "{code}");
    }
}

#[test]
fn only_an_antigravity_account_can_be_refreshed() {
    let r = rig("kind");
    for account in [r.acct(A2), r.codex(C2)] {
        let err = r.ask("refresh", json!({"account": account})).unwrap_err();
        assert_eq!(reason(&err), "bad_value");
        assert_eq!(
            err.message,
            "Only Antigravity accounts can be read without switching to them."
        );
    }
    assert_eq!(r.open_count(), 0);
}

#[test]
fn another_organizations_account_is_never_refreshed() {
    let r = rig("other-org");
    r.book.with(|w| {
        let list = &mut w.listing[2].1;
        list.iter_mut().find(|(raw, _)| raw == G2).unwrap().1 = Some(OTHER.to_string());
    });
    let err = r.ask("refresh", json!({"account": r.agy(G2)})).unwrap_err();
    assert_eq!(reason(&err), "never");
    assert_eq!(err.message, NEVER);
    assert_eq!(r.open_count(), 0);
}

#[test]
fn a_refresh_with_the_accounts_switch_off_asks_for_it() {
    let r = rig("switch-off");
    r.book.with(|w| w.accounts_on = false);
    let err = r.ask("refresh", json!({"account": r.agy(G2)})).unwrap_err();
    assert_eq!(reason(&err), "switch_off");
    assert_eq!(err.data.unwrap()["switch"], "accounts");
    assert_eq!(r.open_count(), 0);
}

#[test]
fn a_refresh_that_ends_done_settles_the_card_as_done() {
    let (r, id) = refreshing("done");
    refresh_event(
        &r,
        json!({"provider": "antigravity", "reason": "usage", "id": "email:other@work.com",
            "refresh": "done"}),
    );
    assert_eq!(r.state(&id), "applying", "another account's end");
    refresh_event(
        &r,
        json!({"provider": "codex", "reason": "usage", "id": G2, "refresh": "done"}),
    );
    assert_eq!(r.state(&id), "applying", "another tool's end");
    refresh_event(
        &r,
        json!({"provider": "antigravity", "reason": "usage", "id": G2, "refresh": "done",
            "trace": {"form": "usage"}}),
    );
    assert_eq!(r.state(&id), "applied");
    let result = r.row(&id).result.unwrap();
    assert_eq!(
        result,
        json!({"action": "refresh", "done": true, "account": r.agy(G2)})
    );
    assert!(r.asks.follow().is_empty());
    assert_eq!(r.asks.follow().holding(), 0);
}

#[test]
fn a_refresh_that_ends_failed_ends_the_card_as_an_error_with_the_words() {
    let (r, id) = refreshing("failed");
    refresh_event(
        &r,
        json!({"provider": "antigravity", "reason": "usage", "id": G2, "refresh": "failed",
            "error": "timeout"}),
    );
    assert_eq!(r.state(&id), "failed");
    let row = r.row(&id);
    let error = &row.result.as_ref().unwrap()["error"];
    assert_eq!(error["code"], "timeout");
    assert_eq!(error["message"], refresh_words::words("timeout"));
    assert!(r.asks.follow().is_empty());
}

#[test]
fn a_refresh_that_never_ends_is_withdrawn_after_its_limit() {
    let (r, id) = refreshing("silent");
    r.advance(super::follow::SLOW_FOR_MS + GRACE_MS);
    r.consent.tick();
    assert_eq!(r.state(&id), "withdrawn");
    assert!(r.asks.follow().is_empty());
}

#[test]
fn no_row_reply_or_event_holds_an_email_or_a_raw_id() {
    let (r, id) = refreshing("private");
    refresh_event(
        &r,
        json!({"provider": "antigravity", "reason": "usage", "id": G2, "refresh": "done"}),
    );
    let row = r.row(&id);
    let all = format!(
        "{} {} {}",
        serde_json::to_string(&row.change).unwrap(),
        serde_json::to_string(&row.result).unwrap(),
        serde_json::to_string(&row.facts).unwrap()
    );
    for secret in ["hal@work.com", "gil@work.com", G2, G1] {
        assert!(!all.contains(secret), "{secret} in {all}");
    }
}
