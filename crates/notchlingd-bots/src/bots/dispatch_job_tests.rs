use super::*;
use crate::bots_dispatch::TickReport;
use crate::bots_job_limits::job_reading_of;
use crate::bots_ports::NoAccount;
use crate::bots_recipe::{CancelToken, Recipe, RunCtx};
use notchling_engine::delegate::pool::PoolAccount;

struct Job {
    name: &'static str,
    delegated: bool,
}

impl Recipe for Job {
    fn name(&self) -> &str {
        self.name
    }

    fn delegated(&self) -> bool {
        self.delegated
    }

    fn run(&self, _ctx: RunCtx, _cancel: CancelToken) -> RecipeOutcome {
        RecipeOutcome::Pass
    }
}

struct Pooled {
    chat: f64,
    pool: Vec<PoolAccount>,
}

impl LimitsGate for Pooled {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading {
            five_hour: Some(self.chat),
            ..Reading::room()
        })
    }

    fn job_reading(&self, _tool: &str) -> Result<Option<Reading>, NoAccount> {
        job_reading_of(&self.pool, "", 0.0).map(Some)
    }
}

fn account(id: &str, active: bool, used: f64) -> PoolAccount {
    PoolAccount {
        id: id.to_string(),
        label: id.to_string(),
        active,
        reachable: true,
        session: Some(used),
        week: Some(10.0),
        ..PoolAccount::default()
    }
}

fn tick_of(chat: f64, pool: Vec<PoolAccount>, delegated: bool) -> (TickReport, usize) {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let switches = Arc::new(Switches::off());
    let told = Arc::new(Told::default());
    let job = Job {
        name: "r",
        delegated,
    };
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: FakeClock::at(10 * HOUR),
        limits: Arc::new(Pooled { chat, pool }),
        recipes: Arc::new(Recipes::new().with(Arc::new(job))),
        notices: told.clone(),
        cards: Arc::new(OpenCards::default()),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(2 * JITTER_LOW_MS)),
        switches: switches.clone(),
        events: None,
    });
    dispatcher.listen();
    store.upsert_instance(&instance("p")).expect("instance");
    store.upsert_grant(&grant("p")).expect("grant");
    store
        .add_trigger(&one_off("t1", "p", "r", HOUR))
        .expect("trigger");
    switches.bots.set(true);
    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    (report, told.unreadable())
}

#[test]
fn a_job_starts_on_a_free_account_while_the_chat_account_is_full() {
    let pool = || vec![account("a", true, 76.0), account("b", false, 20.0)];
    let (job, _) = tick_of(76.0, pool(), true);
    assert_eq!(job.fired, 1);
    let (chat, _) = tick_of(76.0, pool(), false);
    assert_eq!(chat.fired, 0);
    assert_eq!(chat.skipped(Why::FiveHour), 1);
}

#[test]
fn with_every_account_full_neither_starts_and_the_limit_says_why() {
    let pool = || vec![account("a", true, 90.0), account("b", false, 90.0)];
    for delegated in [true, false] {
        let (report, unreadable) = tick_of(90.0, pool(), delegated);
        assert_eq!(report.fired, 0);
        assert_eq!(report.skipped(Why::FiveHour), 1);
        assert_eq!(unreadable, 0);
    }
}

#[test]
fn with_no_account_switched_on_a_job_says_so_and_raises_no_reading_notice() {
    let off = PoolAccount {
        reachable: false,
        ..account("a", true, 10.0)
    };
    let (report, unreadable) = tick_of(10.0, vec![off], true);
    assert_eq!(report.fired, 0);
    assert_eq!(report.skipped(Why::NoAccount), 1);
    assert_eq!(unreadable, 0);
}

#[test]
fn a_job_reading_is_the_one_of_the_account_a_claim_would_take() {
    let pool = [account("a", true, 10.0), account("b", false, 30.0)];
    let reading = job_reading_of(&pool, "", 0.0).expect("an account");
    assert_eq!(reading.five_hour, Some(30.0));
    let alone = job_reading_of(&pool[..1], "", 0.0).expect("an account");
    assert_eq!(alone.five_hour, Some(10.0));
}

#[test]
fn an_account_without_figures_is_not_a_usable_reading() {
    let unknown = PoolAccount {
        session: None,
        week: None,
        ..account("a", true, 0.0)
    };
    let reading = job_reading_of(&[unknown], "", 0.0).expect("an account");
    assert!(!reading.usable);
}

fn hit(account: PoolAccount) -> PoolAccount {
    use notchling_engine::delegate::quota::Out;
    use notchling_engine::delegate::quota_switch::ModelQuota;
    PoolAccount {
        hits: vec![ModelQuota {
            out: Out {
                pool: "Claude Code".to_string(),
                what: "limit".to_string(),
                resets_at: Some(500.0),
            },
            model: None,
            expires_at: 500.0,
            recorded_at: None,
        }],
        ..account
    }
}

#[test]
fn an_account_out_by_a_recorded_limit_is_not_read_by_its_low_figures() {
    assert!(matches!(
        job_reading_of(&[hit(account("a", true, 10.0))], "", 0.0),
        Err(NoAccount::Hit)
    ));
}

#[test]
fn a_full_account_without_a_hit_is_the_reason_and_not_the_hit_beside_it() {
    let spent = hit(PoolAccount {
        week: Some(100.0),
        ..account("a", true, 10.0)
    });
    let busy = account("b", false, 65.0);
    let reading = job_reading_of(&[spent, busy], "", 0.0).expect("a reading");
    assert_eq!(reading.five_hour, Some(65.0));
}

const DAY_SECS: f64 = 86_400.0;

fn resetting(id: &str, five_hour: f64, week: f64, days: f64) -> PoolAccount {
    PoolAccount {
        week: Some(week),
        week_resets_at: Some(days * DAY_SECS),
        ..account(id, false, five_hour)
    }
}

#[test]
fn a_bot_takes_a_free_account_when_the_first_to_reset_is_past_a_bot_cap() {
    let free = || resetting("c", 5.0, 5.0, 6.0);
    for past in [
        resetting("b", 10.0, 72.0, 2.0),
        resetting("b", 65.0, 20.0, 2.0),
    ] {
        let (report, _) = tick_of(90.0, vec![past, free()], true);
        assert_eq!(report.fired, 1, "{report:?}");
    }
}

#[test]
fn a_bot_runs_on_the_free_main_account_while_a_helper_is_unread() {
    let unread = || PoolAccount {
        session: None,
        week: None,
        unread: true,
        ..account("c", false, 0.0)
    };
    let (report, _) = tick_of(90.0, vec![account("a", true, 10.0), unread()], true);
    assert_eq!(report.fired, 1, "{report:?}");
    let past = resetting("b", 10.0, 72.0, 2.0);
    let (report, _) = tick_of(90.0, vec![past, unread()], true);
    assert_eq!(report.fired, 0, "{report:?}");
}

#[test]
fn with_no_room_for_a_bot_the_reading_is_the_one_of_the_next_account_with_figures() {
    let main = || account("a", true, 67.0);
    let helper = resetting("b", 44.0, 72.0, 2.0);
    let reading = job_reading_of(&[main(), helper], "", 0.0).expect("an account");
    assert_eq!(
        (reading.five_hour, reading.weekly),
        (Some(44.0), Some(72.0))
    );
    let unread = PoolAccount {
        session: None,
        week: None,
        unread: true,
        ..account("c", false, 0.0)
    };
    let reading = job_reading_of(&[main(), unread], "", 0.0).expect("an account");
    assert!(reading.usable);
    assert_eq!(reading.five_hour, Some(67.0));
}
