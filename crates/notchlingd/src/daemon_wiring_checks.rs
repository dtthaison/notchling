use crate::checks_gate::GateLink;
use crate::checks_ops::ChecksOps;
use crate::daemon_wiring::Wired;
use crate::layout::Layout;
use std::sync::Arc;

impl Wired {
    pub(crate) fn checks_for(&self, layout: &Layout) -> Arc<ChecksOps> {
        let checks = ChecksOps::for_layout(layout);
        let acting = self.acting.clone();
        let peer = self.acting.clone();
        checks.link_gate(GateLink {
            acting: Arc::new(move || acting.is_on()),
            peer: Arc::new(move |pid, session| peer.started_by_session(pid, session)),
        });
        checks.link_inbox(self.inbox.clone());
        checks.link_claude_settings(layout.claude_dir.join("settings.json"));
        checks.link_tree(std::sync::Arc::new(crate::checks_gate_run::git_tree));
        checks.link_board(self.bridge.gate_board());
        checks.link_room(self.acting.room.clone());
        checks
    }
}
