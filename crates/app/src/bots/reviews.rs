use notchling_engine::forge::links;
use notchling_locale as t;
use serde_json::Value;

pub const REVIEWS_SHOWN: usize = 5;
pub const FINDINGS_SHOWN: usize = 3;
pub const CLAIM_CHARS: usize = 200;
const FILE_CHARS: usize = 120;
const HEAD_CHARS: usize = 7;
const URL_CHARS: usize = 300;

fn review_url(value: &Value) -> Option<String> {
    text(value, "reviewUrl").filter(|url| {
        links::is_page(url)
            && url.len() <= URL_CHARS
            && !url
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || invisible(c))
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingRow {
    pub severity: String,
    pub claim: String,
    pub file: String,
    pub line: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRow {
    pub repo: String,
    pub pull: u64,
    pub head: String,
    pub short_head: String,
    pub verdict: String,
    pub total: u32,
    pub feedback: Option<bool>,
    pub findings: Vec<FindingRow>,
    pub more: bool,
    pub review_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reviews {
    pub rows: Vec<ReviewRow>,
    pub useful: u32,
    pub not_useful: u32,
}

impl Reviews {
    pub fn rated(&self) -> u32 {
        self.useful + self.not_useful
    }
}

pub(super) fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

pub fn plain(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .filter(|c| (!c.is_control() || c.is_whitespace()) && !invisible(*c))
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let flat = flat.trim();
    if flat.chars().count() <= max {
        return flat.to_owned();
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn count(value: &Value, key: &str) -> u32 {
    value
        .get(key)
        .and_then(Value::as_u64)
        .map_or(0, |n| n.min(u64::from(u32::MAX)) as u32)
}

fn finding_of(value: &Value) -> Option<FindingRow> {
    Some(FindingRow {
        severity: plain(&text(value, "severity")?, 8),
        claim: plain(&text(value, "claim")?, CLAIM_CHARS),
        file: plain(&text(value, "file").unwrap_or_default(), FILE_CHARS),
        line: value.get("line").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn review_of(value: &Value) -> Option<ReviewRow> {
    let head = text(value, "head")?;
    let findings: Vec<FindingRow> = value
        .get("findings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(finding_of)
        .take(FINDINGS_SHOWN)
        .collect();
    let total = count(value, "total");
    let listed = value
        .get("findings")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let feedback = match value.get("feedback").and_then(Value::as_str) {
        Some("useful") => Some(true),
        Some("not_useful") => Some(false),
        _ => None,
    };
    Some(ReviewRow {
        repo: text(value, "repo")?,
        pull: value.get("pull").and_then(Value::as_u64)?,
        short_head: plain(&head, 64).chars().take(HEAD_CHARS).collect(),
        head,
        verdict: text(value, "verdict").unwrap_or_default(),
        total,
        feedback,
        more: findings.len() < total as usize
            || listed > findings.len()
            || value.get("findingsCut").and_then(Value::as_bool) == Some(true),
        findings,
        review_url: review_url(value),
    })
}

pub fn reviews_of(reply: &Value) -> Reviews {
    let rows = reply
        .get("reviews")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(review_of)
        .take(REVIEWS_SHOWN)
        .collect();
    let precision = reply.get("precision").cloned().unwrap_or(Value::Null);
    Reviews {
        rows,
        useful: count(&precision, "useful"),
        not_useful: count(&precision, "notUseful"),
    }
}

pub fn rateable(row: &ReviewRow) -> bool {
    row.total > 0 && row.feedback.is_none()
}

pub fn summary_line(row: &ReviewRow) -> String {
    let head = t::bots::board_review_head(&row.pull.to_string(), &row.short_head);
    let found = if matches!(row.verdict.as_str(), "failed" | "too_large") {
        t::bots::board_review_skipped().to_owned()
    } else if row.verdict == "partial" && row.total == 0 {
        t::bots::board_review_partial().to_owned()
    } else if row.verdict == "partial" {
        t::bots::board_review_partial_found(i64::from(row.total))
    } else if row.total > 0 {
        t::bots::board_review_found(i64::from(row.total))
    } else if row.verdict == "merge" {
        t::bots::board_review_clean().to_owned()
    } else {
        t::bots::board_review_no_place().to_owned()
    };
    format!("{head} · {found}")
}

pub fn precision_line(reviews: &Reviews) -> String {
    if reviews.rated() == 0 {
        t::bots::board_precision_none().to_owned()
    } else {
        t::bots::board_precision(&reviews.useful.to_string(), &reviews.rated().to_string())
    }
}

pub fn finding_line(row: &FindingRow) -> String {
    t::bots::board_review_finding(&row.severity, &row.claim, &row.file, &row.line.to_string())
}
