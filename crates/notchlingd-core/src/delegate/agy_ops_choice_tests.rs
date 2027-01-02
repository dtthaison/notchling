use super::tests::FakeClaims;
use super::*;
use crate::delegate_claude_ops::claim_of;
use crate::limits_ops_tests::TempDir;
use std::sync::Mutex;

const NOW: f64 = 1_800_000_000.0;
const HOUR: f64 = 3_600.0;

fn row(id: &str, session: f64, jobs: u32) -> (String, PoolAccount) {
    let row = PoolAccount {
        id: id.to_string(),
        label: format!("{id}@example.com"),
        active: id == "in-use",
        session: Some(session),
        week: Some(20.0),
        jobs,
        ..PoolAccount::default()
    };
    (format!("raw-{id}"), row)
}

fn ask(rows: &[(String, PoolAccount)], args: &Value, claims: &dyn AgyClaims) -> Value {
    let root = TempDir::new("agy-choice");
    let file = root.path("catalog.json");
    let rule = (args["choice"] == "new").then(|| claim_of(args, &file, Vec::new()));
    account_by(Some(claims), rows, (args, rule.as_ref()), NOW).unwrap()
}

fn asked(rows: &[(String, PoolAccount)], args: Value) -> Value {
    ask(rows, &args, &FakeClaims::default())
}

fn is_refused(reply: &Value, since: Option<f64>) {
    assert_eq!(reply["refused"]["code"], "limit_reached", "{reply}");
    let named = reply["refused"]["waitingSince"].as_i64();
    assert_eq!(named, since.map(|since| since as i64), "{reply}");
    let message = reply["refused"]["message"].as_str().unwrap();
    let told = since.map(|since| format!("--waiting-since {since:.0}"));
    match told {
        Some(told) => assert!(message.contains(&told), "{message}"),
        None => assert!(!message.contains("--waiting-since"), "{message}"),
    }
}

#[test]
fn a_named_login_is_asked_about_by_the_new_choice_and_never_left_for_another() {
    let rows = [row("in-use", 5.0, 0), row("b", 62.0, 1), row("c", 5.0, 0)];
    for account in ["b", "raw-b", "B@example.com"] {
        let reply = asked(&rows, json!({"account": account, "choice": "new"}));
        is_refused(&reply, Some(NOW));
        let message = reply["refused"]["message"].as_str().unwrap();
        assert!(message.starts_with("b@example.com "), "{message}");
        let before = asked(&rows, json!({"account": account}));
        assert_eq!(before["id"], "raw-b", "{before}");
    }
    let free = asked(&rows, json!({"account": "c", "choice": "new"}));
    assert_eq!(free["id"], "raw-c", "{free}");
    let unknown = asked(&rows, json!({"account": "x", "choice": "new"}));
    assert_eq!(unknown["refused"]["code"], "unknown_account");
}

#[test]
fn auto_takes_the_login_the_new_choice_picks_and_counts_the_jobs_that_run() {
    let rows = [row("in-use", 90.0, 0), row("b", 62.0, 1)];
    let auto = json!({"account": "auto", "choice": "new"});
    is_refused(&asked(&rows, auto.clone()), Some(NOW));
    assert_eq!(asked(&rows, json!({"account": "auto"}))["id"], "raw-b");
    let rows = [row("in-use", 90.0, 0), row("b", 62.0, 1), row("c", 30.0, 0)];
    assert_eq!(asked(&rows, auto)["id"], "raw-c");
}

#[test]
fn an_image_on_a_named_login_is_judged_by_the_pool_it_spends() {
    let of = |gemini: f64, other: f64| {
        let pools = [("Gemini Models", gemini), ("Claude and GPT models", other)];
        let pools = pools.map(|(name, week)| pool::PoolUse {
            name: name.into(),
            session: Some(5.0),
            week: Some(week),
            ..pool::PoolUse::default()
        });
        let (raw, mut login) = row("b", 5.0, 0);
        (login.week, login.pools) = (Some(gemini.max(other)), pools.to_vec());
        asked(&[(raw, login)], json!({"account": "b", "choice": "new"}))
    };
    assert_eq!(of(20.0, 95.0)["id"], "raw-b");
    is_refused(&of(95.0, 20.0), Some(NOW));
}

#[test]
fn the_choice_hears_how_long_the_job_waited_and_if_it_is_urgent() {
    let rows = [row("in-use", 74.9, 0)];
    for account in ["auto", "in-use"] {
        let with = |key: &str, value: Value| {
            let mut args = json!({"account": account, "choice": "new", "chat": "agy"});
            args[key] = value;
            asked(&rows, args)
        };
        let since = |hours: f64| json!(NOW - hours * HOUR);
        is_refused(&with("write", json!(false)), Some(NOW));
        let early = with("waiting_since", since(4.0));
        is_refused(&early, Some(NOW - 4.0 * HOUR));
        assert_eq!(with("waiting_since", since(5.0))["active"], true);
        assert_eq!(with("urgent", json!(true))["active"], true);
    }
    let full = [row("in-use", 90.0, 0)];
    let urgent = json!({"account": "auto", "choice": "new", "urgent": true});
    is_refused(&asked(&full, urgent), None);
}

struct Refusing {
    inner: FakeClaims,
    refuse: Vec<(&'static str, RefreshError)>,
    tried: Mutex<Vec<String>>,
}

impl AgyClaims for Refusing {
    fn claim(&self, id: &str, holder: Holder) -> Result<Staged, RefreshError> {
        self.tried.lock().unwrap().push(id.to_string());
        match self.refuse.iter().find(|(own, _)| *own == id) {
            Some((_, error)) => Err(*error),
            None => self.inner.claim(id, holder),
        }
    }

    fn release(&self, id: &str, claim: &str) -> Result<Value, RefreshError> {
        self.inner.release(id, claim)
    }

    fn claimed(&self) -> Vec<String> {
        self.inner.claimed()
    }

    fn sweep(&self, now: f64) -> Vec<String> {
        self.inner.sweep(now)
    }
}

#[test]
fn auto_goes_on_to_the_next_login_when_the_first_is_refused() {
    use RefreshError::{InUse, NoAgy, SignIn};
    let rows = [row("in-use", 90.0, 0), row("b", 10.0, 0), row("c", 20.0, 0)];
    let tried = |args: Value, refuse: &[(&'static str, RefreshError)]| {
        let claims = Refusing {
            inner: FakeClaims::default(),
            refuse: refuse.to_vec(),
            tried: Mutex::default(),
        };
        let reply = ask(&rows, &args, &claims);
        let tried = claims.tried.into_inner().unwrap();
        (reply, tried)
    };
    let auto = json!({"account": "auto", "choice": "new"});
    let (reply, asked) = tried(auto.clone(), &[("raw-b", SignIn)]);
    assert_eq!(reply["id"], "raw-c", "{reply}");
    assert_eq!(asked, ["raw-b", "raw-c"]);
    let (reply, asked) = tried(auto.clone(), &[("raw-b", SignIn), ("raw-c", InUse)]);
    assert_eq!(reply["refused"]["code"], "sign_in", "{reply}");
    assert_eq!(asked.len(), 2);
    let (reply, asked) = tried(auto, &[("raw-b", NoAgy)]);
    assert_eq!(reply["refused"]["code"], "no_agy", "{reply}");
    assert_eq!(asked, ["raw-b"], "the same for every login");
    for args in [
        json!({"account": "b", "choice": "new"}),
        json!({"account": "auto"}),
    ] {
        let (reply, asked) = tried(args, &[("raw-b", SignIn)]);
        assert_eq!(reply["refused"]["code"], "sign_in", "{reply}");
        assert_eq!(asked, ["raw-b"]);
    }
}
