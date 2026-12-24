use super::DbSwitches;
use crate::accounts_claude::ClaudeCodeProvider;
use crate::accounts_ops::AccountsOps;
use crate::accounts_ops_tests::{dir, profile, slot, ID1, ID2};
use crate::acting_ops_tests::{app, FakeRoom};
use crate::limits_sources::ClaudeLimits;
use crate::log_activity::{ActivitySink, Publish};
use crate::log_bus::{EnvMaker, Sink};
use crate::log_queue::Stamped;
use crate::op_group::OpGroup;
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::accounts::claude::{ClaudeAccounts, ClaudeEnv, LIVE_SERVICE, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::PROFILE_URL;
use notchling_engine::accounts::keychain::Keys;
use notchling_engine::activity::{DbQuery, EventsDb};
use notchling_engine::control::MoveAllPlan;
use notchling_engine::cost::account_log::AccountSwitches;
use notchling_engine::lanes::LaneStore;
use notchling_engine::limits::sources::{ClaudeSource, LimitWhy};
use notchling_engine::providers::AccountProvider;
use notchling_events::kinds::accounts::{AccountCause, AccountSwitched};
use notchling_events::kinds::choices::{DoneOrFailed, LimitWindow, Provider};
use notchling_events::spec::Outcome;
use notchling_events::{Account, Committed, Emit, Event, Hex, Ref, Salt, Unwritable};
use notchling_local_api::ops;
use serde_json::json;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const T0: i64 = 1_800_000_000_000;

struct Log {
    sink: Mutex<ActivitySink>,
    env: EnvMaker,
    tick: AtomicI64,
}

impl Emit for Log {
    fn push(&self, mut event: Event) {
        event.ts = T0 + self.tick.fetch_add(1, Ordering::SeqCst) * 1000;
        let stamped = Stamped {
            env: self.env.make(None, None),
            event,
            commit: None,
        };
        self.sink.lock().unwrap().write(&[stamped], &[None]);
    }

    fn commit(&self, event: Event) -> Result<Committed, Unwritable> {
        self.push(event);
        Ok(Committed {
            seq: 0,
            audit_n: None,
        })
    }
}

fn a_codex_switch(log: &Log, to: &str) {
    log.push(Event::new(
        &AccountSwitched {
            provider: Provider::Codex,
            from: None,
            to: Ref::<Account>::new(to),
            cause: AccountCause::User,
            window: None,
            used_pct: None,
            result: DoneOrFailed::Done,
        },
        Outcome::Ok,
        T0,
    ));
}

#[test]
fn cost_by_account_is_right_whichever_road_a_switch_takes_with_codex_rows_between() {
    let d = dir("roads");
    let db = Arc::new(Mutex::new(EventsDb::memory().unwrap()));
    let history = DbSwitches::new();
    history.set(db.clone());
    let publish: Publish = Arc::new(|_, _, _| {});
    let log = Arc::new(Log {
        sink: Mutex::new(ActivitySink::new(db.clone(), Salt([5; 32]), publish)),
        env: EnvMaker::new(
            Hex::new("abcdef0123456789").unwrap(),
            Hex::new("b00710ad").unwrap(),
            7,
            1,
        ),
        tick: AtomicI64::new(0),
    });
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let flag = SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, true);
    let keys = || Keys {
        runner: chain.clone(),
        user: "me".into(),
    };
    let store = ClaudeAccounts::new(ClaudeEnv {
        keys: keys(),
        undo_keys: keys(),
        http: http.clone(),
        now_ms: Arc::new(|| T0),
        config_file: d.0.join("home/.claude.json"),
        data_dir: d.0.join("data"),
        list_file: d.0.join("data/daemon/accounts.json"),
        lanes: LaneStore::new(&d.0.join("home"), &d.0.join("data")),
        events: log.clone(),
        history: history.clone(),
    });
    let accounts = Arc::new(AccountsOps::new(
        flag.clone(),
        Arc::new(store),
        Arc::new(FakeRoom::default()),
        Arc::new(|| Some([7u8; 64])),
    ));
    let limits = Arc::new(ClaudeLimits::new(flag, accounts.store()));
    let adapter = ClaudeCodeProvider::new(accounts.clone(), limits.clone());
    let signed_in_outside = |id: &str, email: &str, token: &str| {
        let (account, organization) = id.split_once(':').unwrap();
        std::fs::write(
            d.0.join("home/.claude.json"),
            json!({"oauthAccount": {"accountUuid": account,
                "organizationUuid": organization, "emailAddress": email}})
            .to_string(),
        )
        .unwrap();
        chain.put(
            LIVE_SERVICE,
            "me",
            &json!({"claudeAiOauth": {"accessToken": token}}).to_string(),
        );
        http.answer(PROFILE_URL, 200, &profile(id, email));
    };
    let list = || {
        accounts
            .call(&app(), ops::ACCOUNTS_LIST, &json!({"sync": true}))
            .unwrap();
    };
    chain.put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));

    signed_in_outside(ID1, "one@example.com", "test-access-1");
    list();
    a_codex_switch(&log, "acct-codex-1");
    accounts
        .call(&app(), ops::ACCOUNTS_SWITCH, &json!({"id": ID2}))
        .unwrap();
    a_codex_switch(&log, "acct-codex-2");
    adapter.switch_to(ID1).unwrap();
    a_codex_switch(&log, "acct-codex-1");
    limits
        .switch_for_limit(
            ID2,
            &LimitWhy {
                window: Some(LimitWindow::Weekly),
                used_pct: Some(93.0),
            },
        )
        .unwrap();
    a_codex_switch(&log, "acct-codex-2");
    let done = accounts.store().move_all_accounts(&MoveAllPlan {
        switch_main: Some(ID1.to_string()),
        ..Default::default()
    });
    assert_eq!(done.switched_to.as_deref(), Some(ID1));
    a_codex_switch(&log, "acct-codex-1");
    signed_in_outside(ID2, "two@example.com", "test-access-9");
    list();

    let entries = history.switches();
    let who: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(who, [ID1, ID2, ID1, ID2, ID1, ID2]);
    assert!(entries.windows(2).all(|pair| pair[0].at < pair[1].at));

    let mut rows = db
        .lock()
        .unwrap()
        .list(&DbQuery {
            kinds: vec!["account.switched".to_owned()],
            provider: Some(Provider::Claude.name().to_owned()),
            limit: 100,
            ..DbQuery::default()
        })
        .unwrap();
    rows.sort_by_key(|row| row.ts);
    let causes: Vec<String> = rows
        .iter()
        .filter_map(|row| Some(row.fields().get("cause")?.as_str()?.to_owned()))
        .collect();
    assert_eq!(
        causes,
        ["other", "user", "user", "limit_auto", "move_all", "other"]
    );
}
