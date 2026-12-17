use crate::checks_ops::ChecksOps;
use notchling_engine::bots::model::Level;
use notchling_engine::bots::BotStore;
use notchling_engine::checks::model::Scorecard;
use notchling_engine::checks::repo::{is_repo_key, main_root, repo_of};
use notchling_engine::checks::reviewer::{overlay, Inputs, Reviewer};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type ReviewerLookup = Arc<dyn Fn(&Path) -> Reviewer + Send + Sync>;
pub type BotsOn = Arc<dyn Fn() -> bool + Send + Sync>;

fn canon(path: &Path) -> String {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut text = real.display().to_string();
    let keep = text.trim_end_matches(['/', '\\']).len().max(1);
    text.truncate(keep);
    text
}

fn main_of(path: &Path) -> Option<String> {
    main_root(path).map(|main| canon(&main))
}

pub struct Place {
    own: String,
    main: Option<String>,
    slug: Option<String>,
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn inside(child: &str, parent: &str) -> bool {
    child
        .strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with(['/', '\\']))
}

impl Place {
    pub fn of(folder: &Path) -> Place {
        let folder = real(folder);
        let main = main_root(&folder);
        Place {
            own: canon(&folder),
            main: main.as_deref().map(canon),
            slug: main.as_deref().and_then(repo_of),
        }
    }

    fn holds(&self, path: &str) -> bool {
        let path = Path::new(path);
        if !path.is_absolute() {
            return false;
        }
        let path = real(path);
        let theirs = canon(&path);
        if theirs == self.own {
            return true;
        }
        let Some(main) = &self.main else {
            return false;
        };
        if main_of(&path).as_ref() != Some(main) {
            return false;
        }
        path.join(".git").exists() || inside(&self.own, &theirs)
    }

    fn same_repo(&self, slug: &str) -> bool {
        self.slug
            .as_deref()
            .is_some_and(|mine| !slug.is_empty() && mine.eq_ignore_ascii_case(slug))
    }
}

fn matches(store: &BotStore, place: &Place, project: &str) -> bool {
    if place.holds(project) || (is_repo_key(project) && place.same_repo(project)) {
        return true;
    }
    let Some(known) = store.project_repo(project).ok().flatten() else {
        return false;
    };
    (!known.root.is_empty() && place.holds(&known.root)) || place.same_repo(&known.repo)
}

fn rank(level: Level) -> usize {
    Level::ALL
        .iter()
        .position(|l| *l == level)
        .unwrap_or(usize::MAX)
}

pub fn reviewer_for(store: &BotStore, folder: &Path, bots_on: bool) -> Reviewer {
    let Ok(instances) = store.list_instances(None, None) else {
        return Reviewer::Unknown;
    };
    let place = Place::of(folder);
    let best = instances
        .into_iter()
        .filter(|i| i.bot == crate::bots_review::BOT && i.level != Level::Off)
        .filter(|i| matches(store, &place, &i.project))
        .map(|i| i.level)
        .min_by_key(|level| rank(*level));
    match best {
        None => Reviewer::None,
        Some(level) if bots_on => Reviewer::On(level),
        Some(level) => Reviewer::BotsOff(level),
    }
}

pub fn from_store(store: Arc<BotStore>, bots_on: BotsOn) -> ReviewerLookup {
    Arc::new(move |folder: &Path| reviewer_for(&store, folder, bots_on()))
}

impl ChecksOps {
    pub fn link_reviewer(&self, lookup: ReviewerLookup) {
        let _ = self.reviewer.set(lookup);
    }

    pub(crate) fn scan_inputs(&self, root: &Path) -> Inputs {
        Inputs::with(match self.reviewer.get() {
            Some(lookup) => lookup(root),
            None => Reviewer::Unknown,
        })
    }

    pub(crate) fn shown(&self, card: &Scorecard) -> Scorecard {
        overlay(card, &self.scan_inputs(Path::new(&card.project)))
    }
}

#[cfg(test)]
#[path = "checks_reviewer_tests.rs"]
mod checks_reviewer_tests;
