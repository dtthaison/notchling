use super::move_ops::{resolve_checked_account, resolve_target_raw};
use super::owner::OwnerRefusal;
use super::CodexOps;
use crate::acting_ops::{bad, text_arg};
use notchling_engine::accounts::ids::is_hex_id;
use notchling_engine::outbox::new_id;
use notchling_engine::providers::AccountProvider;
use notchling_engine::tools::codex::turn_lane::StartAccount;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale::chat;
use serde_json::Value;

const ACTIVE: &str = "active";

fn bad_why(why: &str, reason: &str) -> ApiError {
    bad(why).with_reason(reason)
}

fn forbidden(why: &str, reason: &str) -> ApiError {
    ApiError::new(ErrorCode::Forbidden, why).with_reason(reason)
}

fn failed(why: &str, reason: &str) -> ApiError {
    ApiError::new(ErrorCode::Failed, why).with_reason(reason)
}

fn owner_error(refusal: OwnerRefusal) -> ApiError {
    match refusal {
        OwnerRefusal::Unknown => {
            forbidden(chat::codex_start_unknown_organization(), "unknown_owner")
        }
        OwnerRefusal::Other => {
            forbidden(chat::codex_start_other_organization(), "other_organization")
        }
    }
}

impl CodexOps {
    pub fn start_account_info(
        &self,
        tool: notchling_engine::contract::Tool,
        account: &str,
    ) -> Option<(String, Option<String>)> {
        if tool != notchling_engine::contract::Tool::Codex || !is_hex_id(account, "acct-") {
            return None;
        }
        let lanes = self.store_lanes()?;
        let raw = resolve_target_raw(lanes, account).ok()?;
        let label = lanes.account_label(&raw);
        let org = lanes.account_org(&raw, &self.setup.home);
        Some((label, org))
    }

    pub(super) fn check_draft_account(
        &self,
        folder: &str,
        args: &Value,
        draft: Option<String>,
    ) -> Result<Option<StartAccount>, ApiError> {
        let Some(raw_value) = args.get("account") else {
            return Ok(None);
        };
        if raw_value.is_null() {
            return Ok(None);
        }
        let account = text_arg(args, "account")
            .map_err(|_| bad_why("account is an acct-... id or active", "usage"))?;
        if account == ACTIVE {
            if let Some(lanes) = self.store_lanes() {
                let state = lanes.store().state();
                if let Some(active_raw) = state.active_id.as_deref() {
                    let active_org = lanes.account_org(active_raw, &self.setup.home);
                    lanes
                        .check_folder_account(&self.setup.home, folder, active_org.as_deref(), true)
                        .map_err(owner_error)?;
                }
            }
            return Ok(None);
        }
        if !is_hex_id(account, "acct-") {
            return Err(bad_why("account is an acct-... id or active", "usage"));
        }
        let lanes = self
            .store_lanes()
            .ok_or_else(|| failed(chat::codex_account_unavailable(), "unavailable"))?;
        if !lanes.supported() {
            return Err(failed(chat::codex_move_unsupported(), "unsupported"));
        }
        let (raw, opaque, _) = resolve_checked_account(lanes, account)?;
        let org = lanes.account_org(&raw, &self.setup.home);
        lanes
            .check_folder_account(&self.setup.home, folder, org.as_deref(), false)
            .map_err(owner_error)?;
        Ok(Some(StartAccount {
            pending_id: new_id(),
            draft,
            account_id: raw,
            slug: opaque,
            organization: org,
            folder: folder.to_string(),
        }))
    }
}
