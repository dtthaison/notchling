use super::*;
use std::path::PathBuf;
use std::sync::Mutex;

fn row(id: &str, email: &str, active: bool, used: f64) -> (String, PoolAccount) {
    (
        format!("raw-{id}"),
        PoolAccount {
            id: id.to_string(),
            label: email.to_string(),
            active,
            reachable: active,
            session: Some(used),
            week: Some(used),
            ..PoolAccount::default()
        },
    )
}

#[derive(Default)]
pub(crate) struct FakeClaims {
    pub held: Mutex<Vec<(String, String)>>,
    pub holders: Mutex<Vec<Holder>>,
    pub swept: Mutex<Vec<f64>>,
    pub read: Mutex<Vec<(String, String)>>,
    pub refuse: Option<RefreshError>,
}

impl AgyClaims for FakeClaims {
    fn claim(&self, id: &str, holder: Holder) -> Result<Staged, RefreshError> {
        if let Some(error) = self.refuse {
            return Err(error);
        }
        self.holders.lock().unwrap().push(holder);
        let claim = format!("claim-{id}");
        self.held
            .lock()
            .unwrap()
            .push((id.to_string(), claim.clone()));
        Ok(Staged {
            program: "/fake/agy".into(),
            id: id.to_string(),
            email: format!("{id}@example.com"),
            root: PathBuf::from("/data/agy-delegate/r"),
            home: PathBuf::from("/data/agy-delegate/r/home"),
            claim,
        })
    }

    fn release(&self, id: &str, claim: &str) -> Result<Value, RefreshError> {
        let mut held = self.held.lock().unwrap();
        match held.iter().position(|(i, _)| i == id) {
            None => Err(RefreshError::NoAccount),
            Some(at) if held[at].1 != claim => Err(RefreshError::InUse),
            Some(at) => {
                held.remove(at);
                Ok(json!({"rotation_saved": false}))
            }
        }
    }

    fn reading(&self, id: &str, claim: &str) -> bool {
        self.read
            .lock()
            .unwrap()
            .push((id.to_string(), claim.to_string()));
        self.held
            .lock()
            .unwrap()
            .iter()
            .any(|(i, c)| i == id && c == claim)
    }

    fn claimed(&self) -> Vec<String> {
        self.held
            .lock()
            .unwrap()
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn sweep(&self, now: f64) -> Vec<String> {
        self.swept.lock().unwrap().push(now);
        Vec::new()
    }
}

#[test]
fn auto_takes_an_inactive_login_with_more_room() {
    let rows = vec![
        row("a", "a@example.com", true, 90.0),
        row("b", "b@example.com", false, 10.0),
    ];
    assert_eq!(
        pick(&rows, &[], Some("auto"), "gemini-3.8-flash", 0.0),
        Ok(Pick::Inactive("raw-b".to_string()))
    );
    assert_eq!(
        pick(&rows, &[], None, "gemini-3.8-flash", 0.0),
        Ok(Pick::Inactive("raw-b".to_string()))
    );
}

#[test]
fn auto_keeps_the_active_login_when_it_has_the_most_room() {
    let rows = vec![
        row("a", "a@example.com", true, 5.0),
        row("b", "b@example.com", false, 70.0),
    ];
    assert_eq!(
        pick(&rows, &[], Some("auto"), "gemini-3.8-flash", 0.0),
        Ok(Pick::Active("a@example.com".to_string()))
    );
}

#[test]
fn auto_skips_off_signed_out_and_busy_logins() {
    let mut rows = vec![
        row("a", "a@example.com", true, 90.0),
        row("b", "b@example.com", false, 1.0),
        row("c", "c@example.com", false, 2.0),
        row("d", "d@example.com", false, 3.0),
        row("e", "e@example.com", false, 50.0),
    ];
    rows[1].1.off = true;
    rows[2].1.signed_out = true;
    let busy = vec!["raw-d".to_string()];
    assert_eq!(
        pick(&rows, &busy, Some("auto"), "m", 0.0),
        Ok(Pick::Inactive("raw-e".to_string()))
    );
}

#[test]
fn a_named_busy_login_is_refused_without_falling_back() {
    let rows = vec![
        row("a", "a@example.com", true, 10.0),
        row("b", "b@example.com", false, 10.0),
        row("c", "c@example.com", false, 1.0),
    ];
    let busy = vec!["raw-b".to_string()];
    let refusal = pick(&rows, &busy, Some("b@example.com"), "m", 0.0).unwrap_err();
    assert_eq!(refusal["refused"]["code"], "busy");
    assert_eq!(refusal["refused"]["message"], words::agy_busy());
}

#[test]
fn a_named_login_is_found_by_email_and_off_or_full_ones_are_refused() {
    let mut rows = vec![
        row("a", "a@example.com", true, 100.0),
        row("b", "b@example.com", false, 100.0),
    ];
    assert_eq!(
        pick(&rows, &[], Some("B@example.com"), "m", 0.0),
        Ok(Pick::Inactive("raw-b".to_string()))
    );
    let none = pick(&rows, &[], Some("auto"), "m", 0.0).unwrap_err();
    assert_eq!(none["refused"]["code"], "limit_reached");
    let unknown = pick(&rows, &[], Some("c@example.com"), "m", 0.0).unwrap_err();
    assert_eq!(unknown["refused"]["code"], "unknown_account");
    rows[1].1.off = true;
    let off = pick(&rows, &[], Some("b@example.com"), "m", 0.0).unwrap_err();
    assert_eq!(off["refused"]["code"], "account_off");
    rows[1].1.off = false;
    rows[1].1.signed_out = true;
    let out = pick(&rows, &[], Some("b@example.com"), "m", 0.0).unwrap_err();
    assert_eq!(out["refused"]["code"], "signed_out");
}

#[test]
fn every_store_refusal_has_its_code_and_words() {
    let cases = [
        (RefreshError::Active, words::agy_active()),
        (RefreshError::InUse, words::agy_in_use()),
        (RefreshError::Busy, words::agy_busy()),
        (RefreshError::NotIsolated, words::agy_not_isolated()),
        (RefreshError::SignIn, words::agy_sign_in()),
        (RefreshError::NoAgy, words::agy_no_agy()),
        (RefreshError::WrongAccount, words::agy_not_prepared()),
        (RefreshError::Failed, words::agy_not_prepared()),
    ];
    for (error, message) in cases {
        let value = store_refusal(error);
        assert_eq!(value["refused"]["code"], error.code());
        assert_eq!(value["refused"]["message"], message);
    }
}

#[test]
fn a_claim_answers_its_home_and_token_and_only_that_token_releases_it() {
    let rows = vec![
        row("a", "a@example.com", true, 50.0),
        row("b", "b@example.com", false, 10.0),
    ];
    let claims = FakeClaims::default();
    let reply = account(Some(&claims), &rows, &json!({"account": "auto"}), 0.0).unwrap();
    assert_eq!(reply["active"], false);
    assert_eq!(reply["id"], "raw-b");
    assert_eq!(reply["home"], "/data/agy-delegate/r/home");
    assert_eq!(reply["claim"], "claim-raw-b");
    let again = account(Some(&claims), &rows, &json!({"account": "auto"}), 0.0).unwrap();
    assert_eq!(again["active"], true);
    assert_eq!(again["id"], json!(rows[0].1.id));
    let other = done(
        Some(&claims),
        &json!({"id": "raw-b", "claim": "guessed"}),
        0.0,
    )
    .unwrap_err();
    assert_eq!(other.code, ErrorCode::Forbidden);
    assert_eq!(claims.claimed(), vec!["raw-b".to_string()]);
    assert!(done(Some(&claims), &json!({"id": "raw-b"}), 0.0).is_err());
    let ok = done(
        Some(&claims),
        &json!({"id": "raw-b", "claim": "claim-raw-b"}),
        0.0,
    )
    .unwrap();
    assert_eq!(ok["ok"], true);
    let gone = done(
        Some(&claims),
        &json!({"id": "raw-b", "claim": "claim-raw-b"}),
        0.0,
    )
    .unwrap();
    assert_eq!(gone["code"], "no_account");
}

#[test]
fn a_store_refusal_comes_back_as_refused() {
    let rows = vec![
        row("a", "a@example.com", true, 90.0),
        row("b", "b@example.com", false, 10.0),
    ];
    let claims = FakeClaims {
        refuse: Some(RefreshError::NotIsolated),
        ..FakeClaims::default()
    };
    let reply = account(
        Some(&claims),
        &rows,
        &json!({"account": "b@example.com"}),
        0.0,
    )
    .unwrap();
    assert_eq!(reply["refused"]["code"], "agy_not_isolated");
    let none = account(None, &rows, &json!({"account": "auto"}), 0.0).unwrap();
    assert_eq!(none["refused"]["code"], "failed");
}

#[test]
fn a_claim_carries_the_callers_pid_and_lease_and_each_call_sweeps_dead_claims() {
    let rows = vec![
        row("a", "a@example.com", true, 90.0),
        row("b", "b@example.com", false, 10.0),
    ];
    let claims = FakeClaims::default();
    account(
        Some(&claims),
        &rows,
        &json!({"account": "auto", "pid": 4242, "lease": 600}),
        100.0,
    )
    .unwrap();
    assert_eq!(
        claims.holders.lock().unwrap().clone(),
        vec![Holder {
            pid: Some(4242),
            start: start_of(4242),
            until: Some(700.0)
        }]
    );
    done(
        Some(&claims),
        &json!({"id": "raw-b", "claim": "claim-raw-b"}),
        200.0,
    )
    .unwrap();
    assert_eq!(claims.swept.lock().unwrap().clone(), vec![100.0, 200.0]);
    assert_eq!(holder_of(&json!({}), 5.0, &|_| Some(1)), Holder::default());
}

#[test]
fn a_skipped_login_is_not_picked_again_after_its_limit() {
    let rows = vec![
        row("a", "a@example.com", true, 50.0),
        row("b", "b@example.com", false, 10.0),
        row("c", "c@example.com", false, 20.0),
    ];
    let claims = FakeClaims::default();
    let reply = account(
        Some(&claims),
        &rows,
        &json!({"account": "auto", "skip": ["raw-b"]}),
        0.0,
    )
    .unwrap();
    assert_eq!(reply["id"], "raw-c");
    let reply = account(
        Some(&claims),
        &rows,
        &json!({"account": "auto", "skip": ["b@example.com", "raw-c"]}),
        0.0,
    )
    .unwrap();
    assert_eq!(reply["active"], true);
}

#[cfg(unix)]
#[test]
fn a_process_is_alive_only_while_it_runs_with_the_same_start() {
    let me = std::process::id();
    let start = start_of(me);
    let proc_of = |pid, start| Proc {
        pid,
        start,
        group: false,
    };
    assert!(alive(&proc_of(me, start)));
    assert!(!alive(&proc_of(me, start.map(|s| s + 1))));
    assert!(!alive(&proc_of(u32::MAX, None)));
    let mut child = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg("exit 0")
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert!(!alive(&proc_of(pid, None)));
}

#[test]
fn a_reading_request_reads_the_claimed_login_and_keeps_the_claim() {
    let rows = vec![
        row("a", "a@example.com", true, 50.0),
        row("b", "b@example.com", false, 10.0),
    ];
    let claims = FakeClaims::default();
    account(Some(&claims), &rows, &json!({"account": "auto"}), 0.0).unwrap();
    let swept = claims.swept.lock().unwrap().len();
    let read = |claim: &str| {
        done(
            Some(&claims),
            &json!({"id": "raw-b", "claim": claim, "reading": true}),
            0.0,
        )
        .unwrap()
    };
    assert_eq!(read("guessed")["ok"], false);
    assert_eq!(read("claim-raw-b")["ok"], true);
    assert_eq!(claims.read.lock().unwrap().len(), 2);
    assert_eq!(claims.claimed(), vec!["raw-b".to_string()]);
    assert_eq!(claims.swept.lock().unwrap().len(), swept);
}
