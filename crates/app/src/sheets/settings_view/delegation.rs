use gpui::Context;
use notchling_locale as t;
use serde_json::Value;

use super::SettingsView;
use crate::mac::shell::AppAccounts;
use crate::sheets::settings::Section;
use crate::sheets::{delegate_pool_rows, delegate_rows};

impl SettingsView {
    pub(super) fn show_claude_accounts(
        &self,
        read: &dyn Fn(&str) -> Option<Value>,
        sections: &mut [Section],
        cx: &Context<Self>,
    ) {
        let Some(section) = sections
            .iter_mut()
            .find(|s| s.title == t::settings::section_delegation())
        else {
            return;
        };
        let snapshot = cx.try_global::<AppAccounts>().map(|g| g.0.snapshot());
        let accounts: Vec<(String, String)> = snapshot
            .as_ref()
            .map(|s| {
                s.claude
                    .accounts
                    .iter()
                    .map(|a| (a.id.clone(), a.email.clone()))
                    .collect()
            })
            .unwrap_or_default();
        section.rows.extend(delegate_rows::row(read, &accounts));
        for (provider, key) in [
            ("codex", delegate_pool_rows::CODEX),
            ("antigravity", delegate_pool_rows::AGY),
        ] {
            let accounts: Vec<(String, String)> = snapshot
                .as_ref()
                .and_then(|s| s.providers.providers.iter().find(|p| p.id == provider))
                .map(|p| {
                    p.accounts
                        .iter()
                        .map(|a| (a.id.clone(), a.email.clone()))
                        .collect()
                })
                .unwrap_or_default();
            section
                .rows
                .extend(delegate_pool_rows::row(read, &accounts, key));
        }
    }
}
