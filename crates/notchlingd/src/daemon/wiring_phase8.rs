use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let checks = wired.checks_for(layout);
    let install = wired.install.clone();
    checks.link_install_hook(std::sync::Arc::new(move || {
        let reply = install.run(
            notchling_local_api::ops::INSTALL_APPLY,
            &serde_json::json!({"what": [notchling_engine::install::GATE_HOOKS]}),
        )?;
        crate::checks_asks::setup::require_applied(reply)
    }));
    let install = wired.install.clone();
    checks.link_remove_hook(std::sync::Arc::new(move || {
        let reply = install.run(
            notchling_local_api::ops::INSTALL_REMOVE,
            &serde_json::json!({"what": [notchling_engine::install::GATE_HOOKS]}),
        )?;
        crate::checks_asks::setup::require_applied(reply)
    }));
    checks.follow_hook(&wired.install);
    let ops = crate::daemon_wiring_checks::wire(ops, wired.consent.clone(), checks.clone());
    let ops = crate::daemon_wiring_embed::wire(ops, wired, layout);
    let ops = crate::daemon_wiring_machines::wire(ops, wired, layout);
    let ops = crate::daemon_wiring_install::wire(ops, wired, layout);
    let ops = crate::daemon_wiring_updates::wire(ops, wired, layout);
    let ops = crate::daemon_wiring_endpoints::wire(ops, wired, layout);
    let ops = crate::daemon_wiring_bots::wire(ops, wired, layout, &checks);
    let ops = crate::file_asks::wire(ops, wired.consent.clone());
    let limits = wired.limits.clone();
    ops.with_group(std::sync::Arc::new(
        crate::delegate_followup_ops::DelegateFollowup::for_daemon(layout)
            .with_names(std::sync::Arc::new(move |name| limits.claude_named(name))),
    ))
    .with_group(std::sync::Arc::new(
        crate::delegate_escalate_ops::DelegateEscalate::for_daemon(wired.inbox.clone(), layout),
    ))
    .with_group(std::sync::Arc::new(
        crate::diagnostics::serve::DiagnosticsOps::new(
            layout.data_dir.clone(),
            std::sync::Arc::new(crate::diagnostics::procs::System),
        )
        .with_cost(wired.limits.cost().clone()),
    ))
    .with_group(std::sync::Arc::new(
        crate::disk::serve::DiskOps::new(
            layout.data_dir.clone(),
            std::sync::Arc::new(crate::disk::Statvfs),
        )
        .with_cleaner(crate::disk::cleaner_for(&layout.data_dir, &wired.consent)),
    ))
}
