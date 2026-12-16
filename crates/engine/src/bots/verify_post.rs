use super::issue_policy::{named_paths, touches_protected};
use super::publish_text::{check_text, valid_sha};
use super::verdict_state::VerdictRow;
use super::verify::Outcome;
use super::verify_settings::Post;
use super::verify_trust::{Confidence, Trust};
use crate::github::{scrub, Repo};
use crate::organizations::github_app::valid_login;
use serde::{Deserialize, Serialize};

const WORDS: &str = include_str!("../../../../locales/en/mac/github-comments.ftl");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Auto,
    Card,
    Hold,
}

pub fn plan(post: Post, trust: Trust, confidence: Confidence, outcome: Outcome) -> Plan {
    use Outcome::*;
    match (post, outcome) {
        (Post::Off, _) | (_, Other | Failed | Unverified | NeedsMaintainer) => Plan::Hold,
        (_, NoFit | NotReproduced) | (Post::Ask, _) => Plan::Card,
        (Post::Auto, _) if trust == Trust::Collaborator && confidence == Confidence::High => {
            Plan::Auto
        }
        _ => Plan::Card,
    }
}

pub fn auto_queue(
    on: bool,
    trust: Trust,
    confidence: Confidence,
    outcome: Outcome,
    small: bool,
) -> bool {
    on && small
        && trust == Trust::Collaborator
        && confidence == Confidence::High
        && outcome == Outcome::Reproduced
}

pub const SMALL_BODY_CHARS: usize = 4000;
pub const SMALL_PATHS: usize = 5;

pub fn small_issue(title: &str, body: &str) -> bool {
    let texts = [title, body];
    body.chars().count() <= SMALL_BODY_CHARS
        && named_paths(&texts) <= SMALL_PATHS
        && !touches_protected(&texts)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Posting {
    pub base: Option<String>,
    pub state: String,
    pub reason: Option<String>,
    pub comment_url: Option<String>,
    pub status: Option<String>,
    pub card: Option<Card>,
    pub changed_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub organization: String,
    pub root: String,
    pub login: String,
    pub draft: Draft,
    pub expires_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queueable: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub body: String,
    pub marker: String,
    pub slot: Option<String>,
    pub duplicate: Option<u64>,
    pub status: Option<String>,
}

fn word(key: &str) -> &'static str {
    WORDS
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .find_map(|(name, text)| {
            (name.strip_prefix("github-comments-") == Some(key)).then_some(text)
        })
        .unwrap_or_default()
}

fn slot(text: &str, max: usize) -> Option<String> {
    let cleaned = scrub(text, 2000, None);
    let safe = cleaned
        .split_whitespace()
        .filter(|word| !word.contains(['@', '#', crate::github::scrub::ZWSP]))
        .collect::<Vec<_>>()
        .join(" ");
    let safe = safe
        .trim_end_matches(['.', '?'])
        .trim()
        .chars()
        .take(max)
        .collect::<String>();
    (!safe.is_empty()).then_some(safe)
}

fn place_of(line: &str, file: &str) -> Option<String> {
    let rest = line.split_once(file)?.1;
    let digits = |text: &str| text.chars().take_while(char::is_ascii_digit).count();
    let row = digits(rest);
    if row == 0 || row > 7 {
        return None;
    }
    let mut end = row;
    if let Some(after) = rest[row..].strip_prefix(':') {
        let column = digits(after);
        if (1..=7).contains(&column) {
            end += 1 + column;
        }
    }
    Some(format!("{file}{}", &rest[..end]))
}

fn runner_lines(detail: &str, test: &str) -> String {
    let Ok(data) = serde_json::from_str::<serde_json::Value>(detail) else {
        return String::new();
    };
    let file = format!("tests/{test}.rs:");
    let mut places: Vec<String> = Vec::new();
    for place in data["failure"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| place_of(line.trim(), &file))
    {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
        .iter()
        .take(5)
        .map(|place| format!("\n- `{place}`"))
        .collect()
}

pub fn draft(row: &VerdictRow, login: &str, edit: Option<&str>) -> Option<Draft> {
    let repo = Repo::parse(&row.repo).ok()?;
    if !valid_login(login) || !valid_sha(&row.issue_hash) || row.number == 0 {
        return None;
    }
    let outcome = Outcome::parse(&row.outcome)?;
    let sha = || {
        row.posting
            .base
            .as_deref()
            .filter(|s| valid_sha(s))
            .and_then(|s| s.get(..7))
    };
    let mut duplicate = None;
    let mut evidence = None;
    let (text, status) = match outcome {
        Outcome::Duplicate => {
            let number = match edit {
                Some(n) => n.trim().trim_start_matches('#').parse().ok()?,
                None => row.duplicate_of?,
            };
            if number == 0 || number == row.number {
                return None;
            }
            duplicate = Some(number);
            evidence = Some(number.to_string());
            (
                word("duplicate").replace("{ $number }", &number.to_string()),
                Some("Duplicate"),
            )
        }
        Outcome::Reproduced => {
            let test = slot(edit.or(row.test.as_deref())?, 120)?;
            let text = word("reproduced")
                .replace("{ $sha }", sha()?)
                .replace("{ $test }", &test);
            let lines = runner_lines(&row.detail, &test);
            evidence = Some(test);
            (text + &lines, Some("Todo"))
        }
        Outcome::NeedsDetails | Outcome::NotReproduced => {
            let missing = row
                .missing
                .iter()
                .take(5)
                .filter_map(|s| slot(s, 60))
                .collect::<Vec<_>>()
                .join(", ");
            let items = slot(
                edit.unwrap_or(if missing.is_empty() {
                    word("steps")
                } else {
                    &missing
                }),
                300,
            )?;
            let template = if outcome == Outcome::NeedsDetails {
                word("details").to_string()
            } else {
                word("unconfirmed").replace("{ $sha }", sha()?)
            };
            let text = template.replace("{ $items }", &items);
            evidence = Some(items);
            (text, None)
        }
        Outcome::Fits => {
            let reason = slot(edit.unwrap_or(&row.detail), 300)?;
            let text = word("fits").replace("{ $reason }", &reason);
            evidence = Some(reason);
            (text, Some("Todo"))
        }
        Outcome::NoFit if edit.is_none() => (word("outside").to_string(), Some("Not planned")),
        _ => return None,
    };
    let marker = format!(
        "<!-- notchling:verify:{}:{}:{} -->",
        row.number,
        row.issue_hash,
        outcome.as_str()
    );
    let signature = word("signature")
        .replace("{ $login }", login)
        .replace("{ $owner }", repo.owner());
    let body = format!("{text}\n\n{signature}\n{marker}");
    check_text(&body).ok()?;
    Some(Draft {
        body,
        marker,
        slot: evidence,
        duplicate,
        status: status.map(str::to_owned),
    })
}

#[cfg(test)]
#[path = "verify_post_tests.rs"]
mod tests;
