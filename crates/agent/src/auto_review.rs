use crate::auto_hard_ask::{hard_ask, RULE_ASKS};
use crate::permission::{Request, Verdict};
use crate::provenance::Provenance;
use crate::secrets::Masker;
use serde_json::Value;
use std::sync::Arc;

pub const BY: &str = "reviewer";
pub const DEFAULT_CAP: u32 = 100;
pub(crate) const QUOTES: &str =
    "The call quotes text a tool returned in this session, so the user decides.";
pub(crate) const NO_REVIEWER: &str = "Auto mode has no reviewer here, so the user decides.";
const REASON_MAX: usize = 300;

pub struct Review<'a> {
    pub tool: &'a str,
    pub detail: &'a str,
    pub input: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ruling {
    Allow(String),
    Deny(String),
    Ask(String),
}

pub trait Reviewer: Send + Sync {
    fn review(&self, review: &Review) -> Result<Ruling, String>;
}

pub(crate) struct Auto {
    reviewer: Option<Arc<dyn Reviewer>>,
    used: u32,
    cap: u32,
    seen: Provenance,
}

impl Default for Auto {
    fn default() -> Self {
        Auto {
            reviewer: None,
            used: 0,
            cap: DEFAULT_CAP,
            seen: Provenance::default(),
        }
    }
}

fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(REASON_MAX) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

pub(crate) fn capped(cap: u32) -> String {
    format!("The reviewer's limit of {cap} calls for this session is used up, so the user decides.")
}

pub(crate) fn unanswered(error: &str) -> String {
    format!(
        "The reviewer gave no usable answer ({}), so the user decides.",
        short(error)
    )
}

pub fn parse_ruling(text: &str) -> Result<Ruling, String> {
    const UNPARSABLE: &str = "the answer wasn't the JSON verdict";
    let text = text.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|t| t.trim_end().strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    let value: Value = serde_json::from_str(text).map_err(|_| UNPARSABLE.to_string())?;
    let reason = short(value.get("reason").and_then(Value::as_str).unwrap_or(""));
    let decision = value
        .get("decision")
        .and_then(Value::as_str)
        .map(|d| d.trim().to_ascii_lowercase());
    match decision.as_deref() {
        Some("allow") => Ok(Ruling::Allow(reason)),
        Some("deny") => Ok(Ruling::Deny(reason)),
        Some("ask") => Ok(Ruling::Ask(reason)),
        _ => Err(UNPARSABLE.to_string()),
    }
}

impl Auto {
    pub fn set_reviewer(&mut self, reviewer: Arc<dyn Reviewer>) {
        self.reviewer = Some(reviewer);
    }

    pub fn observe(&mut self, text: &str) {
        self.seen.observe(text);
    }

    pub fn keep_seen(&mut self, before: &mut Auto) {
        std::mem::swap(&mut self.seen, &mut before.seen);
    }

    pub fn decide(
        &mut self,
        req: &Request,
        input: &Value,
        named_rule: bool,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Option<Verdict> {
        let held = if named_rule {
            Some(RULE_ASKS.to_string())
        } else {
            hard_ask(req.class, req.tool, input)
        };
        let held = held
            .or_else(|| self.seen.quotes(input).then(|| QUOTES.to_string()))
            .or_else(|| self.reviewer.is_none().then(|| NO_REVIEWER.to_string()))
            .or_else(|| (self.used >= self.cap).then(|| capped(self.cap)));
        if let Some(reason) = held {
            note("ask", BY, Some(&reason));
            return None;
        }
        let reviewer = self.reviewer.clone()?;
        self.used += 1;
        let shown = masker.mask(&input.to_string());
        let review = Review {
            tool: req.tool,
            detail: req.detail,
            input: &shown,
        };
        match reviewer.review(&review) {
            Ok(Ruling::Allow(reason)) => {
                let reason = if reason.is_empty() {
                    "The reviewer allowed this.".to_string()
                } else {
                    reason
                };
                note("allow", BY, Some(&reason));
                Some(Verdict::Run)
            }
            Ok(Ruling::Deny(reason)) => {
                let text = if reason.is_empty() {
                    "The reviewer refused this call. Find another way, or ask the user.".to_string()
                } else {
                    format!("The reviewer refused this call: {reason} Find another way, or ask the user.")
                };
                note("deny", BY, Some(&text));
                Some(Verdict::Refused(text))
            }
            Ok(Ruling::Ask(reason)) => {
                let text = if reason.is_empty() {
                    "The reviewer wants the user to decide.".to_string()
                } else {
                    reason
                };
                note("ask", BY, Some(&text));
                None
            }
            Err(error) => {
                note("ask", BY, Some(&unanswered(&error)));
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "auto_review_tests.rs"]
mod tests;
