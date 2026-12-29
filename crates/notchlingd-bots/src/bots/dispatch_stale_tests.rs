use super::*;
use crate::bots_ports::{NoAccount, ToolLimits};
use crate::bots_real::{file_reading_for, pool_has_hit};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::quota::{self, Pool, Quota, Window};
use notchling_engine::delegate::quota_switch::{ModelQuota, Progress};
use notchling_engine::limits::delegate_quota::Entry;
use std::sync::atomic::AtomicUsize;

struct StaleLimits {
    by_tool: Mutex<HashMap<String, Option<ToolLimits>>>,
}

impl StaleLimits {
    fn new() -> Arc<StaleLimits> {
        Arc::new(StaleLimits {
            by_tool: Mutex::new(HashMap::new()),
        })
    }

    fn set(&self, tool: &str, value: Option<ToolLimits>) {
        self.by_tool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tool.to_string(), value);
    }
}

impl LimitsGate for StaleLimits {
    fn reading(&self, tool: &str) -> Option<Reading> {
        self.by_tool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(tool)
            .copied()
            .flatten()
            .map(|t| t.reading)
    }

    fn reading_for(
        &self,
        tool: &str,
        _model: &str,
        _delegated: bool,
    ) -> Result<Option<ToolLimits>, NoAccount> {
        Ok(self
            .by_tool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(tool)
            .copied()
            .flatten())
    }
}

struct MultiToolRecipe {
    name: &'static str,
    picks: Vec<(String, String)>,
    runs: Arc<AtomicUsize>,
}

impl crate::bots_recipe::Recipe for MultiToolRecipe {
    fn name(&self) -> &str {
        self.name
    }

    fn tool(&self) -> String {
        self.picks
            .first()
            .map(|(t, _)| t.clone())
            .unwrap_or_default()
    }

    fn model(&self) -> &str {
        self.picks.first().map(|(_, m)| m.as_str()).unwrap_or("")
    }

    fn target(&self) -> (String, String) {
        self.picks.first().cloned().unwrap_or_default()
    }

    fn delegated(&self) -> bool {
        true
    }

    fn run(
        &self,
        _ctx: crate::bots_recipe::RunCtx,
        _cancel: crate::bots_recipe::CancelToken,
    ) -> RecipeOutcome {
        self.runs.fetch_add(1, Ordering::SeqCst);
        RecipeOutcome::Pass
    }
}

struct StaleRig {
    store: Arc<BotStore>,
    clock: Arc<FakeClock>,
    limits: Arc<StaleLimits>,
    switches: Arc<Switches>,
    dispatcher: Arc<Dispatcher>,
}

fn stale_rig(recipes: Recipes) -> StaleRig {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let clock = FakeClock::at(10 * HOUR);
    let limits = StaleLimits::new();
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: limits.clone(),
        recipes: Arc::new(recipes),
        notices: Arc::new(Told::default()),
        cards: Arc::new(crate::bots_ports::NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(JITTER_LOW_MS)),
        switches: switches.clone(),
        events: None,
    });
    store.upsert_instance(&instance("p")).expect("instance");
    store.upsert_grant(&grant("p")).expect("grant");
    StaleRig {
        store,
        clock,
        limits,
        switches,
        dispatcher,
    }
}

fn stale_entry(account: &str, pool: &str, model: Option<&str>, expires_at: f64) -> Entry {
    Entry {
        id: 1,
        account: account.to_string(),
        requested_model: model.map(str::to_string),
        quota: ModelQuota {
            out: quota::Out {
                pool: pool.to_string(),
                what: "quota used up".to_string(),
                resets_at: Some(expires_at),
            },
            model: model.map(str::to_string),
            expires_at,
            recorded_at: Some(100.0),
        },
        progress: Progress::Ignored,
        at: 100.0,
        label: "5h".to_string(),
        unsaid: false,
    }
}

fn stale_agy_fixture(fetched: f64) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    quota::save(
        dir.path(),
        "antigravity",
        &Quota {
            fetched,
            signed_in: true,
            reached: None,
            pools: vec![
                Pool {
                    name: "Gemini Models".into(),
                    windows: vec![Window {
                        label: "5h".into(),
                        percent: 0.0,
                        resets_at: Some(fetched + 100_000.0),
                        projected: true,
                    }],
                },
                Pool {
                    name: "Claude and GPT models".into(),
                    windows: vec![Window {
                        label: "5h".into(),
                        percent: 0.0,
                        resets_at: Some(fetched + 100_000.0),
                        projected: true,
                    }],
                },
            ],
        },
    );
    dir
}

#[test]
fn stale_reading_respects_saved_measured_windows_and_resets() {
    let fetched = 1_000.0;
    let dir = tempfile::tempdir().expect("tempdir");
    quota::save(
        dir.path(),
        "antigravity",
        &Quota {
            fetched,
            signed_in: true,
            reached: None,
            pools: vec![
                Pool {
                    name: "Gemini Models".into(),
                    windows: vec![
                        Window {
                            label: "5h".into(),
                            percent: 60.0,
                            resets_at: Some(fetched + 15_000.0),
                            projected: false,
                        },
                        Window {
                            label: "Week".into(),
                            percent: 70.0,
                            resets_at: Some(fetched + 30_000.0),
                            projected: false,
                        },
                    ],
                },
                Pool {
                    name: "Claude and GPT models".into(),
                    windows: vec![Window {
                        label: "5h".into(),
                        percent: 20.0,
                        resets_at: Some(fetched + 15_000.0),
                        projected: false,
                    }],
                },
            ],
        },
    );
    let during_5h = fetched + 12_000.0;
    let blocked_5h = file_reading_for(
        dir.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        during_5h,
    )
    .expect("reading");
    assert!(blocked_5h.stale);
    assert!(!blocked_5h.may_run_stale);

    let other_pool = file_reading_for(
        dir.path(),
        Tool::Agy,
        "claude-sonnet-4-6",
        &[],
        Some("a1"),
        during_5h,
    )
    .expect("reading");
    assert!(other_pool.may_run_stale);

    let after_5h = fetched + 15_000.0;
    let blocked_week = file_reading_for(
        dir.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        after_5h,
    )
    .expect("reading");
    assert!(!blocked_week.may_run_stale);

    let after_week = fetched + 30_000.0;
    let cleared = file_reading_for(
        dir.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        after_week,
    )
    .expect("reading");
    assert!(cleared.may_run_stale);

    let no_reset = tempfile::tempdir().expect("tempdir");
    quota::save(
        no_reset.path(),
        "antigravity",
        &Quota {
            fetched,
            signed_in: true,
            reached: None,
            pools: vec![Pool {
                name: "Gemini Models".into(),
                windows: vec![
                    Window {
                        label: "5h".into(),
                        percent: 60.0,
                        resets_at: None,
                        projected: false,
                    },
                    Window {
                        label: "Week".into(),
                        percent: 70.0,
                        resets_at: None,
                        projected: false,
                    },
                ],
            }],
        },
    );
    let held_no_reset_5h = file_reading_for(
        no_reset.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        fetched + 4.0 * 3_600.0,
    )
    .expect("reading");
    assert!(!held_no_reset_5h.may_run_stale);
    let held_no_reset_week = file_reading_for(
        no_reset.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        fetched + 6.0 * 86_400.0,
    )
    .expect("reading");
    assert!(!held_no_reset_week.may_run_stale);
    let expired_no_reset_week = file_reading_for(
        no_reset.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        fetched + 7.0 * 86_400.0,
    )
    .expect("reading");
    assert!(expired_no_reset_week.may_run_stale);
}

#[test]
fn unknown_or_empty_model_and_whole_tool_hits_block_stale_runs() {
    let fetched = 1_000.0;
    let now = fetched + quota::MAX_AGE_SECS + 100.0;
    let dir = stale_agy_fixture(fetched);

    let other_hit = [stale_entry(
        "a1",
        "Claude and GPT models",
        None,
        now + 3_600.0,
    )];
    for model in ["", "mystery-model"] {
        let got = file_reading_for(dir.path(), Tool::Agy, model, &other_hit, Some("a1"), now)
            .expect("reading");
        assert!(!got.may_run_stale, "{model}");
    }

    let whole_tool = [stale_entry("a1", Tool::Agy.title(), None, now + 3_600.0)];
    assert!(pool_has_hit(
        Tool::Agy,
        "gemini-2.5-pro",
        &whole_tool,
        Some("a1"),
        now
    ));

    let empty_model_hit = [stale_entry("a1", "Gemini Models", Some(""), now + 3_600.0)];
    assert!(pool_has_hit(
        Tool::Agy,
        "claude-sonnet-4-6",
        &empty_model_hit,
        Some("a1"),
        now
    ));

    let full_dir = tempfile::tempdir().expect("tempdir");
    quota::save(
        full_dir.path(),
        "antigravity",
        &Quota {
            fetched,
            signed_in: true,
            reached: None,
            pools: vec![Pool {
                name: "Claude and GPT models".into(),
                windows: vec![Window {
                    label: "5h".into(),
                    percent: 65.0,
                    resets_at: Some(now + 3_600.0),
                    projected: false,
                }],
            }],
        },
    );
    for model in ["", "mystery-model"] {
        let got = file_reading_for(full_dir.path(), Tool::Agy, model, &[], Some("a1"), now)
            .expect("reading");
        assert!(!got.may_run_stale, "{model}");
    }
}

#[test]
fn stale_codex_is_never_allowed_to_run_by_capability() {
    let fetched = 1_000.0;
    let now = fetched + quota::MAX_AGE_SECS + 100.0;
    let dir = tempfile::tempdir().expect("tempdir");
    quota::save(
        dir.path(),
        "codex",
        &Quota {
            fetched,
            signed_in: true,
            reached: None,
            pools: vec![],
        },
    );
    let got =
        file_reading_for(dir.path(), Tool::Codex, "gpt-5", &[], Some("c1"), now).expect("reading");
    assert!(got.stale);
    assert!(!got.may_run_stale);
    assert!(!notchling_engine::delegate::target::of(Tool::Codex).allows_stale_limits());
    assert!(!notchling_engine::delegate::target::of(Tool::Claude).allows_stale_limits());
    assert!(notchling_engine::delegate::target::of(Tool::Agy).allows_stale_limits());
}

#[test]
fn stale_hold_without_known_hit_raises_unreadable_notice_and_words_are_honest() {
    assert!(Why::Stale.plain().contains("out of date"));
    assert!(!Why::Stale.plain().contains("tries to read them again"));
    assert!(!Why::Stale.plain().contains("Accounts"));

    let store = Arc::new(BotStore::in_memory_for_tests());
    let clock = FakeClock::at(10 * HOUR);
    let limits = StaleLimits::new();
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let notices = Arc::new(Told::default());
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: limits.clone(),
        recipes: Arc::new(Recipes::new().with(Arc::new(MultiToolRecipe {
            name: "r",
            picks: vec![("codex".into(), "gpt-5".into())],
            runs: Arc::new(AtomicUsize::new(0)),
        }))),
        notices: notices.clone(),
        cards: Arc::new(crate::bots_ports::NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(JITTER_LOW_MS)),
        switches,
        events: None,
    });
    store.upsert_instance(&instance("p")).expect("instance");
    store.upsert_grant(&grant("p")).expect("grant");
    store
        .add_trigger(&hourly("t1", "r", 9 * HOUR))
        .expect("trigger");
    limits.set(
        "codex",
        Some(ToolLimits {
            reading: Reading {
                usable: false,
                five_hour: None,
                weekly: None,
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            stale: true,
            may_run_stale: false,
            known_hit: false,
        }),
    );
    let held = dispatcher.tick();
    assert_eq!(held.skipped(Why::Stale), 1);
    assert_eq!(notices.unreadable(), 1);

    limits.set(
        "codex",
        Some(ToolLimits {
            reading: Reading {
                usable: false,
                five_hour: None,
                weekly: None,
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            stale: true,
            may_run_stale: false,
            known_hit: true,
        }),
    );
    clock.set(11 * HOUR);
    let held_hit = dispatcher.tick();
    assert_eq!(held_hit.skipped(Why::Stale), 1);
    assert_eq!(notices.unreadable(), 1);
}

#[test]
fn real_limits_stale_agy_without_hit_or_with_hit_in_other_pool_may_run() {
    let fetched = 1_000.0;
    let now = fetched + quota::MAX_AGE_SECS + 100.0;
    let dir = stale_agy_fixture(fetched);

    let none = file_reading_for(
        dir.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &[],
        Some("a1"),
        now,
    )
    .expect("reading");
    assert!(none.stale);
    assert!(!none.reading.usable);
    assert!(none.may_run_stale);

    let other_pool = [stale_entry(
        "a1",
        "Claude and GPT models",
        None,
        now + 3_600.0,
    )];
    let got_other = file_reading_for(
        dir.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &other_pool,
        Some("a1"),
        now,
    )
    .expect("reading");
    assert!(got_other.stale);
    assert!(got_other.may_run_stale);

    let same_pool = [stale_entry("a1", "Gemini Models", None, now + 3_600.0)];
    let got_same = file_reading_for(
        dir.path(),
        Tool::Agy,
        "gemini-2.5-pro",
        &same_pool,
        Some("a1"),
        now,
    )
    .expect("reading");
    assert!(got_same.stale);
    assert!(!got_same.may_run_stale);

    let expired = [stale_entry("a1", "Gemini Models", None, now - 1.0)];
    assert!(!pool_has_hit(
        Tool::Agy,
        "gemini-2.5-pro",
        &expired,
        Some("a1"),
        now
    ));
}

#[test]
fn stale_with_no_hit_runs_and_clears_hold() {
    let runs = Arc::new(AtomicUsize::new(0));
    let recipe = Arc::new(MultiToolRecipe {
        name: "r",
        picks: vec![("agy".into(), "gemini-2.5-pro".into())],
        runs: runs.clone(),
    });
    let r = stale_rig(Recipes::new().with(recipe));
    r.store
        .add_trigger(&hourly("t1", "r", 9 * HOUR))
        .expect("trigger");

    r.limits.set(
        "agy",
        Some(ToolLimits {
            reading: Reading {
                usable: false,
                five_hour: None,
                weekly: None,
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            stale: true,
            may_run_stale: false,
            known_hit: true,
        }),
    );
    let held_tick = r.dispatcher.tick();
    assert_eq!(held_tick.fired, 0);
    assert_eq!(held_tick.skipped(Why::Stale), 1);

    use crate::op_group::OpGroup;
    let c = crate::setup_testkit::cards("stale-reason");
    let clock = r.clock.clone();
    let group = crate::bots_ops::BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let shown = group
        .call(
            &crate::consent_testkit::app_caller(),
            notchling_local_api::ops::BOTS_GET,
            &serde_json::json!({"bot": "reviewer", "project": "p"}),
        )
        .expect("show");
    let reason = shown["heldReason"].as_str().expect("heldReason");
    assert!(reason.contains("out of date"), "{reason}");
    assert!(!reason.contains("again"), "{reason}");

    r.limits.set(
        "agy",
        Some(ToolLimits {
            reading: Reading {
                usable: false,
                five_hour: None,
                weekly: None,
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            stale: true,
            may_run_stale: true,
            known_hit: false,
        }),
    );
    r.clock.set(11 * HOUR);
    let run_tick = r.dispatcher.tick();
    assert_eq!(run_tick.fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    let after = group
        .call(
            &crate::consent_testkit::app_caller(),
            notchling_local_api::ops::BOTS_GET,
            &serde_json::json!({"bot": "reviewer", "project": "p"}),
        )
        .expect("show");
    assert!(after.get("heldReason").is_none(), "{after}");
}

#[test]
fn fresh_numbers_over_limits_still_hold_and_missing_reading_holds() {
    let runs = Arc::new(AtomicUsize::new(0));
    let recipe = Arc::new(MultiToolRecipe {
        name: "r",
        picks: vec![("agy".into(), "gemini-2.5-pro".into())],
        runs,
    });
    let r = stale_rig(Recipes::new().with(recipe));
    r.store
        .add_trigger(&hourly("t1", "r", 9 * HOUR))
        .expect("trigger");

    r.limits.set("agy", None);
    assert_eq!(r.dispatcher.tick().skipped(Why::NoReading), 1);

    r.limits.set(
        "agy",
        Some(ToolLimits {
            reading: Reading {
                five_hour: Some(60.0),
                ..Reading::room()
            },
            stale: false,
            may_run_stale: false,
            known_hit: false,
        }),
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);

    r.limits.set(
        "agy",
        Some(ToolLimits {
            reading: Reading {
                weekly: Some(70.0),
                ..Reading::room()
            },
            stale: false,
            may_run_stale: false,
            known_hit: false,
        }),
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::Weekly), 1);
}

#[test]
fn multi_tool_recipe_checks_only_its_first_pick() {
    let runs = Arc::new(AtomicUsize::new(0));
    let recipe = Arc::new(MultiToolRecipe {
        name: "r",
        picks: vec![
            ("agy".into(), "gemini-2.5-pro".into()),
            ("claude".into(), "claude-sonnet-4-6".into()),
        ],
        runs: runs.clone(),
    });
    let r = stale_rig(Recipes::new().with(recipe));
    r.store
        .add_trigger(&hourly("t1", "r", 9 * HOUR))
        .expect("trigger");

    r.limits.set(
        "agy",
        Some(ToolLimits {
            reading: Reading {
                usable: false,
                five_hour: None,
                weekly: None,
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            stale: true,
            may_run_stale: false,
            known_hit: true,
        }),
    );
    r.limits.set(
        "claude",
        Some(ToolLimits {
            reading: Reading::room(),
            stale: false,
            may_run_stale: false,
            known_hit: false,
        }),
    );
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert_eq!(report.skipped(Why::Stale), 1);
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}
