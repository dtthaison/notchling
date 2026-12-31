use crate::bots_publish::KEY_NAME;
use crate::bots_publish_config::{app_id, app_login};
use crate::github_watch::read::Grants;
use notchling_engine::organizations::github_app::{valid_login, valid_slug};
use notchling_engine::organizations::{GithubApp, Organizations};
use notchling_work::bots::BotStore;
use notchling_work::github::installs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRef {
    pub id: String,
    pub key: String,
}

struct OrgApp {
    org: String,
    app: Option<GithubApp>,
    forgotten: bool,
}

fn org_app(orgs: &Organizations, home: &Path, root: &Path) -> OrgApp {
    let view = orgs.view();
    let found = view.folder_here(root, home);
    let org = view.document().find(&found.organization);
    OrgApp {
        app: org.and_then(|o| o.github_app.clone()),
        forgotten: org.is_some_and(|o| o.github_app_forgotten()),
        org: found.organization,
    }
}

pub fn organization_of(orgs: &Organizations, home: &Path, root: &Path) -> String {
    org_app(orgs, home, root).org
}

pub fn saved_grants(
    store: Arc<BotStore>,
    data_dir: &Path,
    home: PathBuf,
    names: &'static [&'static str],
) -> Grants {
    let orgs = Organizations::new(data_dir).with_home(&home);
    let data_dir = data_dir.to_path_buf();
    Arc::new(move |project| {
        let Some(row) = store.project_repo(project).ok().flatten() else {
            return Vec::new();
        };
        let org = organization_of(&orgs, &home, Path::new(&row.root));
        let owner = row.repo.split('/').next().unwrap_or_default();
        installs::reads_granted(&installs::rows(&data_dir, &org), owner, names)
    })
}

pub fn slug_of(login: &str) -> Option<String> {
    let slug = login.strip_suffix("[bot]").unwrap_or(login);
    valid_slug(slug).then(|| slug.to_string())
}

pub fn app_for(orgs: &Organizations, home: &Path, root: &Path, repo: &str) -> Option<AppRef> {
    let found = org_app(orgs, home, root);
    if let Some(app) = found.app {
        return Some(AppRef {
            id: app.app_id,
            key: app.key_entry,
        });
    }
    if found.forgotten {
        return None;
    }
    app_id(root, repo).map(|id| AppRef {
        id,
        key: KEY_NAME.to_string(),
    })
}

pub fn login_for(orgs: &Organizations, home: &Path, root: &Path) -> Option<String> {
    let found = org_app(orgs, home, root);
    if let Some(app) = found.app {
        return app.login.filter(|l| valid_login(l));
    }
    if found.forgotten {
        return None;
    }
    app_login(root).filter(|l| valid_login(l))
}

pub fn migrate(
    orgs: &Organizations,
    home: &Path,
    projects: &[(String, String)],
    has_key: &dyn Fn(&str) -> bool,
    now_ms: i64,
) -> Vec<String> {
    let mut done = Vec::new();
    for (root, repo) in projects {
        let root = Path::new(root);
        let Some(id) = app_id(root, repo) else {
            continue;
        };
        let OrgApp {
            org,
            app,
            forgotten,
        } = org_app(orgs, home, root);
        if app.is_some() || forgotten || done.contains(&org) || !has_key(&org) {
            continue;
        }
        let mut next = GithubApp::existing(&id, KEY_NAME, now_ms);
        next.login = app_login(root).filter(|l| valid_login(l));
        next.slug = next.login.as_deref().and_then(slug_of);
        if orgs.set_github_app(&org, Some(next)).is_ok() {
            done.push(org);
        }
    }
    done
}

#[cfg(test)]
#[path = "app_wiring_tests.rs"]
mod tests;
