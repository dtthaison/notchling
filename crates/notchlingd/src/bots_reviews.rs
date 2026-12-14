use crate::bots_ops::{bad, need, refuse, store_error, BotsOps};
use notchling_engine::bots::review_state::{review_key, Feedback, ReviewRow};
use notchling_local_api::{ApiError, Caller};
use serde_json::{json, Value};

const REVIEWS_USAGE: &str = "bots.reviews takes {\"project\": text, \"limit\": number?}";
const FEEDBACK_USAGE: &str = "bots.feedback takes {\"project\": text, \"repo\": \"owner/name\", \"pull\": number, \"head\": text, \"useful\": bool}";
const LIMIT_DEFAULT: u64 = 10;
const LIMIT_MAX: u64 = 50;
pub const FINDINGS_SHOWN: usize = 20;
pub const CLAIM_CHARS: usize = 300;
pub const FILE_CHARS: usize = 200;
const SEVERITIES: [&str; 3] = ["high", "medium", "low"];

fn invisible(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\t'))
        || matches!(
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

pub fn shown(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .filter(|c| !invisible(*c))
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let flat = flat.trim();
    if flat.chars().count() <= max {
        return flat.to_string();
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

pub fn findings_of(report: &Value) -> (Vec<Value>, usize) {
    let all = report
        .get("findings")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut out = Vec::new();
    for f in all {
        let severity = f.get("severity").and_then(Value::as_str);
        let (Some(severity), Some(claim), Some(file)) = (
            severity.filter(|s| SEVERITIES.contains(s)),
            f.get("claim").and_then(Value::as_str),
            f.get("file").and_then(Value::as_str),
        ) else {
            continue;
        };
        out.push(json!({
            "claim": shown(claim, CLAIM_CHARS),
            "severity": severity,
            "file": shown(file, FILE_CHARS),
            "line": f.get("line").and_then(Value::as_u64).unwrap_or(0),
        }));
    }
    let total = out.len();
    out.truncate(FINDINGS_SHOWN);
    (out, total)
}

pub fn rating_word(useful: Option<bool>) -> Value {
    match useful {
        Some(true) => json!("useful"),
        Some(false) => json!("not_useful"),
        None => Value::Null,
    }
}

impl BotsOps {
    fn report_of(&self, row: &ReviewRow) -> Option<Value> {
        let bytes = self.outputs.get()?.read(&row.output).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn review_json(&self, row: &ReviewRow) -> Result<Value, ApiError> {
        let key = review_key(&row.project, &row.repo, row.pull, &row.head_sha);
        let rating = self.store.feedback_of(&key).map_err(store_error)?;
        let report = self.report_of(row);
        let post = self
            .store
            .review_post(&row.project, &row.repo, row.pull, &row.head_sha)
            .map_err(store_error)?;
        let shown = post.as_ref().filter(|p| p.posted());
        let (findings, listed) = match &report {
            Some(report) => findings_of(report),
            None => (Vec::new(), 0),
        };
        Ok(json!({
            "repo": row.repo,
            "pull": row.pull,
            "head": row.head_sha,
            "verdict": row.verdict,
            "notReviewed": row.too_large,
            "total": row.total,
            "high": row.high,
            "medium": row.medium,
            "low": row.low,
            "createdMs": row.created_ms,
            "feedback": rating_word(rating),
            "trust": "model",
            "reportRead": report.is_some(),
            "findings": findings,
            "findingsCut": listed > findings.len(),
            "posted": post.as_ref().is_some_and(|p| p.posted()),
            "postState": post.as_ref().map(|p| p.state.clone()),
            "postReason": post.as_ref().and_then(|p| p.reason.clone()),
            "reviewUrl": post.as_ref().and_then(|p| p.review_url.clone()),
            "fixed": shown.map_or(0, |p| p.fixed),
            "fixedSince": shown.and_then(|p| p.fixed_since.clone()),
        }))
    }

    pub(crate) fn reviews(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = need(args, "project", REVIEWS_USAGE)?;
        self.visible(caller, project)?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(LIMIT_DEFAULT)
            .clamp(1, LIMIT_MAX) as u32;
        let rows = self
            .store
            .latest_reviews(project, limit)
            .map_err(store_error)?;
        let mut reviews = Vec::new();
        for row in &rows {
            reviews.push(self.review_json(row)?);
        }
        let precision = self.store.precision(project).map_err(store_error)?;
        Ok(json!({
            "project": project,
            "reviews": reviews,
            "precision": {"useful": precision.useful, "notUseful": precision.not_useful},
        }))
    }

    pub(crate) fn feedback(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = need(args, "project", FEEDBACK_USAGE)?;
        let repo = need(args, "repo", FEEDBACK_USAGE)?;
        let head = need(args, "head", FEEDBACK_USAGE)?;
        let pull = args
            .get("pull")
            .and_then(Value::as_u64)
            .ok_or_else(|| bad(FEEDBACK_USAGE))?;
        let useful = args
            .get("useful")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(FEEDBACK_USAGE))?;
        self.visible(caller, project)?;
        let row = self
            .store
            .review_at(project, repo, pull, head)
            .map_err(store_error)?
            .ok_or_else(|| bad("There is no such review.").with_reason("no_review"))?;
        if row.total == 0 {
            return Err(refuse(
                "That review has no findings to rate.",
                "no_findings",
            ));
        }
        let key = review_key(project, repo, pull, head);
        let recorded = self
            .store
            .record_feedback(&Feedback {
                digest: key.clone(),
                project: project.to_string(),
                useful,
                findings: row.total,
                at_ms: self.now(),
            })
            .map_err(store_error)?;
        let kept = self.store.feedback_of(&key).map_err(store_error)?;
        let precision = self.store.precision(project).map_err(store_error)?;
        Ok(json!({
            "recorded": recorded,
            "feedback": rating_word(kept),
            "precision": {"useful": precision.useful, "notUseful": precision.not_useful},
        }))
    }
}

#[cfg(test)]
#[path = "bots_reviews_tests.rs"]
mod tests;
