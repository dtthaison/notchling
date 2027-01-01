use super::issue_form::marker;
use super::proof::{CheckPart, ProofCheck, ProofV1};
use super::publish::Failure;
use notchling_locale as t;
use regex::{Captures, Regex};
use std::sync::LazyLock;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

pub const BODY_MAX: usize = 60_000;
const BRANCH_SLUG_MAX: usize = 40;
const EXCUSED_NAMED: usize = 10;
const ZWJ: &str = "\u{200d}";
const WORDS: &str = include_str!("../../../../locales/en/mac/bots-publish.ftl");

pub fn word(key: &str) -> &str {
    WORDS
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .find_map(|(name, text)| (name == key).then_some(text))
        .unwrap_or_default()
}

static MENTION: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"@([A-Za-z0-9_])").ok());
static CLOSE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
    r"(?i)\b(closes?|closed|fix(?:es|ed)?|resolves?|resolved)([\s:*_\[(]*(?:(?:[a-z\d_.-]+/[a-z\d_.-]+)?#\d+|https?://github\.com/[a-z\d_.-]+/[a-z\d_.-]+/(?:issues|pull)/\d+))"
).ok()
});
static SECRET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
    r"(?i)-----BEGIN [A-Z0-9 ]*PRIVATE KEY[A-Z0-9 ]*-----|(?:gh[pousr]_|github_pat_|sk-ant-|xox[baprs]-)[a-z0-9_-]{8,}|\beyJ[a-z0-9_-]+\.[a-z0-9_-]+\.[a-z0-9_-]+"
).ok()
});

pub fn plain_id(text: &str) -> bool {
    (1..=128).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn valid_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn valid_branch(branch: &str, issue: u64) -> bool {
    if issue == 0 {
        return false;
    }
    let prefix = format!("agent/{issue}-");
    branch.strip_prefix(&prefix).is_some_and(|slug| {
        (1..=60).contains(&slug.len())
            && slug.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            })
    })
}

pub fn branch_name(issue: u64, title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(BRANCH_SLUG_MAX);
    match slug.trim_end_matches('-') {
        "" => format!("agent/{issue}-issue"),
        slug => format!("agent/{issue}-{slug}"),
    }
}

pub fn check_names(branch: &str, issue: u64, issue_title: &str) -> Result<(), Failure> {
    if !valid_branch(branch, issue) {
        return Err(Failure::Refused("bad_branch"));
    }
    title(issue_title).map(|_| ())
}

pub fn valid_base(base: &str) -> bool {
    (1..=100).contains(&base.len())
        && !base.contains("..")
        && !base.ends_with('.')
        && base.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(".lock")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

fn model_ok(model: &str) -> bool {
    (1..=64).contains(&model.len())
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
}

pub fn check_text(text: &str) -> Result<(), Failure> {
    if text.len() > BODY_MAX || text.contains('\0') {
        return Err(Failure::Refused("bad_body"));
    }
    if SECRET.as_ref().is_none_or(|re| re.is_match(text)) {
        return Err(Failure::Refused("secret_in_body"));
    }
    Ok(())
}

pub fn supplied(text: &str) -> Result<String, Failure> {
    check_text(text)?;
    if text.to_ascii_lowercase().contains("<!-- notchling:") {
        return Err(Failure::Refused("bad_body"));
    }
    Ok(neutralize(text))
}

pub fn title(text: &str) -> Result<String, Failure> {
    let text = text.trim();
    if text.is_empty()
        || text.chars().count() > 256
        || text.chars().any(|c| {
            matches!(
                c.general_category(),
                GeneralCategory::Control
                    | GeneralCategory::Format
                    | GeneralCategory::LineSeparator
                    | GeneralCategory::ParagraphSeparator
            )
        })
    {
        return Err(Failure::Refused("bad_title"));
    }
    supplied(text)
}

fn neutralize(text: &str) -> String {
    let Some(mentions) = MENTION.as_ref() else {
        return String::new();
    };
    let Some(closing) = CLOSE.as_ref() else {
        return String::new();
    };
    let text = mentions.replace_all(text, concat!("@", "\u{200d}", "${1}"));
    closing
        .replace_all(&text, |m: &Captures<'_>| {
            let keyword = &m[1];
            format!("{}{ZWJ}{}{}", &keyword[..1], &keyword[1..], &m[2])
        })
        .into_owned()
}

fn part_line(part: &CheckPart, node: &str) -> String {
    let mut line = match part.crates.len() {
        0 => t::bots::publish_part_none(node),
        count => t::bots::publish_part(count, node),
    };
    if !part.all && !part.crates.is_empty() {
        line.push(' ');
        line.push_str(t::bots::publish_part_others());
    }
    if part.wide {
        line.push(' ');
        line.push_str(t::bots::publish_part_wide());
    }
    line
}

fn first_of(names: &[String]) -> String {
    let mut named = names[..names.len().min(EXCUSED_NAMED)].join(", ");
    if names.len() > EXCUSED_NAMED {
        named.push_str(", …");
    }
    named
}

pub fn check_lines(check: &ProofCheck) -> Vec<String> {
    let (excused, again) = (&check.excused, &check.again);
    let part = check.part.iter().map(|part| part_line(part, &check.node));
    let mut lines: Vec<String> = part.collect();
    if !excused.is_empty() {
        lines.push(t::bots::publish_excused(excused.len(), &first_of(excused)));
    }
    if !again.is_empty() {
        lines.push(t::bots::publish_again(again.len(), &first_of(again)));
    }
    lines
}

pub fn draft_body(proof: &ProofV1, summary: Option<&str>) -> Result<String, Failure> {
    if !plain_id(&proof.item)
        || proof.issue == 0
        || !valid_sha(&proof.base)
        || !valid_sha(&proof.head)
        || !model_ok(&proof.writer.model)
    {
        return Err(Failure::Refused("bad_proof"));
    }
    let mut body = word("bots-publish-proof").to_string();
    for line in proof.checks.iter().flat_map(check_lines) {
        body.push_str("\n\n");
        body.push_str(&supplied(&line)?);
    }
    let mut shown = proof.clone();
    for check in &mut shown.checks {
        check.again.truncate(EXCUSED_NAMED);
        check.excused.truncate(EXCUSED_NAMED);
    }
    let value = serde_json::to_string_pretty(&shown).map_err(|_| Failure::Refused("bad_proof"))?;
    body.push_str(&format!(
        "\n\n\x60\x60\x60json\n{}\n\x60\x60\x60",
        supplied(&value)?.replace('`', "\\u0060")
    ));
    if let Some(summary) = summary {
        let text = supplied(summary)?;
        let text: String = text
            .chars()
            .take(2000)
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        body.push_str(&format!(
            "\n\n{}\n\n\x60\x60\x60text\n{}\n\x60\x60\x60",
            word("bots-publish-summary"),
            text.replace('`', "ˋ")
        ));
    }
    body.push_str(&format!(
        "\n\n{}\n\nRefs #{}\nAgent-Model: {}\n",
        marker(&proof.item),
        proof.issue,
        proof.writer.model
    ));
    check_text(&body)?;
    Ok(body)
}
