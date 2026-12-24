use super::autonomy::{Condition, Conditions, Level, TIERED_PHASE};
use super::config::Config;
use super::tier::Tier;
use notchling_engine::delegate::review_loop::same_model;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Item {
    CiGreenOnMain,
    OtherReviewer,
    VerifierRepro,
    SmokeOnM1,
    MergeQueue,
    AutoRevert,
    VerifiedIssue,
    Caps,
}

impl Item {
    pub const ALL: [Item; 8] = [
        Item::CiGreenOnMain,
        Item::OtherReviewer,
        Item::VerifierRepro,
        Item::SmokeOnM1,
        Item::MergeQueue,
        Item::AutoRevert,
        Item::VerifiedIssue,
        Item::Caps,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Item::CiGreenOnMain => "ciGreenOnMain",
            Item::OtherReviewer => "otherReviewer",
            Item::VerifierRepro => "verifierRepro",
            Item::SmokeOnM1 => "smokeOnM1",
            Item::MergeQueue => "mergeQueue",
            Item::AutoRevert => "autoRevert",
            Item::VerifiedIssue => "verifiedIssue",
            Item::Caps => "caps",
        }
    }

    pub fn title(self) -> &'static str {
        use notchling_locale::settings as words;
        match self {
            Item::CiGreenOnMain => words::evidence_ci_green_on_main(),
            Item::OtherReviewer => words::evidence_other_reviewer(),
            Item::VerifierRepro => words::evidence_verifier_repro(),
            Item::SmokeOnM1 => words::evidence_smoke_on_m1(),
            Item::MergeQueue => words::evidence_merge_queue(),
            Item::AutoRevert => words::evidence_auto_revert(),
            Item::VerifiedIssue => words::evidence_verified_issue(),
            Item::Caps => words::evidence_caps(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Facts {
    pub ci_green: bool,
    pub ci_main: Option<String>,
    pub main: Option<String>,
    pub author_model: Option<String>,
    pub reviewer_model: Option<String>,
    pub reviewer_approved: bool,
    pub no_delegate_record: bool,
    pub repro_checked: bool,
    pub fixes_a_bug: bool,
    pub app_change: bool,
    pub smoke_on_m1: bool,
    pub queued: bool,
    pub auto_revert: bool,
    pub verified_issue: bool,
    pub trusted_author: bool,
    pub caps_ok: bool,
    pub budget_held: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewGap {
    NoReview,
    Findings,
    AuthorUnknown,
    SameModel,
}

impl ReviewGap {
    pub fn title(self) -> &'static str {
        use notchling_locale::delivery as words;
        match self {
            ReviewGap::NoReview => words::review_gap_none(),
            ReviewGap::Findings => words::review_gap_findings(),
            ReviewGap::AuthorUnknown => words::review_gap_author(),
            ReviewGap::SameModel => words::review_gap_same(),
        }
    }
}

pub fn review_gap(facts: &Facts) -> Option<ReviewGap> {
    let Some(reviewer) = model_name(&facts.reviewer_model) else {
        return Some(ReviewGap::NoReview);
    };
    if !facts.reviewer_approved {
        return Some(ReviewGap::Findings);
    }
    match model_name(&facts.author_model) {
        Some(author) if same_model(&reviewer, &author) => Some(ReviewGap::SameModel),
        None if !facts.no_delegate_record => Some(ReviewGap::AuthorUnknown),
        Some(_) | None => None,
    }
}

pub(super) fn model_name(text: &Option<String>) -> Option<String> {
    text.as_deref()
        .and_then(|t| t.split('[').next())
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
}

fn has(facts: &Facts, item: Item) -> bool {
    match item {
        Item::CiGreenOnMain => {
            facts.ci_green && facts.main.is_some() && facts.ci_main == facts.main
        }
        Item::OtherReviewer => review_gap(facts).is_none(),
        Item::VerifierRepro => facts.repro_checked,
        Item::SmokeOnM1 => !facts.app_change || facts.smoke_on_m1,
        Item::MergeQueue => facts.queued,
        Item::AutoRevert => facts.auto_revert,
        Item::VerifiedIssue => facts.verified_issue,
        Item::Caps => facts.caps_ok,
    }
}

pub fn missing(facts: &Facts) -> Vec<Item> {
    Item::ALL
        .into_iter()
        .filter(|item| !has(facts, *item))
        .collect()
}

pub fn app_change<S: AsRef<str>>(paths: &[S]) -> bool {
    paths.iter().any(|p| {
        let p = p.as_ref();
        let ships = p.starts_with("crates/") || p.starts_with("locales/");
        let test = p.ends_with("_tests.rs")
            || p.ends_with("_test.rs")
            || p.contains("/tests/")
            || p.contains("/fixtures/")
            || p.contains("/goldens/");
        ships && !test
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blocker {
    Phase,
    Condition(Condition),
    AlwaysPerson,
    Budget,
    Evidence,
}

impl Blocker {
    pub fn key(self) -> &'static str {
        match self {
            Blocker::Phase => "phase",
            Blocker::Condition(condition) => condition.key(),
            Blocker::AlwaysPerson => "alwaysPerson",
            Blocker::Budget => "budget",
            Blocker::Evidence => "evidence",
        }
    }

    pub fn title_at(self, level: Level) -> &'static str {
        match self {
            Blocker::AlwaysPerson if level == Level::Full => {
                notchling_locale::settings::evidence_blocker_always()
            }
            other => other.title(),
        }
    }

    pub fn title(self) -> &'static str {
        use notchling_locale::settings as words;
        match self {
            Blocker::Phase => words::evidence_blocker_phase(),
            Blocker::Condition(condition) => condition.title(),
            Blocker::AlwaysPerson => words::evidence_blocker_t2(),
            Blocker::Budget => words::evidence_blocker_budget(),
            Blocker::Evidence => words::evidence_blocker_missing(),
        }
    }
}

pub fn repo_blockers(config: &Config, conditions: &Conditions) -> Vec<Blocker> {
    let mut out = Vec::new();
    if config.phase < TIERED_PHASE {
        out.push(Blocker::Phase);
    }
    out.extend(conditions.missing().into_iter().map(Blocker::Condition));
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub tier: Tier,
    pub alone: bool,
    pub missing: Vec<Item>,
    pub blockers: Vec<Blocker>,
}

pub fn judge(
    config: &Config,
    conditions: &Conditions,
    tier: Tier,
    level: Level,
    always: bool,
    facts: &Facts,
) -> Verdict {
    let missing = missing(facts);
    let mut blockers = repo_blockers(config, conditions);
    if always || (tier == Tier::T2 && level != Level::Full) {
        blockers.push(Blocker::AlwaysPerson);
    }
    if facts.budget_held {
        blockers.push(Blocker::Budget);
    }
    if !missing.is_empty() {
        blockers.push(Blocker::Evidence);
    }
    Verdict {
        tier,
        alone: blockers.is_empty(),
        missing,
        blockers,
    }
}

pub fn wired<S: AsRef<str>>(paths: &[S]) -> Facts {
    Facts {
        app_change: app_change(paths),
        ..Facts::default()
    }
}
