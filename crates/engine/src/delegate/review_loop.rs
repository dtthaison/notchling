use super::deps::{Ended, GateAsk, Reviewed};
use super::outcome::{Outcome, ReviewNote};

pub const CHANGES_MARK: &str = "changes requested";
pub const REVIEW_LINE: &str = "review:";
pub const MAX_FINDINGS_BYTES: usize = 8 * 1024;

pub struct Steps<'a> {
    pub state: &'a mut dyn FnMut() -> Option<String>,
    pub gate: &'a mut dyn FnMut(&GateAsk) -> Option<Ended>,
    pub fix: &'a mut dyn FnMut(String) -> Outcome,
}

#[derive(Debug)]
pub struct Looped {
    pub ended: Option<Ended>,
    pub note: Option<ReviewNote>,
    pub fixes: Vec<Outcome>,
}

pub fn same_model(reviewer: &str, author: &str) -> bool {
    let reviewer = reviewer.trim().to_lowercase();
    let author = author.trim().to_lowercase();
    if reviewer.is_empty() || author.is_empty() {
        return false;
    }
    reviewer == author
        || reviewer.starts_with(&format!("{author}-"))
        || author.starts_with(&format!("{reviewer}-"))
}

pub fn screen(ended: Option<Ended>, author: Option<&str>) -> Option<Ended> {
    match (&ended, author) {
        (Some(Ended::Changes(review)), Some(author))
            if review
                .by
                .as_deref()
                .is_some_and(|by| same_model(by, author)) =>
        {
            Some(Ended::Skipped(
                notchling_locale::delegate::review_by_author().into(),
            ))
        }
        _ => ended,
    }
}

pub fn findings_of(review: &Reviewed) -> String {
    let text = if review.findings.trim().is_empty() {
        review.summary.trim()
    } else {
        review.findings.trim()
    };
    if text.len() <= MAX_FINDINGS_BYTES {
        return text.to_string();
    }
    let mut cut = MAX_FINDINGS_BYTES;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].to_string()
}

pub fn summary_with_findings(review: &Reviewed) -> String {
    let findings = findings_of(review);
    if findings.is_empty() || findings == review.summary.trim() {
        return review.summary.clone();
    }
    format!("{}\n{findings}", review.summary)
}

pub fn fix_prompt(review: &Reviewed, round: u32, rounds: u32) -> String {
    format!(
        "{}\n\n{}",
        notchling_locale::delegate::review_fix(&round.to_string(), &rounds.to_string()),
        findings_of(review)
    )
}

pub fn drive(rounds: u32, author: Option<&str>, steps: Steps<'_>) -> Looped {
    let not_by = author.map(str::to_owned);
    let mut reviewed = (steps.state)();
    let mut ended = screen(
        (steps.gate)(&GateAsk {
            since: None,
            not_by: not_by.clone(),
        }),
        author,
    );
    let mut fixes: Vec<Outcome> = Vec::new();
    let mut round = 0;
    let mut fix_failed = false;
    while let Some(Ended::Changes(review)) = &ended {
        if round >= rounds {
            break;
        }
        round += 1;
        let fixed = (steps.fix)(fix_prompt(review, round, rounds));
        fix_failed = fixed.exit_code() != 0;
        fixes.push(fixed);
        if fix_failed {
            break;
        }
        let since = reviewed.take();
        reviewed = (steps.state)();
        ended = screen(
            (steps.gate)(&GateAsk {
                since,
                not_by: not_by.clone(),
            }),
            author,
        );
    }
    let note = match &ended {
        Some(Ended::Changes(review)) => Some(ReviewNote {
            by: review.by.clone(),
            findings: findings_of(review),
            rounds: round,
            exhausted: rounds > 0 && round >= rounds && !fix_failed,
        }),
        _ if round > 0 => Some(ReviewNote {
            rounds: round,
            ..ReviewNote::default()
        }),
        _ => None,
    };
    Looped { ended, note, fixes }
}

pub fn merge_fix(outcome: &mut Outcome, fix: &Outcome) {
    if fix.session.is_some() {
        outcome.session.clone_from(&fix.session);
    }
    if !fix.reply.trim().is_empty() {
        outcome.reply.clone_from(&fix.reply);
    }
    outcome.seconds += fix.seconds;
    if let Some(tokens) = fix.tokens {
        outcome.tokens = Some(outcome.tokens.unwrap_or(0) + tokens);
    }
    if let Some(cost) = fix.cost_usd {
        outcome.cost_usd = Some(outcome.cost_usd.unwrap_or(0.0) + cost);
    }
    outcome.warnings.extend(fix.warnings.iter().cloned());
    if outcome.quiet_secs.is_none() {
        outcome.quiet_secs = fix.quiet_secs;
    }
    if let Some(error) = &fix.error {
        outcome.warnings.push(error.clone());
    }
}

pub fn changes_in(output: &str) -> Option<Option<String>> {
    output.lines().find_map(changes_on)
}

fn changes_on(line: &str) -> Option<Option<String>> {
    let line = line.trim();
    let lower = line.to_ascii_lowercase();
    if !lower.starts_with(REVIEW_LINE) {
        return None;
    }
    let at = lower.find(CHANGES_MARK)?;
    let rest = &line[at + CHANGES_MARK.len()..];
    let by = rest
        .trim_start()
        .strip_prefix("by ")
        .and_then(|after| after.split_whitespace().next())
        .map(|word| {
            word.trim_end_matches(|c: char| !c.is_alphanumeric())
                .to_string()
        })
        .filter(|word| !word.is_empty());
    Some(by)
}

#[cfg(test)]
#[path = "review_loop_tests.rs"]
mod tests;
