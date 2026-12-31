use super::*;
use crate::delegate::review_loop::same_model;
use crate::delegate::{agent_roles, agent_target};
use crate::words::delegate as words;

const OPUS: &str = "opus";
const SONNET: &str = "sonnet";
const CLAUDE_REVIEWERS: [(&str, &str); 2] = [(OPUS, "high"), (SONNET, "high")];
const OPUS_FIRST: [&str; 2] = ["review-final", "review-secrets"];

pub(super) fn is_review(role: &str) -> bool {
    covers("review", role) || role == "spec-check"
}

pub(super) fn has_agent_pick(role: &str, deps: &Deps) -> bool {
    agent_roles::for_role(deps.catalog_file.as_deref(), role).is_some_and(|pick| {
        let file = agent_target::endpoints_file(deps);
        agent_target::endpoint_known(file.as_deref(), &pick.endpoint)
    })
}

pub(super) fn reviewers(role: &str, deps: &Deps) -> Vec<(String, String)> {
    claude_reviewers(role, deps).map_or_else(|_| Vec::new(), |found| found.listed)
}

pub(super) fn marked(deps: &Deps) -> Option<String> {
    let profile = Profile::load(&deps.settings_file()?);
    profile
        .cell(ProfileRole::Review, CatalogTool::Claude)?
        .model
}

pub(super) fn wrote(author: &str, model: &str) -> bool {
    let author = author.trim().to_lowercase();
    let model = model.trim().to_lowercase();
    let part_of = |name: &str, id: &str| id.split('-').any(|part| part == name);
    same_model(&model, &author) || part_of(&model, &author) || part_of(&author, &model)
}

fn said(model: &str) -> String {
    let mut letters = model.chars();
    match letters.next() {
        Some(first) if !model.contains('-') => first.to_uppercase().chain(letters).collect(),
        _ => model.to_string(),
    }
}

struct Reviewers {
    listed: Vec<(String, String)>,
    moved_up: Option<(String, String)>,
}

fn claude_reviewers(role: &str, deps: &Deps) -> Result<Reviewers, &'static str> {
    let Some(file) = deps.settings_file() else {
        return Err(words::review_switch_on());
    };
    if enabled_claude(deps).is_empty() {
        return Err(words::review_switch_on());
    }
    let profile = Profile::load(&file);
    if !profile.is_on(CatalogTool::Claude) {
        return Err(words::review_cost_off());
    }
    let cell = |of: ProfileRole| {
        profile
            .cell(of, CatalogTool::Claude)
            .and_then(|cell| Some((cell.model?, cell.effort)))
    };
    let review = cell(ProfileRole::Review);
    let opus_first = OPUS_FIRST.contains(&role);
    let other_than_writer = review
        .as_ref()
        .filter(|_| !opus_first)
        .zip(cell(ProfileRole::Code))
        .filter(|((reviews, _), (writes, _))| wrote(writes, reviews))
        .map(|(_, (writes, _))| {
            let other = if wrote(&writes, OPUS) { SONNET } else { OPUS };
            let note = words::claude_reviews_not_writer(&said(&writes), &said(other));
            (other.to_string(), note)
        });
    let first = if opus_first {
        Some(OPUS)
    } else {
        other_than_writer.as_ref().map(|(model, _)| model.as_str())
    }
    .map(|model| (model.to_string(), "high".to_string()));
    let defaults = CLAUDE_REVIEWERS
        .iter()
        .map(|(model, effort)| (model.to_string(), effort.to_string()));
    let mut listed: Vec<(String, String)> = Vec::new();
    for (model, effort) in first.into_iter().chain(review).chain(defaults) {
        if !listed.iter().any(|(had, _)| wrote(had, &model)) {
            listed.push((model, effort));
        }
    }
    let moved_up = if opus_first {
        keep_off_writers(&mut listed, cell(ProfileRole::Code), cell(ProfileRole::Fix))
    } else {
        other_than_writer
    };
    Ok(Reviewers { listed, moved_up })
}

fn keep_off_writers(
    listed: &mut [(String, String)],
    code: Option<(String, String)>,
    fix: Option<(String, String)>,
) -> Option<(String, String)> {
    let writes = |cell: &Option<(String, String)>, model: &str| {
        cell.as_ref().is_some_and(|(by, _)| wrote(by, model))
    };
    let writing = |model: &str| match model {
        _ if writes(&code, model) => 2,
        _ if writes(&fix, model) => 1,
        _ => 0,
    };
    listed.sort_by_key(|(model, _)| writing(model));
    let (first, _) = listed.first()?;
    let note = if wrote(first, OPUS) {
        words::claude_reviews_final().to_string()
    } else {
        words::claude_reviews_not_writer(&said(OPUS), &said(first))
    };
    Some((first.clone(), note))
}

pub(super) enum Reviewer {
    Picked(Box<Cand>, Vec<String>),
    Passed(Vec<String>, Option<&'static str>),
}

pub(super) fn claude_review(
    role: &str,
    roles: &Roles,
    deps: &Deps,
    lives: &mut Lives,
    authors: &[String],
) -> Reviewer {
    let Reviewers {
        mut listed,
        moved_up,
    } = match claude_reviewers(role, deps) {
        Ok(reviewers) => reviewers,
        Err(why) => return Reviewer::Passed(Vec::new(), Some(why)),
    };
    listed.retain(|(model, _)| !authors.iter().any(|author| wrote(author, model)));
    if listed.is_empty() {
        return Reviewer::Passed(Vec::new(), Some(words::review_all_wrote()));
    }
    let steps = listed
        .iter()
        .map(|(model, effort)| (Tool::Claude, model.clone(), effort.clone()))
        .collect();
    let taken = Taken { picks: Vec::new() };
    match choose(role, steps, roles, deps, lives, &taken) {
        Ok((cand, mut notes)) if cand.verdict == Verdict::Room => {
            let second = listed
                .iter()
                .map(|(model, _)| model)
                .find(|model| **model != cand.model)
                .filter(|_| authors.is_empty());
            notes.push(match second {
                Some(second) => words::claude_reviews_or(&said(&cand.model), &said(second)),
                None => words::claude_reviews().to_string(),
            });
            notes.extend(
                moved_up
                    .filter(|(model, _)| cand.model == *model)
                    .map(|(_, note)| note),
            );
            Reviewer::Picked(Box::new(cand), notes)
        }
        Ok((_, notes)) | Err(Some(notes)) => Reviewer::Passed(notes, None),
        Err(None) => Reviewer::Passed(Vec::new(), Some(words::review_switch_on())),
    }
}
