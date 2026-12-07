use notchling_engine::delegate::quota::{worst_window, MAX_AGE_SECS};
use notchling_engine::limits::report::{Bar, BarKind, UsageReport};
use notchling_engine::pages::clock::civil_at;
use notchling_kit::Ink;
use notchling_locale as t;

use super::markers;
use crate::accounts::limits::{Fill, Zone};
use crate::accounts::wire::Window;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Session,
    Week,
    ModelWeek,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub name: String,
    pub kind: Kind,
    pub percent: f64,
    pub resets_at: Option<f64>,
}

impl From<&Bar> for Limit {
    fn from(bar: &Bar) -> Self {
        Self {
            name: bar.label.clone(),
            kind: match bar.kind {
                BarKind::Session => Kind::Session,
                BarKind::Week => Kind::Week,
                BarKind::Other => Kind::Other,
            },
            percent: bar.percent,
            resets_at: bar.resets_at,
        }
    }
}

pub struct Pool {
    pub name: Option<String>,
    pub limits: Vec<Limit>,
}

impl Pool {
    pub fn unnamed(limits: Vec<Limit>) -> Self {
        Self { name: None, limits }
    }
}

pub fn claude_limits(windows: &[Window]) -> Vec<Limit> {
    windows
        .iter()
        .map(|w| {
            let lower = w.name.to_ascii_lowercase();
            let kind = if lower.starts_with("5-hour") || lower == "5h" || lower == "session" {
                Kind::Session
            } else if lower.starts_with("week") {
                Kind::Week
            } else {
                Kind::Other
            };
            Limit {
                name: w.name.clone(),
                kind,
                percent: w.percent,
                resets_at: w.resets_at,
            }
        })
        .collect()
}

pub fn codex_limits(report: &UsageReport) -> Vec<Limit> {
    report
        .groups
        .iter()
        .find(|g| g.name.as_deref() == Some(markers::CODEX_GROUP))
        .or_else(|| report.groups.first())
        .map(|g| g.bars.iter().map(Limit::from).collect())
        .unwrap_or_default()
}

pub fn antigravity_limits(report: &UsageReport, model: Option<&str>) -> Vec<Pool> {
    let model = model.unwrap_or("").to_ascii_lowercase();
    let starts = report
        .groups
        .iter()
        .enumerate()
        .filter_map(|(i, g)| {
            let name = g.name.as_deref()?.to_ascii_lowercase();
            (!name.is_empty() && model.starts_with(&name)).then_some((i, name.len()))
        })
        .max_by_key(|(_, len)| *len)
        .map(|(i, _)| i);
    let names = || {
        report.groups.iter().position(|g| {
            g.name.as_deref().is_some_and(|n| {
                n.split('/')
                    .map(|part| part.trim().to_ascii_lowercase())
                    .any(|part| !part.is_empty() && model.contains(&part))
            })
        })
    };
    let first = starts.or_else(names).unwrap_or(0);
    let mut order: Vec<usize> = (0..report.groups.len()).collect();
    if first < order.len() {
        order.remove(first);
        order.insert(0, first);
    }
    order
        .into_iter()
        .map(|i| {
            let group = &report.groups[i];
            Pool {
                name: group.name.clone(),
                limits: group.bars.iter().map(Limit::from).collect(),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
    pub fraction: f32,
    pub fill: Fill,
    pub kind: Kind,
    pub stale: bool,
}

fn stale_age(fetched: Option<f64>, now: f64) -> Option<f64> {
    fetched.map(|at| now - at).filter(|age| *age > MAX_AGE_SECS)
}

pub fn arc(pools: &[Pool], fetched: Option<f64>, now: f64) -> Option<Arc> {
    let worst = worst_window(&pools.first()?.limits, |l| l.percent)?;
    let percent = clamp(worst.percent);
    Some(Arc {
        fraction: (percent / 100.0) as f32,
        fill: Fill::of(percent),
        kind: worst.kind,
        stale: stale_age(fetched, now).is_some(),
    })
}

pub fn ink(fill: Fill) -> Ink {
    match fill {
        Fill::Fine => Ink::Working,
        Fill::Warm => Ink::Needs,
        Fill::Hot => Ink::Expired,
    }
}

fn clamp(percent: f64) -> f64 {
    if percent.is_nan() {
        0.0
    } else {
        percent.clamp(0.0, 100.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub resets: Option<String>,
    pub percent_text: String,
    pub fraction: f32,
    pub fill: Fill,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub title: String,
    pub updated: Option<String>,
    pub rows: Vec<Row>,
}

fn row_label(limit: &Limit, pool: Option<&str>) -> String {
    if let Some(pool) = pool {
        let window = match limit.kind {
            Kind::Session => t::chat::limit_five_hour(),
            Kind::Week | Kind::ModelWeek => t::chat::limit_weekly_short(),
            Kind::Other => &limit.name,
        };
        return t::chat::limit_window(pool, window);
    }
    match limit.kind {
        Kind::Session => t::chat::limit_five_hour().to_owned(),
        Kind::Week => t::chat::limit_weekly().to_owned(),
        Kind::ModelWeek | Kind::Other => {
            let lower = limit.name.to_ascii_lowercase();
            if lower.contains("limit") || lower.contains("week") {
                limit.name.clone()
            } else {
                t::chat::limit_named(&limit.name)
            }
        }
    }
}

pub fn card(
    pools: &[Pool],
    plan: Option<&str>,
    fetched: Option<f64>,
    now: f64,
    zone: Zone,
) -> Option<Card> {
    let rows: Vec<_> = pools
        .iter()
        .flat_map(|pool| {
            let mut ordered: Vec<_> = pool.limits.iter().collect();
            ordered.sort_by_key(|l| l.kind);
            ordered.into_iter().map(move |l| {
                let percent = clamp(l.percent);
                Row {
                    label: row_label(l, pool.name.as_deref()),
                    resets: l.resets_at.map(|at| reset_label(at, now, zone)),
                    percent_text: format!("{}%", percent.round() as i64),
                    fraction: (percent / 100.0) as f32,
                    fill: Fill::of(percent),
                }
            })
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let title = match plan.map(str::trim).filter(|p| !p.is_empty()) {
        Some(plan) => t::chat::limits_title_plan(plan),
        None => t::chat::limits_title().to_owned(),
    };
    let updated =
        stale_age(fetched, now).map(|age| t::chat::limit_updated_hours((age / 3600.0) as i64));
    Some(Card {
        title,
        updated,
        rows,
    })
}

const WEEKDAYS: [t::Text; 7] = [
    t::units::WEEKDAY_SUN,
    t::units::WEEKDAY_MON,
    t::units::WEEKDAY_TUE,
    t::units::WEEKDAY_WED,
    t::units::WEEKDAY_THU,
    t::units::WEEKDAY_FRI,
    t::units::WEEKDAY_SAT,
];

pub fn reset_clock(resets_at: f64, zone: Zone) -> String {
    let offset = (zone.0)(resets_at);
    let c = civil_at(resets_at, offset);
    let days = (resets_at.floor() as i64 + offset).div_euclid(86_400);
    let weekday = (days + 4).rem_euclid(7) as usize;
    let (hour, suffix) = match c.hour {
        0 => (12, t::units::AM),
        1..=11 => (c.hour, t::units::AM),
        12 => (12, t::units::PM),
        h => (h - 12, t::units::PM),
    };
    t::units::reset_clock(
        WEEKDAYS[weekday].get(),
        hour,
        &format!("{:02}", c.minute),
        suffix.get(),
    )
}

pub fn reset_label(resets_at: f64, now: f64, zone: Zone) -> String {
    if resets_at <= now {
        t::chat::limit_resetting().to_owned()
    } else {
        t::chat::limit_resets(&reset_clock(resets_at, zone))
    }
}

pub fn arc_end(fraction: f32, cx: f32, cy: f32, r: f32) -> (f32, f32) {
    let angle = fraction.clamp(0.0, 1.0) * std::f32::consts::TAU;
    (cx + r * angle.sin(), cy - r * angle.cos())
}

pub const OPEN_MS: u64 = 1500;

pub const GRACE_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Open(u64),
    Close(u64),
}

#[derive(Debug, Default)]
pub struct Hover {
    ring: bool,
    card: bool,
    shown: bool,
    epoch: u64,
}

impl Hover {
    pub fn open(&self, forced: bool) -> bool {
        forced || self.shown
    }

    fn away(&self) -> bool {
        !self.ring && !self.card
    }

    pub fn ring(&mut self, inside: bool) -> Option<Wait> {
        self.ring = inside;
        self.moved()
    }

    pub fn card(&mut self, inside: bool) -> Option<Wait> {
        self.card = inside;
        self.moved()
    }

    fn moved(&mut self) -> Option<Wait> {
        self.epoch += 1;
        if !self.shown {
            return self.ring.then_some(Wait::Open(self.epoch));
        }
        self.away().then_some(Wait::Close(self.epoch))
    }

    pub fn click(&mut self) {
        self.epoch += 1;
        self.shown = !self.shown;
    }

    pub fn open_if_still(&mut self, epoch: u64) -> bool {
        let open = self.epoch == epoch && self.ring && !self.shown;
        if open {
            self.shown = true;
        }
        open
    }

    pub fn close_if_still(&mut self, epoch: u64) -> bool {
        let close = self.epoch == epoch && self.away() && self.shown;
        if close {
            self.shown = false;
        }
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::limits::report::{Bar, Group};

    const NOW: f64 = 1_800_000_000.0;

    fn limit(name: &str, kind: Kind, percent: f64, resets_at: Option<f64>) -> Limit {
        Limit {
            name: name.into(),
            kind,
            percent,
            resets_at,
        }
    }

    #[test]
    fn the_arc_shows_the_worst_window_and_hides_without_windows() {
        let pools = [Pool::unnamed(vec![
            limit("5-hour", Kind::Session, 80.0, None),
            limit("weekly", Kind::Week, 97.0, None),
        ])];
        let a = arc(&pools, None, NOW).unwrap();
        assert!((a.fraction - 0.97).abs() < 1e-6);
        assert_eq!(a.fill, Fill::Hot);
        assert_eq!(a.kind, Kind::Week);
        assert_eq!(arc(&[], None, NOW), None);
        assert_eq!(arc(&[Pool::unnamed(vec![])], None, NOW), None);
        let pools = [Pool::unnamed(vec![limit(
            "5-hour",
            Kind::Session,
            140.0,
            None,
        )])];
        let over = arc(&pools, None, NOW).unwrap();
        assert_eq!(over.fraction, 1.0);
    }

    #[test]
    fn stale_readings_fade_the_arc_and_show_the_age_in_the_card() {
        let pools = [Pool::unnamed(vec![limit("weekly", Kind::Week, 97.0, None)])];
        for fetched in [None, Some(NOW - MAX_AGE_SECS), Some(NOW)] {
            assert!(!arc(&pools, fetched, NOW).unwrap().stale);
            assert_eq!(
                card(&pools, None, fetched, NOW, Zone::UTC).unwrap().updated,
                None
            );
        }
        let fetched = Some(NOW - 4.0 * 3600.0);
        assert!(arc(&pools, fetched, NOW).unwrap().stale);
        let card = card(&pools, None, fetched, NOW, Zone::UTC).unwrap();
        assert_eq!(card.updated.as_deref(), Some("Updated 4 h ago"));
    }

    #[test]
    fn the_ink_is_blue_then_warning_then_expired_at_the_headers_thresholds() {
        assert_eq!(ink(Fill::of(69.9)), Ink::Working);
        assert_eq!(ink(Fill::of(70.0)), Ink::Needs);
        assert_eq!(ink(Fill::of(89.9)), Ink::Needs);
        assert_eq!(ink(Fill::of(90.0)), Ink::Expired);
    }

    #[test]
    fn claude_windows_are_read_by_the_headers_names() {
        let windows = vec![
            Window {
                name: "5-hour".into(),
                percent: 71.0,
                resets_at: None,
            },
            Window {
                name: "weekly".into(),
                percent: 56.0,
                resets_at: None,
            },
            Window {
                name: "Opus".into(),
                percent: 3.0,
                resets_at: None,
            },
        ];
        let kinds: Vec<_> = claude_limits(&windows).iter().map(|l| l.kind).collect();
        assert_eq!(kinds, [Kind::Session, Kind::Week, Kind::Other]);
    }

    #[test]
    fn codex_limits_come_from_its_group() {
        let report = UsageReport {
            groups: vec![Group {
                name: Some("Codex".into()),
                bars: vec![
                    Bar {
                        projected: false,
                        label: "5h".into(),
                        kind: BarKind::Session,
                        percent: 0.0,
                        resets_at: Some(NOW),
                    },
                    Bar {
                        projected: false,
                        label: "Week".into(),
                        kind: BarKind::Week,
                        percent: 48.0,
                        resets_at: None,
                    },
                ],
            }],
            fetched: NOW,
        };
        let l = codex_limits(&report);
        assert_eq!((l[0].kind, l[1].kind), (Kind::Session, Kind::Week));
        assert_eq!(l[0].resets_at, Some(NOW));
        let arc = arc(&[Pool::unnamed(l)], Some(report.fetched), NOW).unwrap();
        assert_eq!(arc.kind, Kind::Week);
        assert!((arc.fraction - 0.48).abs() < 1e-6);
    }

    #[test]
    fn the_card_orders_five_hour_weekly_then_the_rest_and_words_the_plan() {
        let pools = [Pool::unnamed(vec![
            limit("Sonnet", Kind::ModelWeek, 3.4, None),
            limit("weekly", Kind::Week, 56.0, Some(NOW + 86_400.0)),
            limit("5-hour", Kind::Session, 71.2, Some(NOW + 3_600.0)),
            limit("Design", Kind::Other, 95.0, None),
        ])];
        let c = card(&pools, Some("Team"), None, NOW, Zone::UTC).unwrap();
        assert_eq!(c.title, "Your usage limits · Team");
        let labels: Vec<_> = c.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "5-hour limit",
                "Weekly · all models",
                "Sonnet limit",
                "Design limit"
            ]
        );
        assert_eq!(c.rows[0].percent_text, "71%");
        assert_eq!(c.rows[0].resets.as_deref(), Some("Resets Fri 9:00 AM"));
        assert_eq!(c.rows[1].resets.as_deref(), Some("Resets Sat 8:00 AM"));
        assert_eq!(c.rows[2].resets, None);
        assert_eq!(c.rows[3].fill, Fill::Hot);
        assert_eq!(
            card(&pools, None, None, NOW, Zone::UTC).unwrap().title,
            "Your usage limits"
        );
        assert_eq!(card(&[], Some("Team"), None, NOW, Zone::UTC), None);
    }

    #[test]
    fn a_limit_named_for_itself_keeps_its_name() {
        let named = limit("Opus weekly", Kind::Other, 1.0, None);
        assert_eq!(row_label(&named, None), "Opus weekly");
    }

    #[test]
    fn the_reset_reads_weekday_then_a_twelve_hour_clock() {
        let midnight = 1_800_000_000.0 - 8.0 * 3600.0;
        assert_eq!(reset_clock(midnight, Zone::UTC), "Fri 12:00 AM");
        assert_eq!(
            reset_clock(midnight + 90.0 * 60.0, Zone::UTC),
            "Fri 1:30 AM"
        );
        assert_eq!(
            reset_clock(midnight + 12.0 * 3600.0, Zone::UTC),
            "Fri 12:00 PM"
        );
        assert_eq!(
            reset_clock(midnight + 23.0 * 3600.0 + 5.0 * 60.0, Zone::UTC),
            "Fri 11:05 PM"
        );
        let ahead = Zone(|_| 2 * 3600);
        assert_eq!(reset_clock(midnight + 23.0 * 3600.0, ahead), "Sat 1:00 AM");
        assert_eq!(reset_label(NOW - 1.0, NOW, Zone::UTC), "Resetting");
        assert_eq!(
            reset_label(midnight + 86_400.0, midnight, Zone::UTC),
            "Resets Sat 12:00 AM"
        );
    }

    #[test]
    fn the_arc_ends_where_the_clock_hand_would() {
        let near =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4;
        assert!(near(arc_end(0.0, 10.0, 10.0, 5.0), (10.0, 5.0)));
        assert!(near(arc_end(0.25, 10.0, 10.0, 5.0), (15.0, 10.0)));
        assert!(near(arc_end(0.5, 10.0, 10.0, 5.0), (10.0, 15.0)));
        assert!(near(arc_end(0.75, 10.0, 10.0, 5.0), (5.0, 10.0)));
    }

    fn opened() -> Hover {
        let mut h = Hover::default();
        let Some(Wait::Open(epoch)) = h.ring(true) else {
            panic!("entering the ring waits to open");
        };
        assert!(h.open_if_still(epoch));
        h
    }

    #[test]
    fn the_card_opens_only_after_the_pointer_rests_on_the_ring() {
        let mut h = Hover::default();
        let Some(Wait::Open(epoch)) = h.ring(true) else {
            panic!("entering the ring waits to open");
        };
        assert!(!h.open(false), "nothing shows during the wait");
        assert!(h.open_if_still(epoch));
        assert!(h.open(false));

        let mut h = Hover::default();
        let Some(Wait::Open(epoch)) = h.ring(true) else {
            panic!();
        };
        assert_eq!(
            h.ring(false),
            None,
            "a leave before it opens waits for nothing"
        );
        assert!(!h.open_if_still(epoch));
        assert!(!h.open(false));
        assert_eq!(OPEN_MS, 1500);
    }

    #[test]
    fn a_click_opens_the_card_at_once_and_a_second_closes_it() {
        let mut h = Hover::default();
        let Some(Wait::Open(epoch)) = h.ring(true) else {
            panic!("entering the ring waits to open");
        };
        h.click();
        assert!(h.open(false), "open without waiting");
        assert!(!h.open_if_still(epoch), "the wait no longer matters");
        assert!(h.open(false));
        h.click();
        assert!(!h.open(false), "a second click closes it");
        h.click();
        let Some(Wait::Close(epoch)) = h.ring(false) else {
            panic!("away from both waits to close");
        };
        assert!(h.close_if_still(epoch));
        assert!(!h.open(false));
    }

    #[test]
    fn the_card_waits_a_grace_before_closing_and_a_return_cancels_it() {
        let mut h = opened();
        let Some(Wait::Close(epoch)) = h.ring(false) else {
            panic!("away from both waits to close");
        };
        assert!(h.open(false), "still open during the grace");
        assert_eq!(h.card(true), None);
        assert!(!h.close_if_still(epoch), "a later move cancels the close");
        assert!(h.open(false));
        let Some(Wait::Close(epoch)) = h.card(false) else {
            panic!();
        };
        assert!(h.close_if_still(epoch));
        assert!(!h.open(false));
        assert!(h.open(true), "a render can force it open");
    }

    fn agy_report() -> UsageReport {
        let bar = |kind, percent| Bar {
            projected: false,
            label: if kind == BarKind::Week { "Week" } else { "5h" }.into(),
            kind,
            percent,
            resets_at: None,
        };
        UsageReport {
            groups: vec![
                Group {
                    name: Some("Claude/GPT".into()),
                    bars: vec![bar(BarKind::Week, 47.0), bar(BarKind::Session, 94.0)],
                },
                Group {
                    name: Some("Gemini".into()),
                    bars: vec![bar(BarKind::Session, 17.0), bar(BarKind::Week, 48.0)],
                },
                Group {
                    name: Some("Gemini 4 Argon".into()),
                    bars: vec![bar(BarKind::Week, 100.0)],
                },
            ],
            fetched: NOW,
        }
    }

    #[test]
    fn antigravity_rings_the_group_of_the_model_in_use() {
        let names = |model: Option<&str>| -> Vec<String> {
            let pools = antigravity_limits(&agy_report(), model);
            card(&pools, None, None, NOW, Zone::UTC)
                .unwrap()
                .rows
                .into_iter()
                .map(|row| row.label)
                .collect()
        };
        let argon = names(Some("Gemini 4 Argon (Medium)"));
        assert_eq!(argon[0], "Gemini 4 Argon · weekly limit");
        assert_eq!(argon.len(), 5, "every group is in the card");
        assert_eq!(
            names(Some("Gemini 3 Flash")),
            [
                "Gemini · 5-hour limit",
                "Gemini · weekly limit",
                "Claude/GPT · 5-hour limit",
                "Claude/GPT · weekly limit",
                "Gemini 4 Argon · weekly limit",
            ]
        );
        assert_eq!(
            names(Some("Claude Sonnet 4.6 (Thinking)"))[0],
            "Claude/GPT · 5-hour limit"
        );
        assert_eq!(names(None)[0], "Claude/GPT · 5-hour limit");
        let pools = antigravity_limits(&agy_report(), Some("Gemini 3 Flash"));
        let selected = arc(&pools, None, NOW).unwrap();
        assert_eq!(selected.kind, Kind::Week);
        assert!((selected.fraction - 0.48).abs() < 1e-6);
        assert_eq!(selected.fill, Fill::Fine);
        let pools = antigravity_limits(&agy_report(), Some("Gemini 4 Argon"));
        assert_eq!(arc(&pools, None, NOW).unwrap().fill, Fill::Hot);
        let mut report = agy_report();
        report.groups[1].bars.clear();
        let pools = antigravity_limits(&report, Some("Gemini 3 Flash"));
        assert_eq!(arc(&pools, None, NOW), None);
        assert!(antigravity_limits(
            &UsageReport {
                groups: vec![],
                fetched: NOW
            },
            None
        )
        .is_empty());
    }
}
