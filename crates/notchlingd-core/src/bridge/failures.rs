use crate::agy_ops::CHANNEL_WHY;
use notchling_engine::bridge::wire::BridgeFailure;
use notchling_local_api::{ApiError, ErrorCode};

pub fn failure(e: ApiError) -> BridgeFailure {
    match e.code {
        ErrorCode::Internal => BridgeFailure::internal(e.message),
        ErrorCode::Failed => BridgeFailure::not_reachable(e.message),
        _ => BridgeFailure::invalid(e.message),
    }
}

pub fn send_failure(e: ApiError) -> BridgeFailure {
    let channel = e.data.as_ref().and_then(|d| d["why"].as_str()) == Some(CHANNEL_WHY);
    if channel {
        return BridgeFailure::view_only(e.message);
    }
    failure(e)
}
