use super::Ops;
use crate::bridge_ops::BridgeOps;
use crate::codex_ops::CodexOps;
use std::sync::Arc;

impl Ops {
    pub fn with_switch_asks(mut self, asks: Arc<crate::switch_asks::SwitchAsks>) -> Ops {
        self.switch_asks = Some(asks.clone());
        self.with_group(asks)
    }

    pub fn with_cluster_asks(mut self, asks: Arc<crate::cluster_asks::ClusterAsks>) -> Ops {
        self.cluster_asks = Some(asks.clone());
        self.with_group(asks)
    }

    pub fn with_session_asks(self, asks: Arc<crate::session_asks::SessionAsks>) -> Ops {
        self.with_group(asks)
    }

    pub fn with_bridge(mut self, bridge: Arc<BridgeOps>) -> Ops {
        self.bridge = Some(bridge);
        self.with_topics()
    }

    pub fn with_codex(mut self, codex: Arc<CodexOps>) -> Ops {
        self.codex = Some(codex);
        self.with_topics()
    }
}
