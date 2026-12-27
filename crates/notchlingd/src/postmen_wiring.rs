use crate::acting_ops::ActingOps;
use crate::agy_ops::AgyOps;
use crate::codex_ops::CodexOps;
use crate::layout::Layout;
use crate::outbox_courier::{real_clock, ClaudeCourier};
use crate::outbox_hosted::{HostedVerifier, Routed};
use crate::outbox_ops::OutboxOps;
use crate::outbox_postman::{Couriers, Postmen};
use crate::outbox_runners::{
    link_agy, link_codex, link_notchling, AgyCourier, CodexCourier, Hosted, NotchlingCourier,
};
use crate::outbox_verify::{SafeModes, TranscriptVerifier};
use std::sync::Arc;

pub(crate) fn postmen_for(
    outbox: &Arc<OutboxOps>,
    acting: &Arc<ActingOps>,
    layout: &Layout,
    codex: &Arc<CodexOps>,
    agy: &Arc<AgyOps>,
    hosted: &Arc<dyn Hosted>,
) -> Postmen {
    link_codex(outbox, codex);
    link_agy(outbox, agy);
    link_notchling(outbox, hosted);
    let safe = Arc::new(SafeModes::default());
    let courier = Arc::new(ClaudeCourier::new(
        acting.clone(),
        layout.roots(),
        real_clock(),
        safe.clone(),
    ));
    let resume = courier.clone();
    outbox.set_resume(Arc::new(move |row, press| resume.resume(row, press)));
    let postmen = Postmen::build(
        outbox.clone(),
        Couriers {
            claude: courier,
            codex: Arc::new(CodexCourier::new(codex.clone())),
            antigravity: Arc::new(AgyCourier::new(agy.clone())),
            notchling: Arc::new(NotchlingCourier::new(hosted.clone())),
        },
        Arc::new(Routed {
            claude: Arc::new(TranscriptVerifier::new(layout.roots(), safe)),
            notchling: Arc::new(HostedVerifier::new(hosted.clone())),
        }),
        acting.acting_switch(),
        real_clock(),
    );
    outbox.set_wake(postmen.waker());
    postmen
}
