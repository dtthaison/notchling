use super::config::{Caps, Config};
use super::evidence::Facts;
use super::model::FileChange;
use super::shadow::DAY;
use super::tier::{Rules, Tier};
use super::train::gates::Reserved;
use super::train::history::{Event, Kind};
use crate::delegate::record::{Delegation, End};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    pub author_model: Option<String>,
    pub reviewer_model: Option<String>,
    pub approved: bool,
}

pub fn review_of(records: &[Delegation], branch: &str, head: &str) -> Review {
    let branch = branch.trim();
    let head = head.trim();
    if branch.is_empty() || head.is_empty() {
        return Review::default();
    }
    let found = records
        .iter()
        .filter(|r| {
            r.write
                && r.outcome == Some(End::Ok)
                && r.branch.as_deref() == Some(branch)
                && r.head.as_deref() == Some(head)
        })
        .max_by(|a, b| {
            a.ended
                .unwrap_or_default()
                .total_cmp(&b.ended.unwrap_or_default())
        });
    let Some(record) = found else {
        return Review::default();
    };
    let kept = record.review.as_ref();
    let by = kept.and_then(|k| k.by.clone());
    Review {
        author_model: record.model.clone(),
        approved: by.is_some()
            && kept
                .is_some_and(|k| k.findings.trim().is_empty() && !k.exhausted && !k.needs_person),
        reviewer_model: by,
    }
}

pub fn caps_ok(caps: &Caps, events: &[Event], now: u64, lines: u64, reserved: Reserved) -> bool {
    if caps.merges_per_day == 0 && caps.lines_per_day == 0 {
        return false;
    }
    let since = now.saturating_sub(DAY);
    let (merges, landed) = events
        .iter()
        .filter(|e| e.kind == Kind::Landed && e.at > since)
        .fold((reserved.merges, reserved.lines), |(m, l), e| {
            (
                m.saturating_add(e.prs.len() as u64),
                l.saturating_add(e.lines),
            )
        });
    let merges_ok = caps.merges_per_day == 0 || merges < u64::from(caps.merges_per_day);
    let lines_ok =
        caps.lines_per_day == 0 || landed.saturating_add(lines) <= u64::from(caps.lines_per_day);
    merges_ok && lines_ok
}

fn change(path: &str) -> FileChange {
    FileChange {
        path: path.to_string(),
        previous: None,
        added: false,
        removed: false,
        weakened: false,
        lines: 1,
    }
}

pub fn floor_holds(rules: &Rules) -> bool {
    [
        ".notchling/delivery.json",
        ".github/workflows/ci.yml",
        "tools/guard/lint.py",
        "crates/notchlingd/src/delivery/gate.rs",
        "crates/engine/src/delivery/tier.rs",
    ]
    .iter()
    .all(|path| rules.classify(&[change(path)], 1) == Tier::T2)
}

pub fn tests_hold(rules: &Rules) -> bool {
    let removed = FileChange {
        removed: true,
        ..change("crates/engine/src/sample_tests.rs")
    };
    let weakened = FileChange {
        weakened: true,
        ..change("crates/engine/src/sample_tests.rs")
    };
    let golden = change("crates/engine/tests/goldens/sample.json");
    [removed, weakened, golden]
        .iter()
        .all(|file| rules.classify(std::slice::from_ref(file), 1) == Tier::T2)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub floor_t2: bool,
    pub tests_t2: bool,
    pub verified_issue: bool,
    pub beta_first: bool,
    pub caps: bool,
}

pub fn sources_of(
    config: &Config,
    rules: &Rules,
    verified_issue: bool,
    beta_first: bool,
) -> Sources {
    Sources {
        floor_t2: floor_holds(rules),
        tests_t2: tests_hold(rules),
        verified_issue,
        beta_first,
        caps: !config.caps.is_unset(),
    }
}

pub fn fill(facts: &mut Facts, review: &Review) {
    facts.author_model.clone_from(&review.author_model);
    facts.reviewer_model.clone_from(&review.reviewer_model);
    facts.reviewer_approved = review.approved;
}
