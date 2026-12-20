use super::{failed, feature_word, features_of, gh_reason, grant_url, missing_json, GithubAppOps};
use notchling_engine::github::installs::{self, Row};
use notchling_engine::github::needs::{Access, Feature, ALL};
use notchling_engine::github::repos::{self, Listing};
use notchling_engine::github::{manifest, Repo};
use notchling_local_api::{ApiError, Caller};
use notchling_locale as t;
use serde_json::{json, Map, Value};

fn needs_json(feature: Feature) -> Value {
    let mut out = Map::new();
    for name in feature.reads() {
        out.insert((*name).to_string(), json!(Access::Read.name()));
    }
    for name in feature.writes() {
        out.insert((*name).to_string(), json!(Access::Write.name()));
    }
    Value::Object(out)
}

fn listing_json(listing: &Listing) -> Value {
    json!({
        "repos": listing.repos.iter().map(|r| json!({
            "repo": r.repo.full(),
            "private": r.private,
            "archived": r.archived,
            "defaultBranch": r.default_branch,
        })).collect::<Vec<_>>(),
        "truncated": listing.truncated,
    })
}

const REPOS_PAGE: usize = 25;
const GRANTS_PAGE: usize = 50;
const MAX_PAGE: usize = 100;
const BUDGET: usize = 512 * 1024;

fn page_of(args: &Value, default: usize) -> Result<(u64, usize), ApiError> {
    let number = |key: &str| -> Result<Option<u64>, ApiError> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value
                .as_u64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                .map(Some)
                .ok_or_else(|| {
                    ApiError::bad_request(t::github::app_bad_page()).with_reason("bad_page")
                }),
        }
    };
    Ok((
        number("cursor")?.unwrap_or(0),
        (number("limit")?.unwrap_or(default as u64) as usize).clamp(1, MAX_PAGE),
    ))
}

impl GithubAppOps {
    fn linked(&self, org: &str) -> Result<notchling_engine::organizations::GithubApp, ApiError> {
        self.app(org)?
            .ok_or_else(|| failed("This organization has no bot.").with_reason("no_app"))
    }

    pub(super) fn repos(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (cursor, limit) = page_of(args, REPOS_PAGE)?;
        let org = self.org_for(caller, args)?;
        let org = org.as_str();
        let app = self.linked(org)?;
        let jwt = self.jwt_for(&app.app_id, org, &app.key_entry)?;
        let found = manifest::installations(self.transport.as_ref(), &jwt).map_err(|e| {
            failed("GitHub didn't list the App's installations.").with_reason(gh_reason(&e))
        })?;
        let mut active: Vec<_> = found.iter().filter(|i| !i.suspended).collect();
        active.sort_by_key(|i| i.id);
        let after = active.partition_point(|i| i.id <= cursor);
        let mut installations = Vec::new();
        let mut size = 0;
        let mut next = None;
        for item in active.iter().skip(after) {
            if installations.len() >= limit || (size > BUDGET && !installations.is_empty()) {
                next = installations
                    .last()
                    .and_then(|row: &Value| row["installationId"].as_u64());
                break;
            }
            let listing = repos::list(self.transport.as_ref(), &jwt, item.id).map_err(|e| {
                failed("GitHub didn't list the repositories the App reaches.")
                    .with_reason(gh_reason(&e))
            })?;
            let mut row = listing_json(&listing);
            row["installationId"] = json!(item.id);
            row["account"] = json!(item.account);
            row["allRepos"] = json!(item.all_repos);
            size += row.to_string().len();
            installations.push(row);
        }
        Ok(
            json!({"org": org, "installations": installations, "total": active.len(),
            "next": next}),
        )
    }

    pub fn reaches(&self, org: &str, repo: &Repo) -> Result<repos::Found, ApiError> {
        let app = self.linked(org)?;
        let jwt = self.jwt_for(&app.app_id, org, &app.key_entry)?;
        let not_reached = || {
            failed("The organization's GitHub App can't reach that repository.")
                .with_reason("not_reachable")
        };
        let found = repos::installation_of(self.transport.as_ref(), &jwt, repo)
            .map_err(|e| {
                failed("GitHub didn't say whether the App reaches the repository.")
                    .with_reason(gh_reason(&e))
            })?
            .ok_or_else(not_reached)?;
        if found.suspended || !found.account.eq_ignore_ascii_case(repo.owner()) {
            return Err(not_reached());
        }
        Ok(found)
    }

    pub(super) fn grants(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (cursor, limit) = page_of(args, GRANTS_PAGE)?;
        let org = self.org_for(caller, args)?;
        let org = org.as_str();
        let app = self.app(org)?;
        let enabled: Vec<Feature> = app.as_ref().map(features_of).unwrap_or_default();
        let grant = app.as_ref().and_then(grant_url);
        let rows = if app.is_some() {
            installs::rows(&self.data_dir, org)
        } else {
            Vec::new()
        };
        let mut rows = rows;
        rows.sort_by_key(|r| r.installation_id);
        let start = rows.partition_point(|r| r.installation_id <= cursor);
        let end = rows.len().min(start.saturating_add(limit));
        let next = (end < rows.len()).then(|| rows[end - 1].installation_id);
        let page = &rows[start..end];
        let features: Vec<Value> = ALL
            .into_iter()
            .map(|feature| {
                let per: Vec<Value> = page
                    .iter()
                    .map(|row| {
                        let gaps: Vec<Value> = installs::missing_for(row, &[feature])
                            .iter()
                            .filter(|g| g.feature == feature)
                            .map(|g| missing_json(g, &grant))
                            .collect();
                        json!({
                            "installationId": row.installation_id,
                            "account": row.account,
                            "suspended": row.suspended,
                            "missing": gaps,
                        })
                    })
                    .collect();
                let active: Vec<&Row> = rows.iter().filter(|r| !r.suspended).collect();
                let ok = !active.is_empty()
                    && active.iter().all(|r| {
                        installs::missing_for(r, &[feature])
                            .iter()
                            .all(|g| g.feature != feature)
                    });
                json!({
                    "feature": feature.id(),
                    "label": feature_word(feature),
                    "enabled": enabled.contains(&feature),
                    "needs": needs_json(feature),
                    "ok": ok,
                    "installations": per,
                })
            })
            .collect();
        Ok(json!({
            "org": org,
            "app": app.is_some(),
            "permissionsUrl": grant,
            "total": rows.len(),
            "next": next,
            "features": features,
        }))
    }
}
