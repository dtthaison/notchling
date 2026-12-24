use super::claude::Announce;
use super::mode::{LimitConfig, LimitMode, ANTIGRAVITY, CODEX};
use super::provider::{ProviderLimitWatcher, Setup};
use super::report::{Bar, BarKind, Group, UsageReport};
use super::sources::{LimitWhy, ProviderAccountInfo, ProviderSource, SwitchRefusal};
use super::text::Zone;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const NOW: f64 = 1_800_000_000.0;
const RESET: f64 = NOW + 3600.0;

fn report(session: f64, week: f64, fetched: f64) -> UsageReport {
    let bar = |label: &str, kind, percent, resets_at| Bar {
        projected: false,
        label: label.into(),
        kind,
        percent,
        resets_at: Some(resets_at),
    };
    UsageReport {
        groups: vec![Group {
            name: Some("Codex".into()),
            bars: vec![
                bar("5h", BarKind::Session, session, RESET),
                bar("Week", BarKind::Week, week, RESET + 86_400.0),
            ],
        }],
        fetched,
    }
}

#[derive(Default)]
struct Fake {
    reports: Mutex<HashMap<String, UsageReport>>,
    switched: Mutex<Vec<String>>,
    fail: Mutex<bool>,
    refuse: Mutex<Option<String>>,
    broken: Mutex<Option<String>>,
    synced: Mutex<u32>,
    active: Mutex<Option<String>>,
    why: Mutex<Option<LimitWhy>>,
}

impl Fake {
    fn new(reports: &[(&str, UsageReport)]) -> Arc<Fake> {
        let fake = Fake::default();
        for (id, r) in reports {
            fake.reports
                .lock()
                .unwrap()
                .insert(id.to_string(), r.clone());
        }
        Arc::new(fake)
    }
}

impl ProviderSource for Fake {
    fn sync_usage(&self) {
        *self.synced.lock().unwrap() += 1;
    }
    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        ["me", "other", "third"]
            .iter()
            .filter(|id| **id != "third" || self.reports.lock().unwrap().contains_key("third"))
            .map(|id| ProviderAccountInfo {
                id: id.to_string(),
                email: format!("{id}@x.com"),
                needs_login: false,
                switchable: true,
            })
            .collect()
    }
    fn active_id(&self) -> Option<String> {
        Some(
            self.active
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "me".into()),
        )
    }
    fn usage_report(&self, id: &str) -> Option<UsageReport> {
        self.reports.lock().unwrap().get(id).cloned()
    }
    fn switch_to(&self, id: &str) -> Result<(), String> {
        self.switch_checked(id).map_err(|e| e.message)
    }
    fn switch_checked(&self, id: &str) -> Result<(), SwitchRefusal> {
        let busy = self.refuse.lock().unwrap().as_deref() == Some(id);
        if busy || *self.fail.lock().unwrap() || self.broken.lock().unwrap().as_deref() == Some(id)
        {
            return Err(SwitchRefusal {
                message: format!("the provider said no to {id}"),
                busy,
            });
        }
        self.switched.lock().unwrap().push(id.to_string());
        Ok(())
    }
    fn switch_for_limit(&self, id: &str, why: &LimitWhy) -> Result<(), SwitchRefusal> {
        *self.why.lock().unwrap() = Some(*why);
        self.switch_checked(id)
    }
}

struct Rig {
    fake: Arc<Fake>,
    said: Arc<Mutex<Vec<String>>>,
    config: Arc<LimitConfig>,
    watcher: ProviderLimitWatcher,
}

fn rig(fake: Arc<Fake>, setup: Setup, mode: LimitMode, idle: bool) -> Rig {
    let config = Arc::new(LimitConfig::in_memory());
    config.set_mode(&setup.provider, mode).ok();
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let announce: Announce = Arc::new(move |t: &str| sink.lock().unwrap().push(t.to_string()));
    let watcher = ProviderLimitWatcher::new(
        fake.clone(),
        setup,
        config.clone(),
        Box::new(|| 95),
        Box::new(move || idle),
        announce,
    )
    .with_zone(Zone::UTC);
    Rig {
        fake,
        said,
        config,
        watcher,
    }
}

fn codex(fake: Arc<Fake>, mode: LimitMode, idle: bool) -> Rig {
    rig(fake, Setup::codex(), mode, idle)
}

fn said(rig: &Rig) -> Vec<String> {
    rig.said.lock().unwrap().clone()
}

#[test]
fn notify_announces_each_level_once_and_never_switches() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(1.0, 1.0, NOW)),
    ]);
    let mut r = codex(fake, LimitMode::Notify, true);
    r.watcher.check(NOW);
    r.watcher.check(NOW + 3.0);
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1);
    assert!(
        said_now[0].contains("at 96% of its 5-hour limit"),
        "{}",
        said_now[0]
    );
    assert!(
        said_now[0].starts_with("Codex: me@x.com"),
        "{}",
        said_now[0]
    );
    r.fake
        .reports
        .lock()
        .unwrap()
        .insert("me".into(), report(100.0, 10.0, NOW));
    r.watcher.check(NOW + 6.0);
    let said_now = said(&r);
    assert_eq!(said_now.len(), 2);
    assert!(
        said_now[1].contains("has used its 5-hour limit"),
        "{}",
        said_now[1]
    );
    assert!(r.fake.switched.lock().unwrap().is_empty());
}

#[test]
fn off_says_nothing_and_stale_numbers_never_switch() {
    let fake = Fake::new(&[("me", report(99.0, 99.0, NOW))]);
    let mut off = codex(fake.clone(), LimitMode::Off, true);
    off.watcher.check(NOW);
    let stale = report(99.0, 99.0, NOW - 15.0 * 60.0 - 1.0);
    fake.reports.lock().unwrap().insert("me".into(), stale);
    let mut notify = codex(fake, LimitMode::Notify, true);
    notify.watcher.check(NOW);
    assert!(said(&off).is_empty());
    assert!(r_switch_none(&notify));
}

fn r_switch_none(r: &Rig) -> bool {
    r.fake.switched.lock().unwrap().is_empty()
}

#[test]
fn off_forgets_the_numbers_it_showed() {
    let fake = Fake::new(&[("me", report(40.0, 10.0, NOW))]);
    let mut r = codex(fake, LimitMode::Notify, true);
    r.watcher.check(NOW);
    assert!(!r.watcher.observed().windows.is_empty());
    r.config.set_mode(&CODEX, LimitMode::Off).unwrap();
    r.watcher.check(NOW + 3.0);
    assert!(r.watcher.observed().windows.is_empty());
}

#[test]
fn numbers_that_went_stale_are_said_once_and_never_switched_on() {
    let old = report(99.0, 99.0, NOW - 15.0 * 60.0 - 1.0);
    let fake = Fake::new(&[("me", old), ("other", report(1.0, 1.0, NOW))]);
    let mut r = rig(fake, Setup::antigravity(), LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    r.watcher.check(NOW + 60.0);
    assert!(r_switch_none(&r));
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1, "{said_now:?}");
    assert!(
        said_now[0].starts_with("Antigravity: the limits of me@x.com can't be read now"),
        "{}",
        said_now[0]
    );
    r.fake
        .reports
        .lock()
        .unwrap()
        .insert("me".into(), report(10.0, 10.0, NOW + 120.0));
    r.watcher.check(NOW + 120.0);
    assert_eq!(said(&r).len(), 1);
    r.fake.reports.lock().unwrap().insert(
        "me".into(),
        report(10.0, 10.0, NOW + 120.0 - 15.0 * 60.0 - 1.0),
    );
    r.watcher.check(NOW + 130.0 + 15.0 * 60.0);
    assert_eq!(
        said(&r).len(),
        2,
        "a new stretch of old numbers is said again"
    );
}

#[test]
fn old_numbers_are_said_again_for_another_account_and_after_the_numbers_vanish() {
    let old = NOW - 15.0 * 60.0 - 1.0;
    let fake = Fake::new(&[
        ("me", report(99.0, 99.0, old)),
        ("other", report(99.0, 99.0, old)),
    ]);
    let mut r = rig(fake, Setup::antigravity(), LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    r.watcher.check(NOW + 1.0);
    assert_eq!(said(&r).len(), 1);
    *r.fake.active.lock().unwrap() = Some("other".into());
    r.watcher.check(NOW + 2.0);
    let said_now = said(&r);
    assert_eq!(said_now.len(), 2);
    assert!(said_now[1].contains("other@x.com"));
    r.watcher.check(NOW + 3.0);
    assert_eq!(said(&r).len(), 2);
    r.fake.reports.lock().unwrap().remove("other");
    r.watcher.check(NOW + 4.0);
    r.fake
        .reports
        .lock()
        .unwrap()
        .insert("other".into(), report(99.0, 99.0, old));
    r.watcher.check(NOW + 5.0);
    assert_eq!(said(&r).len(), 3);
    assert!(r_switch_none(&r));
}

#[test]
fn codex_is_not_told_about_old_numbers() {
    let fake = Fake::new(&[("me", report(99.0, 99.0, NOW - 15.0 * 60.0 - 1.0))]);
    let mut r = rig(fake, Setup::codex(), LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert!(said(&r).is_empty() && r_switch_none(&r));
}

#[test]
fn no_numbers_at_all_say_nothing() {
    let mut r = rig(
        Fake::new(&[]),
        Setup::antigravity(),
        LimitMode::NotifyAndSwitch,
        true,
    );
    r.watcher.check(NOW);
    assert!(said(&r).is_empty() && r_switch_none(&r));
}

#[test]
fn antigravity_switches_on_a_fresh_used_up_answer_to_an_account_with_room() {
    let mut full = report(10.0, 100.0, NOW);
    full.groups[0].name = Some("Gemini Models".into());
    let mut roomy = report(5.0, 5.0, NOW);
    roomy.groups[0].name = Some("Gemini Models".into());
    let fake = Fake::new(&[("me", full), ("other", roomy)]);
    let mut r = rig(fake, Setup::antigravity(), LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert_eq!(*r.fake.switched.lock().unwrap(), ["other"]);
    assert!(said(&r)[0].starts_with("Antigravity: switched from me@x.com to other@x.com"));
}

#[test]
fn the_default_modes_are_the_swift_apps() {
    let config = LimitConfig::in_memory();
    assert_eq!(
        config.mode(&super::mode::CLAUDE),
        LimitMode::NotifyAndSwitch
    );
    assert_eq!(config.mode(&CODEX), LimitMode::Notify);
    assert_eq!(config.mode(&ANTIGRAVITY), LimitMode::Notify);
    assert_eq!(config.switch_at(), 95);
}

#[test]
fn antigravity_takes_every_mode() {
    let r = rig(
        Fake::new(&[]),
        Setup::antigravity(),
        LimitMode::NotifyAndSwitch,
        true,
    );
    r.config
        .set_mode(&ANTIGRAVITY, LimitMode::NotifyAndSwitch)
        .unwrap();
    assert_eq!(r.watcher.mode(), LimitMode::NotifyAndSwitch);
    r.config.set_mode(&ANTIGRAVITY, LimitMode::Off).unwrap();
    assert_eq!(r.watcher.mode(), LimitMode::Off);
}

#[test]
fn notify_and_switch_asks_the_provider_to_switch_when_idle() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(10.0, 10.0, NOW)),
    ]);
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert_eq!(*r.fake.switched.lock().unwrap(), ["other"]);
    let said_now = said(&r);
    assert_eq!(
        said_now.len(),
        1,
        "only the switch is said, not the climb: {said_now:?}"
    );
    assert!(
        said_now[0].starts_with("Codex: switched from me@x.com to other@x.com (10% used)"),
        "{}",
        said_now[0]
    );
    r.fake
        .reports
        .lock()
        .unwrap()
        .insert("me".into(), report(97.0, 10.0, NOW + 60.0));
    r.watcher.check(NOW + 60.0);
    assert_eq!(r.fake.switched.lock().unwrap().len(), 1);
}

#[test]
fn an_automatic_switch_names_the_window_that_was_full() {
    let fake = Fake::new(&[
        ("me", report(96.0, 99.0, NOW)),
        ("other", report(10.0, 10.0, NOW)),
    ]);
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert_eq!(
        *r.fake.why.lock().unwrap(),
        Some(LimitWhy {
            window: Some(notchling_events::kinds::choices::LimitWindow::Weekly),
            used_pct: Some(99.0),
        })
    );
}

#[test]
fn notify_and_switch_only_notifies_while_busy_and_says_so() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(10.0, 10.0, NOW)),
    ]);
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, false);
    r.watcher.check(NOW);
    r.watcher.check(NOW + 3.0);
    assert!(r.fake.switched.lock().unwrap().is_empty());
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1);
    assert!(
        said_now[0].contains("A Codex session is running"),
        "{}",
        said_now[0]
    );
}

#[test]
fn notify_and_switch_says_when_no_other_account_has_room() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(95.0, 10.0, NOW)),
    ]);
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert!(r.fake.switched.lock().unwrap().is_empty());
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1);
    assert!(
        said_now[0].contains("No other Codex account has room"),
        "{}",
        said_now[0]
    );
}

#[test]
fn a_failed_switch_is_said_and_not_remembered() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(10.0, 10.0, NOW)),
    ]);
    *fake.fail.lock().unwrap() = true;
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert!(said(&r)[0].contains("couldn't switch accounts: the provider said no"));
    *r.fake.fail.lock().unwrap() = false;
    r.watcher.check(NOW + 3.0);
    assert_eq!(
        *r.fake.switched.lock().unwrap(),
        ["other"],
        "tried again, no half hour wait"
    );
}

#[test]
fn the_view_for_limits_status_keeps_the_switch() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(10.0, 10.0, NOW)),
    ]);
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    let seen = r.watcher.observed();
    assert_eq!(seen.last_switch, Some(NOW));
    assert_eq!(seen.active_email.as_deref(), Some("me@x.com"));
    assert_eq!(seen.active_id.as_deref(), Some("me"));
    assert_eq!(seen.windows.len(), 2);
}

#[test]
fn a_delegate_hit_in_notify_mode_does_not_hold_up_the_usage_notice() {
    use crate::delegate::options::Tool;
    use crate::limits::delegate_quota::DelegateQuota;
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(1.0, 1.0, NOW)),
    ]);
    let r = codex(fake, LimitMode::Notify, true);
    let quota = Arc::new(DelegateQuota::default());
    let mut watcher = r
        .watcher
        .with_delegate_quota(Tool::Codex, quota.clone(), None);
    let hit = serde_json::from_value(serde_json::json!({
        "account": "other", "model": null, "hit": {"label": "limit", "resetsIn": 3600.0}
    }))
    .unwrap();
    quota.record(Tool::Codex, hit, NOW);
    watcher.check(NOW);
    let said = r.said.lock().unwrap().clone();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said.iter()
            .any(|s| s.contains("at 96% of its 5-hour limit")),
        "{said:?}"
    );
}

#[test]
fn a_refused_switch_falls_to_the_next_account_with_room() {
    let fake = Fake::new(&[
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(5.0, 5.0, NOW)),
        ("third", report(20.0, 20.0, NOW)),
    ]);
    let mut free = codex(fake.clone(), LimitMode::NotifyAndSwitch, true);
    free.watcher.check(NOW);
    assert_eq!(*fake.switched.lock().unwrap(), ["other"]);
    fake.switched.lock().unwrap().clear();
    *fake.refuse.lock().unwrap() = Some("other".into());
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert_eq!(*r.fake.switched.lock().unwrap(), ["third"]);
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1, "{said_now:?}");
    assert!(said_now[0].contains("to third@x.com"), "{}", said_now[0]);
}

#[test]
fn only_a_busy_target_is_passed_over_and_another_error_is_the_one_said() {
    let accounts = [
        ("me", report(96.0, 10.0, NOW)),
        ("other", report(5.0, 5.0, NOW)),
        ("third", report(20.0, 20.0, NOW)),
        ("fourth", report(30.0, 30.0, NOW)),
    ];
    let fake = Fake::new(&accounts);
    *fake.broken.lock().unwrap() = Some("other".into());
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert!(r.fake.switched.lock().unwrap().is_empty());
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1, "{said_now:?}");
    assert!(said_now[0].contains("said no to other"), "{}", said_now[0]);

    let fake = Fake::new(&accounts);
    *fake.refuse.lock().unwrap() = Some("other".into());
    *fake.broken.lock().unwrap() = Some("third".into());
    let mut r = codex(fake, LimitMode::NotifyAndSwitch, true);
    r.watcher.check(NOW);
    assert!(r.fake.switched.lock().unwrap().is_empty());
    let said_now = said(&r);
    assert_eq!(said_now.len(), 1, "{said_now:?}");
    assert!(said_now[0].contains("said no to third"), "{}", said_now[0]);
}
