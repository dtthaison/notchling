#[path = "copy.rs"]
pub mod snap_copy;
#[path = "db.rs"]
pub mod snap_db;
#[path = "files.rs"]
pub mod snap_files;
#[path = "observe.rs"]
pub mod snap_observe;
#[path = "ready.rs"]
pub mod snap_ready;
#[path = "recv.rs"]
pub mod snap_recv;
#[path = "repo.rs"]
pub mod snap_repo;
#[path = "restore.rs"]
pub mod snap_restore;
#[path = "restore_fs.rs"]
pub(crate) mod snap_restore_fs;
#[path = "run.rs"]
pub mod snap_run;
#[path = "send.rs"]
pub mod snap_send;
#[cfg(all(test, unix))]
#[path = "copy_tests.rs"]
pub(crate) mod snap_copy_tests;
#[cfg(all(test, unix))]
#[path = "files_safety_tests.rs"]
pub(crate) mod snap_files_safety_tests;
#[cfg(all(test, unix))]
#[path = "files_stage_tests.rs"]
pub(crate) mod snap_files_stage_tests;
#[cfg(all(test, unix))]
#[path = "files_tests.rs"]
pub(crate) mod snap_files_tests;
#[cfg(all(test, unix))]
#[path = "repo_safety_tests.rs"]
pub(crate) mod snap_repo_safety_tests;
#[cfg(all(test, unix))]
#[path = "repo_tests.rs"]
pub(crate) mod snap_repo_tests;
#[cfg(all(test, unix))]
#[path = "restore_files_tests.rs"]
pub(crate) mod snap_restore_files_tests;
#[cfg(all(test, unix))]
#[path = "restore_testkit.rs"]
pub(crate) mod snap_restore_testkit;
#[cfg(all(test, unix))]
#[path = "restore_tests.rs"]
pub(crate) mod snap_restore_tests;
#[cfg(all(test, unix))]
#[path = "testkit.rs"]
pub(crate) mod snap_testkit;
