use notchling_locale as t;
use serde_json::Value;

use super::reviews::plain;

pub const VERDICTS_SHOWN: usize = 5;
pub const DETAIL_CHARS: usize = 200;
pub const MISSING_CHARS: usize = 60;
pub const MISSING_SHOWN: usize = 5;
pub const TEST_CHARS: usize = 120;
const WORD_CHARS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerdictRow {
    pub repo: String,
    pub number: u64,
    pub class: String,
    pub outcome: String,
    pub detail: String,
    pub duplicate_of: Option<u64>,
    pub missing: Vec<String>,
    pub test: Option<String>,
    pub reporter: Option<String>,
    pub confidence: Option<String>,
    pub ran_on: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdicts {
    pub rows: Vec<VerdictRow>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn class_of(word: &str) -> &'static str {
    match word {
        "bug" => "bug",
        "feature" => "feature",
        "enhancement" => "enhancement",
        _ => "other",
    }
}

fn outcome_of(word: &str) -> &'static str {
    match word {
        "duplicate" => "duplicate",
        "reproduced" => "reproduced",
        "not_reproduced" => "not_reproduced",
        "needs_details" => "needs_details",
        "unverified" => "unverified",
        "needs_maintainer" => "needs_maintainer",
        "fits" => "fits",
        "no_fit" => "no_fit",
        "other" => "other",
        _ => "failed",
    }
}

fn verdict_of(value: &Value) -> Option<VerdictRow> {
    let class = plain(&text(value, "class")?, WORD_CHARS);
    let outcome = plain(&text(value, "outcome")?, WORD_CHARS);
    Some(VerdictRow {
        repo: text(value, "repo")?,
        number: value.get("number").and_then(Value::as_u64)?,
        class: class_of(&class).to_owned(),
        outcome: outcome_of(&outcome).to_owned(),
        detail: plain(&text(value, "detail").unwrap_or_default(), DETAIL_CHARS),
        duplicate_of: value.get("duplicateOf").and_then(Value::as_u64),
        missing: value
            .get("missing")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|item| plain(item, MISSING_CHARS))
            .filter(|item| !item.is_empty())
            .take(MISSING_SHOWN)
            .collect(),
        test: text(value, "test")
            .map(|name| plain(&name, TEST_CHARS))
            .filter(|name| !name.is_empty()),
        reporter: text(value, "reporter").filter(|w| w == "collaborator" || w == "stranger"),
        confidence: text(value, "confidence").filter(|w| w == "high" || w == "low"),
        ran_on: text(value, "ranOn")
            .map(|name| plain(&name, WORD_CHARS))
            .filter(|name| !name.is_empty()),
    })
}

pub fn verdicts_of(reply: &Value) -> Verdicts {
    let rows = reply
        .get("verdicts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(verdict_of)
        .take(VERDICTS_SHOWN)
        .collect();
    Verdicts { rows }
}

fn class_word(class: &str) -> &'static str {
    match class {
        "bug" => t::bots::verify_class_bug(),
        "feature" => t::bots::verify_class_feature(),
        "enhancement" => t::bots::verify_class_enhancement(),
        _ => t::bots::verify_class_other(),
    }
}

fn outcome_word(outcome: &str) -> &'static str {
    match outcome {
        "duplicate" => t::bots::verify_outcome_duplicate(),
        "reproduced" => t::bots::verify_outcome_reproduced(),
        "not_reproduced" => t::bots::verify_outcome_not_reproduced(),
        "needs_details" => t::bots::verify_outcome_needs_details(),
        "unverified" => t::bots::verify_outcome_unverified(),
        "needs_maintainer" => t::bots::verify_outcome_needs_maintainer(),
        "fits" => t::bots::verify_outcome_fits(),
        "no_fit" => t::bots::verify_outcome_no_fit(),
        "other" => t::bots::verify_outcome_other(),
        _ => t::bots::verify_outcome_failed(),
    }
}

pub fn verdict_line(row: &VerdictRow) -> String {
    t::bots::verify_line(
        &row.number.to_string(),
        class_word(&row.class),
        outcome_word(&row.outcome),
    )
}

pub fn verdict_facts(row: &VerdictRow) -> Vec<String> {
    let reporter = row.reporter.as_deref().map(|w| match w {
        "collaborator" => t::bots::verify_reporter_collaborator().to_string(),
        _ => t::bots::verify_reporter_stranger().to_string(),
    });
    let confidence = row.confidence.as_deref().map(|w| match w {
        "high" => t::bots::verify_confidence_high().to_string(),
        _ => t::bots::verify_confidence_low().to_string(),
    });
    let ran = row.ran_on.as_deref().map(|on| match on {
        "mac" => t::bots::verify_ran_on_mac().to_string(),
        on => match on.strip_prefix("offline:") {
            Some(machine) => t::bots::verify_ran_on_mac_offline(machine),
            None => t::bots::verify_ran_on(on),
        },
    });
    [reporter, confidence, ran].into_iter().flatten().collect()
}

pub fn verdict_note(row: &VerdictRow) -> Option<String> {
    let detail = || (!row.detail.is_empty()).then(|| row.detail.clone());
    match row.outcome.as_str() {
        "duplicate" => row
            .duplicate_of
            .map(|number| t::bots::verify_duplicate_of(&number.to_string()))
            .or_else(detail),
        "needs_details" if !row.missing.is_empty() => {
            Some(t::bots::verify_missing(&row.missing.join(", ")))
        }
        "reproduced" => row.test.clone().or_else(detail),
        _ => detail(),
    }
}
