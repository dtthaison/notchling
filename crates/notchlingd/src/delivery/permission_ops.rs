use crate::delivery_train::merge_ops::{why, DeliveryMergeOps};
use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use crate::setup_cards::forbidden;
use notchling_engine::forge::permission::{Late, Permission};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::sync::Arc;

pub const USAGE: &str = "delivery.permission.* takes {\"project\": \"owner/repo\", \"name\": issues, comment, push, pr, merge or release}";

pub struct DeliveryPermissionOps {
    train: Arc<Train>,
    merge: Arc<DeliveryMergeOps>,
}

pub fn name_of(args: &Value) -> Result<Permission, ApiError> {
    args.get("name")
        .and_then(Value::as_str)
        .and_then(Permission::parse)
        .ok_or_else(|| ApiError::bad_request(USAGE.to_string()).with_reason("bad_value"))
}

impl DeliveryPermissionOps {
    pub fn new(train: Arc<Train>, merge: Arc<DeliveryMergeOps>) -> Arc<DeliveryPermissionOps> {
        Arc::new(DeliveryPermissionOps { train, merge })
    }

    fn entry(&self, project: &str, permission: Permission) -> Value {
        json!({
            "name": permission.key(),
            "on": self.train.permission_switch(project, permission).is_on(),
            "title": permission.title(),
            "detail": permission.detail(),
        })
    }

    fn list(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.merge.project_of(args)?;
        let all: Vec<Value> = Permission::ALL
            .into_iter()
            .map(|p| self.entry(&project, p))
            .collect();
        Ok(json!({"project": project, "permissions": all}))
    }

    fn on(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.merge.project_of(args)?;
        let permission = name_of(args)?;
        if permission == Permission::Merge {
            let missing = self.merge.missing(&project)?;
            if !missing.is_empty() {
                return Err(forbidden(
                    &notchling_locale::delivery::merge_switch_not_yet(&why(&missing)),
                    "conditions_missing",
                ));
            }
        }
        let changed = self
            .train
            .set_permission(&project, permission, true)
            .map_err(|e| forbidden(&e, "permissions_unreadable"))?;
        Ok(json!({"project": project, "name": permission.key(), "on": true, "changed": changed}))
    }

    fn off(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.merge.project_of(args)?;
        let permission = name_of(args)?;
        let changed = self
            .train
            .set_permission(&project, permission, false)
            .map_err(|e| forbidden(&e, "permissions_unreadable"))?;
        Ok(json!({"project": project, "name": permission.key(), "on": false, "changed": changed}))
    }
}

impl OpGroup for DeliveryPermissionOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_PERMISSION_LIST => Some(OpSpec::AGENT_READ),
            ops::DELIVERY_PERMISSION_OFF => Some(OpSpec::AGENT_ACTS),
            ops::DELIVERY_PERMISSION_ON => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_PERMISSION_LIST => self.list(args),
            ops::DELIVERY_PERMISSION_OFF => self.off(args),
            ops::DELIVERY_PERMISSION_ON => self.on(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

pub fn forge_gate() -> Arc<Late> {
    static GATE: std::sync::OnceLock<Arc<Late>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| Arc::new(Late::default())).clone()
}

pub(crate) fn gated_write_forge() -> Arc<dyn notchling_engine::forge::Forge> {
    Arc::new(notchling_engine::forge::permission::GatedForge::new(
        Arc::new(
            notchling_engine::forge::shared_over_runner(
                Arc::new(notchling_engine::machines::process::ProcessRunner),
                crate::bots_merge::WRITE_SECS,
            )
            .quiet(),
        ),
        forge_gate(),
    ))
}
