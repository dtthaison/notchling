use crate::bots_publish::KEY_NAME;
use crate::bots_publish_config::{app_id, app_login};
use notchling_engine::organizations::github_app::valid_login;
use notchling_engine::organizations::{GithubApp, Organizations};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRef {
    pub id: String,
    pub key: String,
}

fn org_app(orgs: &Organizations, home: &Path, root: &Path) -> (String, Option<GithubApp>) {
    let view = orgs.view();
    let found = view.folder_here(root, home);
    let app = view
        .document()
        .find(&found.organization)
        .and_then(|o| o.github_app.clone());
    (found.organization, app)
}

pub fn app_for(orgs: &Organizations, home: &Path, root: &Path, repo: &str) -> Option<AppRef> {
    if let (_, Some(app)) = org_app(orgs, home, root) {
        return Some(AppRef {
            id: app.app_id,
            key: app.key_entry,
        });
    }
    app_id(root, repo).map(|id| AppRef {
        id,
        key: KEY_NAME.to_string(),
    })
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
        let (org, app) = org_app(orgs, home, root);
        if app.is_some() || done.contains(&org) || !has_key(&org) {
            continue;
        }
        let mut next = GithubApp::existing(&id, KEY_NAME, now_ms);
        next.login = app_login(root).filter(|l| valid_login(l));
        if orgs.set_github_app(&org, Some(next)).is_ok() {
            done.push(org);
        }
    }
    done
}

#[cfg(test)]
#[path = "github_app_wiring_tests.rs"]
mod tests;
