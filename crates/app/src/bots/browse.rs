use notchling_kit::Ink;
use notchling_locale as t;

use super::assistant::{assistant, Personal, PersonalKey, ASSISTANT};
use super::assistant_page::status_ink;
use super::model::{project_dot, Board, BotRow, ProjectCard};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Work,
    Personal(Option<PersonalKey>),
    Project { project: String, bot: String },
}

impl Selection {
    pub fn project<'a>(&self, board: &'a Board) -> Option<(&'a ProjectCard, &'a BotRow)> {
        let Self::Project { project, bot } = self else {
            return None;
        };
        let card = board
            .active
            .iter()
            .chain(&board.quiet)
            .find(|p| p.name == *project)?;
        Some((card, card.bots.iter().find(|b| b.bot == *bot)?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Personal,
    Active,
    Quiet,
}

pub struct Entry {
    pub selection: Selection,
    pub group: Group,
    pub title: String,
    pub subtitle: String,
    pub ink: Ink,
}

pub fn entries(board: Option<&Board>, personal: &Personal, query: &str) -> Vec<Entry> {
    let query = query.to_lowercase();
    let matches = |fields: &[&str]| {
        query
            .split_whitespace()
            .all(|word| fields.iter().any(|s| s.to_lowercase().contains(word)))
    };
    let mut entries = Vec::new();
    if assistant(personal).is_none() && matches(&[t::bots::assistant_title(), ASSISTANT]) {
        entries.push(Entry {
            selection: Selection::Personal(None),
            group: Group::Personal,
            title: t::bots::assistant_title().into(),
            subtitle: t::bots::assistant_install().into(),
            ink: Ink::TextFaint,
        });
    }
    for bot in &personal.bots {
        if !matches(&[&bot.name, &bot.role, &bot.bot, &bot.organization]) {
            continue;
        }
        entries.push(Entry {
            selection: Selection::Personal(Some(bot.key())),
            group: Group::Personal,
            title: bot.name.clone(),
            subtitle: if let Some(line) = &bot.runs_on {
                line.clone()
            } else if bot.role.is_empty() {
                bot.organization.clone()
            } else {
                bot.role.clone()
            },
            ink: if !bot.paused && personal.working.contains(&bot.key()) {
                Ink::Working
            } else {
                status_ink(bot.paused, &[])
            },
        });
    }
    let Some(board) = board else { return entries };
    for (group, projects) in [(Group::Active, &board.active), (Group::Quiet, &board.quiet)] {
        for project in projects {
            for bot in &project.bots {
                if !matches(&[
                    &project.name,
                    &bot.bot,
                    project.organization.as_deref().unwrap_or_default(),
                ]) {
                    continue;
                }
                entries.push(Entry {
                    selection: Selection::Project {
                        project: project.name.clone(),
                        bot: bot.bot.clone(),
                    },
                    group,
                    title: bot.bot.clone(),
                    subtitle: project.name.clone(),
                    ink: if bot.paused || bot.level == "off" || !board.on {
                        Ink::TextFaint
                    } else if project.runs.is_empty()
                        && project.waiting == 0
                        && project.parked.is_empty()
                    {
                        Ink::Done
                    } else {
                        project_dot(project)
                    },
                });
            }
        }
    }
    entries
}
