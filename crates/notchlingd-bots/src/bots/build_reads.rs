pub const PROOF_KIND: &str = "proof";

use crate::bots_build_gates::SpecView;
use crate::bots_ops::{bad, store_error, BotsOps};
use notchling_engine::forge::links;
use notchling_local_api::{ApiError, Caller};
use notchling_work::bots::machine::{Ask, Detail, State};
use notchling_work::bots::outputs::OutputQuery;
use notchling_work::bots::progress::progress_of;
use notchling_work::bots::proof::{ProofV1, PullRequest};
use notchling_work::bots::templates;
use notchling_work::bots::WorkItem;
use serde_json::Value;

impl BotsOps {
    pub fn saved_proof(&self, item: &str) -> Result<Option<ProofV1>, ApiError> {
        let Some(outputs) = self.outputs.get() else {
            return Ok(None);
        };
        let rows = self
            .store
            .outputs(&OutputQuery {
                item: Some(item.to_string()),
                kinds: vec![PROOF_KIND.to_string()],
                limit: 50,
                ..OutputQuery::default()
            })
            .map_err(store_error)?;
        let Some(row) = rows.iter().max_by_key(|r| r.n) else {
            return Ok(None);
        };
        let Ok(bytes) = outputs.read(&row.sha) else {
            return Ok(None);
        };
        Ok(serde_json::from_slice(&bytes).ok())
    }

    pub(crate) fn work_proof(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        let proof = self
            .saved_proof(&item.id)?
            .ok_or_else(|| bad("There is no proof for this item yet.").with_reason("no_proof"))?;
        serde_json::to_value(proof).map_err(|e| ApiError::internal(e.to_string()))
    }

    pub(crate) fn progress_json(&self, item: &WorkItem) -> Result<Option<Value>, ApiError> {
        let build = self.store.build_state(&item.id).map_err(store_error)?;
        let proof = self.saved_proof(&item.id)?;
        if build == Default::default() && proof.is_none() {
            return Ok(None);
        }
        let repo = self
            .store
            .project_repo(&item.project)
            .map_err(store_error)?
            .map(|m| m.repo);
        let pr = match (build.pr, repo) {
            (Some(number), Some(repo)) if number > 0 => Some(PullRequest {
                number: number as u64,
                url: links::pull_page(&repo, number as u64),
                draft: !matches!(item.state, State::WaitingForYou(Ask::Merge) | State::Done),
            }),
            _ => None,
        };
        let checks = proof.map(|p| p.checks).unwrap_or_default();
        let mut progress = progress_of(item, &build, pr, &checks);
        let checking = matches!(
            progress.detail,
            Some(Detail::Checking | Detail::CheckingRepro)
        );
        if checking && self.prepares_here(&item.id) {
            progress.detail = Some(Detail::Preparing);
        }
        Ok(serde_json::to_value(progress).ok())
    }
}

pub fn recipe_fits(recipe: &str, spec: Option<&str>) -> bool {
    let Some(view) = spec.and_then(SpecView::parse) else {
        return true;
    };
    if view.size != "S" {
        return false;
    }
    match recipe {
        templates::BUILD_BUG_RECIPE => view.kind == "bug",
        templates::BUILD_DOCS_RECIPE => view.kind == "docs",
        templates::BUILD_FEATURE_RECIPE => !matches!(view.kind.as_str(), "bug" | "docs"),
        _ => true,
    }
}
