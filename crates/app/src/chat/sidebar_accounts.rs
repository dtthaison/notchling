use super::data::Tool;
use super::sidebar::{row_account, shows_account, RowAccount, SidebarModel};
use crate::accounts::codex_menu;
use crate::accounts::store::Snapshot;
use crate::tools::live::SessionAccount;

pub fn session_row_account(
    tool: Tool,
    config_dir: Option<&str>,
    pinned: Option<&SessionAccount>,
    s: &Snapshot,
) -> Option<RowAccount> {
    match pinned {
        Some(pinned) => codex_menu::row_account(s, Some(pinned)),
        None => row_account(tool, config_dir, s),
    }
}

impl SidebarModel {
    pub fn with_session_accounts<'a>(
        mut self,
        pinned: impl Fn(&str) -> Option<&'a SessionAccount>,
        s: &Snapshot,
    ) -> SidebarModel {
        let rows = self.sections.iter().flat_map(|section| &section.rows);
        for (row, account) in rows.zip(self.accounts.iter_mut()) {
            let own = pinned(&row.id).filter(|_| shows_account(&row.id, row.tool));
            if let Some(own) = own {
                *account = codex_menu::row_account(s, Some(own));
            }
        }
        self
    }
}
