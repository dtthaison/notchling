use super::deps::{Ended, GateAsk, Reviewed};
use super::outcome::{Outcome, ReviewNote, RoundNote};
use super::target::bare_model;

pub const NOT_BY_ENV: &str = "NOTCHLING_REVIEW_NOT_BY";
pub const CHANGES_MARK: &str = "changes requested";
pub const REVIEW_LINE: &str = "review:";
pub const MAX_FINDINGS_BYTES: usize = 8 * 1024;

pub struct Steps<'a> {
    pub state: &'a mut dyn FnMut() -> Option<String>,
    pub gate: &'a mut dyn FnMut(&GateAsk) -> Option<Ended>,
    pub fix: &'a mut dyn FnMut(String) -> Outcome,
    pub escalate: &'a mut dyn FnMut(String) -> Option<(String, Outcome)>,
}

#[derive(Debug)]
pub struct Looped {
    pub ended: Option<Ended>,
    pub note: Option<ReviewNote>,
    pub fixes: Vec<Outcome>,
}

pub fn same_model(reviewer: &str, author: &str) -> bool {
    let short = |model: &str| bare_model(&model.trim().to_lowercase()).to_string();
    let reviewer = short(reviewer);
    let author = short(author);
    if reviewer.is_empty() || author.is_empty() {
        return false;
    }
    reviewer == author
        || reviewer.starts_with(&format!("{author}-"))
        || author.starts_with(&format!("{reviewer}-"))
}

pub fn screen(ended: Option<Ended>, authors: &[String]) -> Option<Ended> {
    match &ended {
        Some(Ended::Changes(review))
            if review
                .by
                .as_deref()
                .is_some_and(|by| authors.iter().any(|author| same_model(by, author))) =>
        {
            Some(Ended::Skipped(
                crate::words::delegate::review_by_author().into(),
            ))
        }
        Some(Ended::Approved(by)) if authors.iter().any(|author| same_model(by, author)) => Some(
            Ended::Skipped(crate::words::delegate::review_by_author().into()),
        ),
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
        crate::words::delegate::review_fix(&round.to_string(), &rounds.to_string()),
        findings_of(review)
    )
}

pub fn checks_fix_prompt(summary: &str, round: u32, rounds: u32) -> String {
    format!(
        "{}\n\n{}",
        crate::words::delegate::checks_fix(&round.to_string(), &rounds.to_string()),
        cut(summary.trim())
    )
}

pub fn escalate_prompt(model: &str, left: &str) -> String {
    format!(
        "{}\n\n{left}",
        crate::words::delegate::review_escalate(model)
    )
}

fn cut(text: &str) -> String {
    if text.len() <= MAX_FINDINGS_BYTES {
        return text.to_string();
    }
    let mut at = MAX_FINDINGS_BYTES;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    text[..at].to_string()
}

fn left_of(ended: &Option<Ended>) -> Option<(Option<String>, String, &'static str)> {
    match ended {
        Some(Ended::Changes(review)) => Some((review.by.clone(), findings_of(review), KIND_REVIEW)),
        Some(Ended::Failed(summary)) => Some((None, cut(summary.trim()), KIND_CHECKS)),
        _ => None,
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

pub const KIND_REVIEW: &str = "review";
pub const KIND_CHECKS: &str = "checks";
pub const KIND_ESCALATION: &str = "escalation";

pub fn drive(rounds: u32, author: Option<&str>, steps: Steps<'_>) -> Looped {
    let mut not_by: Vec<String> = author.map(str::to_owned).into_iter().collect();
    let mut reviewed = (steps.state)();
    let mut ended = screen(
        (steps.gate)(&GateAsk {
            since: None,
            not_by: not_by.clone(),
        }),
        &not_by,
    );
    let mut fixes: Vec<Outcome> = Vec::new();
    let mut log: Vec<RoundNote> = Vec::new();
    let mut round = 0;
    let mut fix_failed = false;
    let mut escalated_to: Option<String> = None;
    let mut last_by: Option<String> = None;
    while let Some((by, left, kind)) = left_of(&ended) {
        if kind == KIND_REVIEW && by.is_some() {
            last_by = by;
        }
        if round >= rounds {
            break;
        }
        round += 1;
        log.push(RoundNote {
            round,
            kind: kind.into(),
            summary: first_line(&left),
        });
        let prompt = match &ended {
            Some(Ended::Changes(review)) => fix_prompt(review, round, rounds),
            _ => checks_fix_prompt(&left, round, rounds),
        };
        let fixed = (steps.fix)(prompt);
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
            &not_by,
        );
    }
    let spent = rounds > 0 && round >= rounds && !fix_failed;
    let mut needs_person = false;
    if let (true, Some((_, left, _))) = (spent, left_of(&ended)) {
        match (steps.escalate)(left) {
            Some((model, fixed)) => {
                escalated_to = Some(model.clone());
                not_by.push(model.clone());
                log.push(RoundNote {
                    round: round + 1,
                    kind: KIND_ESCALATION.into(),
                    summary: model,
                });
                let failed = fixed.exit_code() != 0;
                fixes.push(fixed);
                if failed {
                    needs_person = true;
                } else {
                    let since = reviewed.take();
                    ended = screen(
                        (steps.gate)(&GateAsk {
                            since,
                            not_by: not_by.clone(),
                        }),
                        &not_by,
                    );
                    needs_person = !matches!(ended, Some(Ended::Green | Ended::Approved(_)));
                }
            }
            None => needs_person = true,
        }
    }
    let note = match left_of(&ended) {
        Some((by, findings, kind)) if kind == KIND_REVIEW || round > 0 => Some(ReviewNote {
            by,
            findings,
            rounds: round,
            exhausted: spent,
            escalated_to,
            needs_person,
            approved: false,
            log,
        }),
        _ if round > 0 || matches!(ended, Some(Ended::Approved(_))) => Some(ReviewNote {
            by: match &ended {
                Some(Ended::Approved(by)) => Some(by.clone()),
                _ => last_by,
            },
            rounds: round,
            needs_person,
            escalated_to,
            approved: matches!(ended, Some(Ended::Approved(_))),
            log,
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
    outcome.limit_used_up |= fix.limit_used_up;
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
