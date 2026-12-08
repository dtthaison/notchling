use super::claude::Announce;
use super::logic::{Candidate, SWITCH_GAP};
use super::mode::{LimitConfig, LimitMode};
use super::provider::{ProviderLimitWatcher, Setup};
use super::report::{Bar, BarKind, Group, UsageReport};
use super::sources::{ProviderAccountInfo, ProviderSource};
use super::text::Zone;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const NOW: f64 = 1_800_000_000.0;
const RESET: f64 = NOW + 3600.0;

fn bar(label: &str, kind: BarKind, percent: f64, resets_at: Option<f64>, projected: bool) -> Bar {
    Bar {
        label: label.into(),
        kind,
        percent,
        resets_at,
        projected,
    }
}

fn measured(percent: f64, fetched: f64) -> UsageReport {
    UsageReport {
        groups: vec![Group {
            name: Some("Gemini Models".into()),
            bars: vec![
                bar("5h", BarKind::Session, percent, Some(RESET), false),
                bar("Week", BarKind::Week, 10.0, Some(RESET + 86_400.0), false),
            ],
        }],
        fetched,
    }
}

fn projected(fetched: f64) -> UsageReport {
    UsageReport {
        groups: vec![Group {
            name: Some("Gemini Models".into()),
            bars: vec![
                bar("5h", BarKind::Session, 0.0, None, true),
                bar("Week", BarKind::Week, 0.0, None, true),
            ],
        }],
        fetched,
    }
}

struct Fake {
    ids: Vec<String>,
    reports: Mutex<HashMap<String, UsageReport>>,
    switched: Mutex<Vec<String>>,
    active: Mutex<String>,
}

impl Fake {
    fn new(ids: &[&str], active: &str, reports: &[(&str, UsageReport)]) -> Arc<Fake> {
        Arc::new(Fake {
            ids: ids.iter().map(|s| s.to_string()).collect(),
            reports: Mutex::new(
                reports
                    .iter()
                    .map(|(id, r)| (id.to_string(), r.clone()))
                    .collect(),
            ),
            switched: Mutex::new(Vec::new()),
            active: Mutex::new(active.into()),
        })
    }

    fn set(&self, id: &str, report: UsageReport) {
        self.reports.lock().unwrap().insert(id.into(), report);
    }

    fn switched(&self) -> Vec<String> {
        self.switched.lock().unwrap().clone()
    }

    fn active(&self) -> String {
        self.active.lock().unwrap().clone()
    }
}

impl ProviderSource for Fake {
    fn sync_usage(&self) {}
    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        self.ids
            .iter()
            .map(|id| ProviderAccountInfo {
                id: id.clone(),
                email: format!("{id}@x.com"),
                needs_login: false,
                switchable: true,
            })
            .collect()
    }
    fn active_id(&self) -> Option<String> {
        Some(self.active())
    }
    fn usage_report(&self, id: &str) -> Option<UsageReport> {
        self.reports.lock().unwrap().get(id).cloned()
    }
    fn switch_to(&self, id: &str) -> Result<(), String> {
        self.switched.lock().unwrap().push(id.to_string());
        *self.active.lock().unwrap() = id.into();
        Ok(())
    }
}

struct Rig {
    fake: Arc<Fake>,
    said: Arc<Mutex<Vec<String>>>,
    watcher: ProviderLimitWatcher,
}

fn rig(fake: Arc<Fake>) -> Rig {
    let setup = Setup::antigravity();
    let config = Arc::new(LimitConfig::in_memory());
    config
        .set_mode(&setup.provider, LimitMode::NotifyAndSwitch)
        .ok();
    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let announce: Announce = Arc::new(move |t: &str| sink.lock().unwrap().push(t.to_string()));
    let watcher = ProviderLimitWatcher::new(
        fake.clone(),
        setup,
        config,
        Box::new(|| 95),
        Box::new(|| true),
        announce,
    )
    .with_zone(Zone::UTC);
    Rig {
        fake,
        said,
        watcher,
    }
}

fn said(rig: &Rig) -> Vec<String> {
    rig.said.lock().unwrap().clone()
}

const LONG_AGO: f64 = NOW - 86_400.0;

#[test]
fn a_candidate_with_only_projected_windows_is_not_stale() {
    let one = |report: &UsageReport| Candidate::from_report("a", Some(report), None, false);
    let estimate = one(&projected(LONG_AGO));
    assert!(estimate.projected);
    assert!(estimate.refusal(NOW, 95.0, &HashMap::new()).is_none());
    let old = one(&measured(10.0, LONG_AGO));
    assert!(!old.projected);
    assert!(old.refusal(NOW, 95.0, &HashMap::new()).is_some());
    let mixed = UsageReport {
        groups: vec![Group {
            name: None,
            bars: vec![
                bar("5h", BarKind::Session, 0.0, None, true),
                bar("Week", BarKind::Week, 10.0, Some(RESET), false),
            ],
        }],
        fetched: LONG_AGO,
    };
    let mixed = one(&mixed);
    assert!(!mixed.projected);
    assert!(mixed.refusal(NOW, 95.0, &HashMap::new()).is_some());
}

#[test]
fn an_account_with_no_reading_is_never_a_projected_candidate() {
    let none = Candidate::from_report("a", None, None, false);
    assert!(!none.projected);
    assert!(none.refusal(NOW, 95.0, &HashMap::new()).is_some());
}

#[test]
fn the_switch_goes_to_an_account_whose_only_evidence_is_a_projection() {
    let fake = Fake::new(
        &["x", "a"],
        "x",
        &[("x", measured(97.0, NOW)), ("a", projected(LONG_AGO))],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert_eq!(r.fake.switched(), ["a"]);
    let text = said(&r).join("\n");
    assert!(text.contains("switched from x@x.com to a@x.com (0% used, estimated)"));
}

#[test]
fn an_old_measured_reading_is_still_refused() {
    let fake = Fake::new(
        &["x", "a"],
        "x",
        &[("x", measured(97.0, NOW)), ("a", measured(10.0, LONG_AGO))],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert!(r.fake.switched().is_empty());
    assert!(said(&r).join("\n").contains("No other"));
}

#[test]
fn a_measured_candidate_beats_a_projected_one() {
    let fake = Fake::new(
        &["x", "a", "b"],
        "x",
        &[
            ("x", measured(97.0, NOW)),
            ("a", projected(LONG_AGO)),
            ("b", measured(30.0, NOW)),
        ],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert_eq!(r.fake.switched(), ["b"]);
}

#[test]
fn an_active_account_on_a_projection_alone_never_switches() {
    let fake = Fake::new(
        &["x", "a"],
        "x",
        &[("x", projected(LONG_AGO)), ("a", measured(5.0, NOW))],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert!(r.fake.switched().is_empty());
}

fn out(fetched: f64) -> UsageReport {
    measured(100.0, fetched)
}

#[test]
fn a_projected_account_that_reads_as_out_switches_again_within_the_gap() {
    let fake = Fake::new(
        &["x", "a", "b"],
        "x",
        &[
            ("x", measured(97.0, NOW)),
            ("a", projected(LONG_AGO)),
            ("b", projected(LONG_AGO)),
        ],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert_eq!(r.fake.switched(), ["a"]);
    r.fake.set("a", out(NOW + 10.0));
    r.watcher.check(NOW + 10.0);
    assert_eq!(r.fake.switched(), ["a", "b"]);
}

#[test]
fn a_projected_account_with_room_after_the_live_read_keeps_the_gap() {
    let fake = Fake::new(
        &["x", "a", "b"],
        "x",
        &[
            ("x", measured(97.0, NOW)),
            ("a", projected(LONG_AGO)),
            ("b", projected(LONG_AGO)),
        ],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    r.fake.set("a", measured(20.0, NOW + 10.0));
    r.watcher.check(NOW + 10.0);
    r.fake.set("a", out(NOW + 20.0));
    r.watcher.check(NOW + 20.0);
    assert_eq!(r.fake.switched(), ["a"]);
}

#[test]
fn a_measured_switch_gets_no_second_chance_inside_the_gap() {
    let fake = Fake::new(
        &["x", "a", "b"],
        "x",
        &[
            ("x", measured(97.0, NOW)),
            ("a", measured(10.0, NOW)),
            ("b", measured(10.0, NOW)),
        ],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert_eq!(r.fake.switched(), ["a"]);
    r.fake.set("a", out(NOW + 10.0));
    r.fake.set("b", measured(10.0, NOW + 10.0));
    r.watcher.check(NOW + 10.0);
    assert_eq!(r.fake.switched(), ["a"]);
}

#[test]
fn at_most_two_extra_switches_in_thirty_minutes() {
    let fake = Fake::new(
        &["x", "a", "b", "c", "d", "e"],
        "x",
        &[
            ("x", measured(97.0, NOW)),
            ("a", projected(LONG_AGO)),
            ("b", projected(LONG_AGO)),
            ("c", projected(LONG_AGO)),
            ("d", projected(LONG_AGO)),
            ("e", projected(LONG_AGO)),
        ],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    assert_eq!(r.fake.switched(), ["a"]);
    r.fake.set("a", out(NOW + 10.0));
    r.watcher.check(NOW + 10.0);
    r.fake.set("b", out(NOW + 20.0));
    r.watcher.check(NOW + 20.0);
    assert_eq!(r.fake.switched(), ["a", "b", "c"]);
    r.fake.set("c", out(NOW + 30.0));
    r.watcher.check(NOW + 30.0);
    r.watcher.check(NOW + 60.0);
    assert_eq!(r.fake.switched(), ["a", "b", "c"]);
    assert_eq!(r.fake.active(), "c");
    r.fake.set("c", out(NOW + SWITCH_GAP + 100.0));
    r.watcher.check(NOW + SWITCH_GAP + 100.0);
    assert_eq!(r.fake.switched(), ["a", "b", "c", "d"]);
}

#[test]
fn a_switch_never_goes_back_to_an_account_measured_out_in_this_stretch() {
    let fake = Fake::new(
        &["x", "a", "b"],
        "x",
        &[
            ("x", measured(97.0, NOW)),
            ("a", projected(LONG_AGO)),
            ("b", projected(LONG_AGO)),
        ],
    );
    let mut r = rig(fake);
    r.watcher.check(NOW);
    r.fake.set("a", out(NOW + 10.0));
    r.watcher.check(NOW + 10.0);
    assert_eq!(r.fake.switched(), ["a", "b"]);
    r.fake.set("x", measured(10.0, NOW + 15.0));
    r.fake.set("a", measured(10.0, NOW + 15.0));
    r.fake.set("b", out(NOW + 20.0));
    r.watcher.check(NOW + 20.0);
    r.watcher.check(NOW + 40.0);
    assert_eq!(r.fake.switched(), ["a", "b"]);
    assert_eq!(r.fake.active(), "b");
    assert!(said(&r).join("\n").contains("No other"));
}
