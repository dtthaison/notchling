use super::{
    failed, feature_word, features_of, gh_reason, grant_url, missing_json, org_of, GithubAppOps,
};
use notchling_engine::github::needs::{Access, Feature, ALL};
use notchling_engine::github::repos::{self, Listing};
use notchling_engine::github::{installs, manifest, Repo};
use notchling_local_api::ApiError;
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

impl GithubAppOps {
    fn linked(&self, org: &str) -> Result<notchling_engine::organizations::GithubApp, ApiError> {
        self.app(org)?
            .ok_or_else(|| failed("This organization has no bot.").with_reason("no_app"))
    }

    pub(super) fn repos(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let app = self.linked(org)?;
        let jwt = self.jwt_for(&app.app_id, org, &app.key_entry)?;
        let found = manifest::installations(self.transport.as_ref(), &jwt).map_err(|e| {
            failed("GitHub didn't list the App's installations.").with_reason(gh_reason(&e))
        })?;
        let mut installations = Vec::new();
        for item in found.iter().filter(|i| !i.suspended) {
            let listing = repos::list(self.transport.as_ref(), &jwt, item.id).map_err(|e| {
                failed("GitHub didn't list the repositories the App reaches.")
                    .with_reason(gh_reason(&e))
            })?;
            let mut row = listing_json(&listing);
            row["installationId"] = json!(item.id);
            row["account"] = json!(item.account);
            row["allRepos"] = json!(item.all_repos);
            installations.push(row);
        }
        Ok(json!({"org": org, "installations": installations}))
    }

    pub fn reaches(&self, org: &str, repo: &Repo) -> Result<(), ApiError> {
        let app = self.linked(org)?;
        let rows: Vec<installs::Row> = installs::rows(&self.data_dir, org)
            .into_iter()
            .filter(|r| !r.suspended && r.account.eq_ignore_ascii_case(repo.owner()))
            .collect();
        let not_reached = || {
            failed("The organization's GitHub App can't reach that repository.")
                .with_reason("not_reachable")
        };
        if rows.is_empty() {
            return Err(not_reached());
        }
        if rows.iter().any(|r| r.all_repos) {
            return Ok(());
        }
        let jwt = self.jwt_for(&app.app_id, org, &app.key_entry)?;
        for row in &rows {
            let listing =
                repos::list(self.transport.as_ref(), &jwt, row.installation_id).map_err(|e| {
                    failed("GitHub didn't list the repositories the App reaches.")
                        .with_reason(gh_reason(&e))
                })?;
            if repos::reaches(&listing, repo) {
                return Ok(());
            }
        }
        Err(not_reached())
    }

    pub(super) fn grants(&self, args: &Value) -> Result<Value, ApiError> {
        let org = org_of(args);
        let app = self.app(org)?;
        let enabled: Vec<Feature> = app.as_ref().map(features_of).unwrap_or_default();
        let grant = app.as_ref().and_then(grant_url);
        let rows = if app.is_some() {
            installs::rows(&self.data_dir, org)
        } else {
            Vec::new()
        };
        let features: Vec<Value> = ALL
            .into_iter()
            .map(|feature| {
                let per: Vec<Value> = rows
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
                let ok = !rows.is_empty()
                    && rows.iter().all(|r| {
                        r.suspended
                            || installs::missing_for(r, &[feature])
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
            "features": features,
        }))
    }
}
