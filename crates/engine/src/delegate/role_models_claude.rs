use super::*;
use crate::delegate::review_loop::same_model;

const CLAUDE_REVIEWERS: [(&str, &str); 2] = [("opus", "high"), ("sonnet", "high")];

pub(super) fn is_review(role: &str) -> bool {
    covers("review", role) || role == "spec-check"
}

fn wrote(author: &str, model: &str) -> bool {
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

fn claude_reviewers(deps: &Deps) -> Vec<(String, String)> {
    let Some(file) = deps.settings_file() else {
        return Vec::new();
    };
    let profile = Profile::load(&file);
    if enabled_claude(deps).is_empty() || !profile.is_on(CatalogTool::Claude) {
        return Vec::new();
    }
    let mut reviewers: Vec<(String, String)> = profile
        .cell(ProfileRole::Review, CatalogTool::Claude)
        .and_then(|cell| Some((cell.model?, cell.effort)))
        .into_iter()
        .collect();
    for (model, effort) in CLAUDE_REVIEWERS {
        if !reviewers.iter().any(|(listed, _)| wrote(listed, model)) {
            reviewers.push((model.to_string(), effort.to_string()));
        }
    }
    reviewers
}

pub(super) enum Reviewer {
    Picked(Box<Cand>, Vec<String>),
    Passed(Vec<String>),
    Nobody,
}

pub(super) fn claude_review(
    role: &str,
    roles: &Roles,
    deps: &Deps,
    lives: &mut Lives,
    authors: &[String],
) -> Reviewer {
    let mut others = claude_reviewers(deps);
    if others.is_empty() {
        return Reviewer::Nobody;
    }
    others.retain(|(model, _)| !authors.iter().any(|author| wrote(author, model)));
    if others.is_empty() {
        return Reviewer::Passed(Vec::new());
    }
    let steps = others
        .iter()
        .map(|(model, effort)| (Tool::Claude, model.clone(), effort.clone()))
        .collect();
    let taken = Taken { picks: Vec::new() };
    match choose(role, steps, roles, deps, lives, &taken) {
        Ok((cand, mut notes)) if cand.verdict == Verdict::Room => {
            let second = others
                .iter()
                .map(|(model, _)| model)
                .find(|model| **model != cand.model)
                .filter(|_| authors.is_empty());
            notes.push(match second {
                Some(second) => {
                    crate::words::delegate::claude_reviews_or(&said(&cand.model), &said(second))
                }
                None => crate::words::delegate::claude_reviews().to_string(),
            });
            Reviewer::Picked(Box::new(cand), notes)
        }
        Ok((_, notes)) | Err(Some(notes)) => Reviewer::Passed(notes),
        Err(None) => Reviewer::Nobody,
    }
}
