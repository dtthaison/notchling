use gpui::Context;

use super::{ManageEndpoints, SettingsView};
use crate::accounts::model::AGENT;
use crate::mac::shell::AppAccounts;

impl SettingsView {
    pub fn ask_endpoints(&mut self, cx: &mut Context<Self>) {
        self.ask_mcp(cx);
        let Some(accounts) = cx.try_global::<AppAccounts>().map(|g| g.0.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { accounts.refresh_endpoints() })
                .await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    pub(super) fn endpoint_names(&self, cx: &Context<Self>) -> Vec<String> {
        cx.try_global::<AppAccounts>()
            .map(|g| {
                g.0.snapshot()
                    .endpoints
                    .into_iter()
                    .map(|e| e.name)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn manage_endpoints(&mut self, cx: &mut Context<Self>) {
        cx.emit(ManageEndpoints { provider: AGENT });
    }
}
