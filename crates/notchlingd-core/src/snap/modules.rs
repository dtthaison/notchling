#[path = "copy.rs"]
pub mod snap_copy;
#[cfg(all(test, unix))]
#[path = "copy_tests.rs"]
pub(crate) mod snap_copy_tests;
#[path = "db.rs"]
pub mod snap_db;
#[path = "files.rs"]
pub mod snap_files;
#[cfg(all(test, unix))]
#[path = "files_safety_tests.rs"]
pub(crate) mod snap_files_safety_tests;
#[cfg(all(test, unix))]
#[path = "files_stage_tests.rs"]
pub(crate) mod snap_files_stage_tests;
#[cfg(all(any(test, feature = "testkit"), unix))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "files_tests.rs"]
pub mod snap_files_tests;
#[path = "recv.rs"]
pub mod snap_recv;
#[path = "repo.rs"]
pub mod snap_repo;
#[cfg(all(test, unix))]
#[path = "repo_safety_tests.rs"]
pub(crate) mod snap_repo_safety_tests;
#[cfg(all(any(test, feature = "testkit"), unix))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "repo_tests.rs"]
pub mod snap_repo_tests;
#[path = "restore.rs"]
pub mod snap_restore;
#[cfg(all(test, unix))]
#[path = "restore_files_tests.rs"]
pub(crate) mod snap_restore_files_tests;
#[path = "restore_fs.rs"]
pub mod snap_restore_fs;
#[cfg(all(any(test, feature = "testkit"), unix))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "restore_testkit.rs"]
pub mod snap_restore_testkit;
#[cfg(all(test, unix))]
#[path = "restore_tests.rs"]
pub(crate) mod snap_restore_tests;
#[path = "send.rs"]
pub mod snap_send;
#[cfg(all(any(test, feature = "testkit"), unix))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "testkit.rs"]
pub mod snap_testkit;
