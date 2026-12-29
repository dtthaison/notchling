use crate::acting_ops::{now_ms, Room};
use crate::cluster_forward::PromptFollowers;
use notchling_local_api::ServerHandle;
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct LateRoom(
    Mutex<Option<ServerHandle>>,
    PromptFollowers,
    crate::switches::TurnedOff,
);

impl LateRoom {
    pub fn set(&self, handle: ServerHandle) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(handle);
        }
    }

    pub fn release(&self) {
        let handle = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(handle);
        self.1.detach();
    }

    fn handle(&self) -> Option<ServerHandle> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Room for LateRoom {
    fn publish(&self, topic: &str, event: &str, data: &Value) {
        self.2.note(event, data);
        if let Some(handle) = self.handle() {
            handle.publish(topic, event, data);
        }
        self.1.relay(now_ms(), topic, event, data);
    }

    fn publish_to(&self, owner: &str, topic: &str, event: &str, data: &Value) {
        if let Some(handle) = self.handle() {
            handle.publish_to(owner, topic, event, data);
        }
    }

    fn publish_by_tier(&self, topic: &str, event: &str, app: &Value, agents: &Value) {
        self.2.note(event, app);
        if let Some(handle) = self.handle() {
            handle.publish_by_tier(topic, event, app, agents);
        }
        self.1.relay(now_ms(), topic, event, agents);
    }

    fn turned_off(&self) -> Vec<String> {
        self.2.names()
    }

    fn can_answer(&self) -> bool {
        self.handle().is_some_and(|h| h.app_attached())
    }

    fn can_follow(&self, topic: &str) -> bool {
        self.handle().is_some_and(|h| h.app_following(topic))
    }

    fn followed(&self, topic: &str) -> bool {
        self.handle().is_some_and(|h| h.followed(topic))
    }

    fn can_answer_prompts(&self) -> bool {
        self.can_answer() || self.1.active(now_ms())
    }

    fn attach_prompt_push(&self, push: Arc<dyn crate::cluster_forward::PromptPush>) {
        self.1.attach(push);
    }

    fn follow_prompts(&self, node: &str, lease_ms: u64) {
        self.1.follow(
            node,
            now_ms().saturating_add(i64::try_from(lease_ms).unwrap_or(0)),
        );
    }
}
