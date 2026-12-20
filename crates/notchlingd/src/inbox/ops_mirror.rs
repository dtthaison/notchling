use super::{localize, lock, InboxLink, InboxOps, Inner, Refusal, Tap};
use notchling_engine::cluster::NodeId;
use notchling_engine::inbox::{Change, Item, State};
use std::collections::HashSet;
use std::sync::Arc;

impl InboxOps {
    pub fn local_ids(&self) -> HashSet<String> {
        self.local_view().into_iter().map(|item| item.id).collect()
    }

    pub fn own_open(&self) -> Vec<Item> {
        lock(&self.inner)
            .book
            .items()
            .into_iter()
            .filter(|item| item.state == State::Open)
            .collect()
    }

    pub fn set_link(&self, link: Arc<dyn InboxLink>) {
        *lock(&self.link) = Some(link);
    }

    pub fn set_tap(&self, tap: Tap) {
        lock(&self.inner).tap = Some(tap);
    }

    fn machine_name_of(&self, owner: &NodeId) -> Option<String> {
        let link = lock(&self.link).clone()?;
        link.machine_name(owner)
    }

    pub fn mirror_changed(&self, owner: &NodeId, item: Item) -> Result<(), Refusal> {
        let name = self.machine_name_of(owner);
        let mut inner = lock(&self.inner);
        let changes = inner.mirrors.changed_named(owner, item, name)?;
        inner.publish(changes);
        Ok(())
    }

    pub fn mirror_removed(&self, owner: &NodeId, id: &str) -> Result<(), Refusal> {
        let mut inner = lock(&self.inner);
        let change = inner.mirrors.removed(owner, id)?;
        inner.publish(change.into_iter().collect());
        Ok(())
    }

    pub fn mirror_sync(&self, owner: &NodeId, open: Vec<Item>) -> Result<(), Refusal> {
        let name = self.machine_name_of(owner);
        let mut inner = lock(&self.inner);
        let changes = inner.mirrors.sync_named(owner, open, name)?;
        inner.publish(changes);
        Ok(())
    }

    pub fn keep_mirrors(&self, owners: &std::collections::BTreeSet<NodeId>) {
        let mut inner = lock(&self.inner);
        let changes = inner.mirrors.keep_owners(owners);
        inner.publish(changes);
    }

    pub fn clear_mirrors(&self) {
        let mut inner = lock(&self.inner);
        let changes = inner.mirrors.clear();
        inner.publish(changes);
    }

    pub fn show_remote(&self, changes: Vec<Change>) {
        lock(&self.inner).publish(changes);
    }
}

impl Inner {
    pub(super) fn tap_peers(&mut self, changes: &[Change]) {
        let mut shared = Vec::new();
        for change in changes {
            let goes = match change {
                Change::Raised(item) | Change::Updated(item) if item.stays_on_node() => {
                    self.kept_home.insert(item.id.clone());
                    false
                }
                Change::Raised(item) | Change::Updated(item) => {
                    self.kept_home.remove(&item.id);
                    true
                }
                Change::Removed(id) => !self.kept_home.remove(id),
            };
            if goes {
                shared.push(change.clone());
            }
        }
        if let (Some(tap), false) = (&self.tap, shared.is_empty()) {
            tap(shared);
        }
    }

    pub(super) fn reseat_home(&mut self) {
        self.kept_home = self
            .book
            .items()
            .into_iter()
            .filter(Item::stays_on_node)
            .map(|item| item.id)
            .collect();
    }
}

impl InboxOps {
    #[cfg(test)]
    pub(crate) fn kept_home(&self) -> usize {
        lock(&self.inner).kept_home.len()
    }

    pub(super) fn shown_from_peer(&self, full: &str, me: Option<&NodeId>) -> bool {
        if let Some(shown) = lock(&self.inner).mirrors.get(full) {
            return !shown.stays_on_node();
        }
        let (Some(me), Some((home, items))) = (me, lock(&self.last_home).clone()) else {
            return false;
        };
        localize(me, &home, items)
            .iter()
            .any(|item| item.id == full)
    }
}
