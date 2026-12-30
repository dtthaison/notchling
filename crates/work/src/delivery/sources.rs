use super::config::{Caps, Config};
use super::evidence::{model_name, review_gap, Facts};
use super::model::FileChange;
use super::release_config::Floor;
use super::shadow::DAY;
use super::tier::{Rules, Tier};
use super::train::gates::Reserved;
use super::train::history::{Event, Kind};
use crate::bots::review::Verdict;
use crate::bots::review_state::ReviewRow;
use notchling_engine::code_host::RemoteUrl;
use notchling_engine::delegate::record::{Delegation, End};
use notchling_engine::delegate::review_loop::same_model;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    pub author_model: Option<String>,
    pub reviewer_model: Option<String>,
    pub approved: bool,
    pub no_record: bool,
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
    let ended = record.ended.unwrap_or(f64::MAX);
    Review {
        author_model: authored(records, branch, head, ended, by.as_deref()).flatten(),
        approved: by.is_some()
            && kept.is_some_and(|k| {
                k.approved && k.findings.trim().is_empty() && !k.exhausted && !k.needs_person
            }),
        reviewer_model: by,
        no_record: false,
    }
}

fn authored(
    records: &[Delegation],
    branch: &str,
    head: &str,
    reviewed_at: f64,
    reviewer: Option<&str>,
) -> Option<Option<String>> {
    let on_head = |r: &Delegation| !head.is_empty() && r.on_head(head);
    let on_branch = |r: &Delegation| !branch.is_empty() && r.on_branch(branch);
    let mine: Vec<&Delegation> = records
        .iter()
        .filter(|r| r.wrote() && (on_head(r) || on_branch(r)))
        .collect();
    if mine.is_empty() {
        return None;
    }
    let writers: Vec<&Delegation> = mine
        .into_iter()
        .filter(|r| r.started <= reviewed_at)
        .collect();
    let reviewer = model_name(&reviewer.map(str::to_string));
    let its_own = writers
        .iter()
        .flat_map(|r| r.writer_models())
        .find(|model| {
            let wrote = model_name(&Some(model.to_string()));
            matches!((&reviewer, &wrote), (Some(by), Some(wrote)) if same_model(by, wrote))
        });
    if let Some(model) = its_own {
        return Some(Some(model.to_string()));
    }
    let unnamed = |r: &Delegation| r.write && model_name(&r.model).is_none();
    if writers.iter().any(|r| r.writer_unknown() || unnamed(r)) {
        return Some(None);
    }
    let last = |r: &Delegation| r.ended.unwrap_or(r.started);
    let newest = |keep: &dyn Fn(&Delegation) -> bool| {
        writers
            .iter()
            .filter(|r| keep(r))
            .max_by(|a, b| last(a).total_cmp(&last(b)))
    };
    let found = newest(&|r| on_head(r)).or_else(|| newest(&|_| true));
    Some(found.and_then(|r| r.writer_models().next().map(str::to_string)))
}

pub fn elsewhere(remotes: &[String], repository: &str) -> bool {
    let wanted = format!("/{}", repository.trim().to_ascii_lowercase());
    let told: Vec<String> = remotes
        .iter()
        .filter_map(|text| RemoteUrl::parse(text).ok())
        .filter(RemoteUrl::reaches_over_network)
        .map(|url| url.key())
        .collect();
    !told.is_empty() && !told.iter().any(|key| key.ends_with(&wanted))
}

fn counts(review: &Review) -> bool {
    let mut facts = Facts::default();
    fill(&mut facts, review);
    review_gap(&facts).is_none()
}

pub fn reviewed(
    records: &[Delegation],
    branch: &str,
    head: &str,
    bot: Option<&ReviewRow>,
) -> Review {
    let branch = branch.trim();
    let head = head.trim();
    let delegated = review_of(records, branch, head);
    let approves = |row: &ReviewRow| row.verdict == Verdict::Merge.as_str() && row.total == 0;
    let row = bot.filter(|row| {
        let named = row.model.as_deref().is_some_and(|m| !m.trim().is_empty());
        !head.is_empty() && row.head_sha == head && !row.too_large && (named || !approves(row))
    });
    let reviewed_at = row.map_or(f64::MAX, |row| row.created_ms as f64 / 1000.0);
    let by = row.and_then(|row| row.model.as_deref());
    let written = authored(records, branch, head, reviewed_at, by);
    let no_record = written.is_none();
    let author_model = written.flatten();
    let Some(row) = row else {
        if delegated.reviewer_model.is_some() {
            return delegated;
        }
        return Review {
            author_model,
            no_record,
            ..delegated
        };
    };
    let own = Review {
        author_model,
        reviewer_model: row.model.clone(),
        approved: approves(row),
        no_record,
    };
    if own.approved && !counts(&own) && counts(&delegated) {
        delegated
    } else {
        own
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

pub fn floor_holds(rules: &Rules, floor: &Floor) -> bool {
    !floor.paths.is_empty()
        && floor
            .paths
            .iter()
            .all(|path| rules.classify(&[change(path)], 1) == Tier::T2)
}

pub fn tests_hold(rules: &Rules, floor: &Floor) -> bool {
    let (Some(test), Some(golden)) = (&floor.test_sample, &floor.golden_sample) else {
        return false;
    };
    let removed = FileChange {
        removed: true,
        ..change(test)
    };
    let weakened = FileChange {
        weakened: true,
        ..change(test)
    };
    let golden = change(golden);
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

pub fn sources_of(config: &Config, rules: &Rules, verified_issue: bool) -> Sources {
    Sources {
        floor_t2: floor_holds(rules, &config.floor),
        tests_t2: tests_hold(rules, &config.floor),
        verified_issue,
        beta_first: config.release_feed.is_some(),
        caps: !config.caps.is_unset(),
    }
}

pub fn fill(facts: &mut Facts, review: &Review) {
    facts.author_model.clone_from(&review.author_model);
    facts.reviewer_model.clone_from(&review.reviewer_model);
    facts.reviewer_approved = review.approved;
    facts.no_delegate_record = review.no_record;
}
