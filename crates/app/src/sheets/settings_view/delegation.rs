use gpui::Context;
use notchling_locale as t;
use serde_json::Value;

use super::SettingsView;
use crate::mac::shell::AppAccounts;
use crate::sheets::delegate_rows;
use crate::sheets::settings::Section;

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
        let accounts: Vec<(String, String)> = cx
            .try_global::<AppAccounts>()
            .map(|g| {
                g.0.snapshot()
                    .claude
                    .accounts
                    .into_iter()
                    .map(|a| (a.id, a.email))
                    .collect()
            })
            .unwrap_or_default();
        section.rows.extend(delegate_rows::row(read, &accounts));
    }
}
