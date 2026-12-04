use std::time::Instant;

use gpui::Context;

use super::add_source::Offer;
use super::view::ClusterSheetView;
use crate::switches::Switches;

const EVERY_SECS: u64 = 5;

#[derive(Default)]
pub(super) struct MachineCache {
    pub(super) offer: Offer,
    at: Option<(u64, Switches, Instant)>,
    loading: bool,
}

impl ClusterSheetView {
    pub(super) fn load_machine_cache(&mut self, cx: &mut Context<Self>) {
        let generation = self.feed.generation();
        let switches = self.access.switches.switches();
        let current = self
            .update
            .cache
            .at
            .is_some_and(|(at_generation, at_switches, at)| {
                at_generation == generation
                    && at_switches == switches
                    && at.elapsed().as_secs() < EVERY_SECS
            });
        if self.update.cache.loading
            || (current && !self.add.reload_machines && self.tools.seen.is_some())
        {
            return;
        }
        self.update.cache.loading = true;
        self.add.reload_machines = false;
        let feed = self.feed.clone();
        let model = feed.snapshot();
        cx.spawn(async move |this, cx| {
            let (offer, not_joined, tools) = cx
                .background_executor()
                .spawn(async move {
                    let source = feed.add_source();
                    (
                        source.updates(&model),
                        source.not_joined(&model),
                        super::tool_updates_view::read_tools(&feed, &model, &switches),
                    )
                })
                .await;
            this.update(cx, |view, cx| {
                view.update.cache.loading = false;
                view.update.cache.at = Some((generation, switches, Instant::now()));
                view.update.cache.offer = offer;
                view.add.not_joined = not_joined;
                view.tools.seen = Some(tools);
                view.sync_plan(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn load_fixed_machine_cache(&mut self) {
        let model = self.feed.snapshot();
        let source = self.feed.add_source();
        self.update.cache.offer = source.updates(&model);
        self.add.not_joined = source.not_joined(&model);
        self.tools.seen = Some(super::tool_updates_view::read_tools(
            &self.feed,
            &model,
            &self.access.switches.switches(),
        ));
    }
}
