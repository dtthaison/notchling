use crate::layout::Layout;
use crate::limits_ops_tests::TempDir;
use crate::providers_daemon::ProviderStores;
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::accounts::antigravity::scoped_home::FOLDER;
use notchling_engine::accounts::desktop::ClaudeName;
use std::sync::Arc;

#[test]
fn a_leftover_private_home_is_removed_at_daemon_start() {
    let tmp = TempDir::new("agy-sweep");
    std::fs::create_dir_all(tmp.path("notchling")).unwrap();
    let layout = Layout::resolve(None, Some(tmp.root().as_os_str()), || None).unwrap();
    let left = layout.data_dir.join(FOLDER).join("run-1").join("home");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("jetski-standalone-oauth-token"), "x").unwrap();
    let flag = SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, false);
    let _stores = ProviderStores::for_daemon(&layout, &flag, Arc::new(Vec::<ClaudeName>::new));
    assert!(!layout.data_dir.join(FOLDER).join("run-1").exists());
}
