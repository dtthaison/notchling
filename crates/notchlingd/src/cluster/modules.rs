#[path = "admin_cli.rs"]
pub mod cluster_admin_cli;
#[path = "asks_live.rs"]
pub mod cluster_asks_live;
#[path = "cli.rs"]
pub mod cluster_cli;
#[path = "fence_feed.rs"]
pub mod cluster_fence_feed;
#[cfg(all(test, unix))]
#[path = "fence_keeper_kit.rs"]
pub(crate) mod cluster_fence_keeper_kit;
#[cfg(all(test, unix))]
#[path = "fence_keeper_stop_tests.rs"]
pub(crate) mod cluster_fence_keeper_stop_tests;
#[cfg(all(test, unix))]
#[path = "fence_keeper_tests.rs"]
pub(crate) mod cluster_fence_keeper_tests;
#[cfg(all(test, unix))]
#[path = "fence_turn_tests.rs"]
pub(crate) mod cluster_fence_turn_tests;
#[path = "host_facts.rs"]
pub mod cluster_host_facts;
#[path = "join.rs"]
pub mod cluster_join;
#[path = "logins_notes.rs"]
pub mod cluster_logins_notes;
#[path = "logins_probe.rs"]
pub mod cluster_logins_probe;
#[path = "logins_run.rs"]
pub mod cluster_logins_run;
#[path = "logins_send.rs"]
pub mod cluster_logins_send;
#[cfg(all(test, unix))]
#[path = "move_fence_fail_tests.rs"]
pub(crate) mod cluster_move_fence_fail_tests;
#[cfg(all(test, unix))]
#[path = "move_fence_tests.rs"]
pub(crate) mod cluster_move_fence_tests;
#[cfg(all(test, unix))]
#[path = "move_fix2_tests.rs"]
pub(crate) mod cluster_move_fix2_tests;
#[cfg(all(test, unix))]
#[path = "move_fix_tests.rs"]
pub(crate) mod cluster_move_fix_tests;
#[path = "move_snaps.rs"]
pub mod cluster_move_snaps;
#[cfg(all(test, unix))]
#[path = "move_tests.rs"]
pub(crate) mod cluster_move_tests;
#[cfg(test)]
#[path = "node_tools_tests.rs"]
pub(crate) mod cluster_node_tools_tests;
#[path = "outbox.rs"]
pub mod cluster_outbox;
#[cfg(all(test, unix))]
#[path = "promote_codex_tests.rs"]
pub(crate) mod cluster_promote_codex_tests;
#[cfg(all(test, unix))]
#[path = "promote_kit.rs"]
pub(crate) mod cluster_promote_kit;
#[cfg(all(test, unix))]
#[path = "promote_ops_tests.rs"]
pub(crate) mod cluster_promote_ops_tests;
#[cfg(all(test, unix))]
#[path = "promote_tests.rs"]
pub(crate) mod cluster_promote_tests;
#[path = "promote_watch.rs"]
pub mod cluster_promote_watch;
#[cfg(all(test, unix))]
#[path = "promote_watch_tests.rs"]
pub(crate) mod cluster_promote_watch_tests;
#[path = "prompts.rs"]
pub mod cluster_prompts;
#[path = "prompts_book.rs"]
pub(crate) mod cluster_prompts_book;
#[path = "prompts_clean.rs"]
pub(crate) mod cluster_prompts_clean;
#[path = "publisher.rs"]
pub mod cluster_publisher;
#[path = "reach.rs"]
pub mod cluster_reach;
#[cfg(test)]
#[path = "reach_tests.rs"]
pub(crate) mod cluster_reach_tests;
#[path = "relay.rs"]
pub mod cluster_relay;
#[cfg(test)]
#[path = "relay_testkit.rs"]
pub(crate) mod cluster_relay_testkit;
#[path = "relay_wiring.rs"]
pub mod cluster_relay_wiring;
#[cfg(all(test, unix))]
#[path = "returns_claim_tests.rs"]
pub(crate) mod cluster_returns_claim_tests;
#[cfg(all(test, unix))]
#[path = "returns_kit.rs"]
pub(crate) mod cluster_returns_kit;
#[cfg(all(test, unix))]
#[path = "returns_ops_tests.rs"]
pub(crate) mod cluster_returns_ops_tests;
#[cfg(all(test, unix))]
#[path = "returns_step_tests.rs"]
pub(crate) mod cluster_returns_step_tests;
#[cfg(all(test, unix))]
#[path = "returns_tests.rs"]
pub(crate) mod cluster_returns_tests;
#[cfg(all(test, unix))]
#[path = "returns_touch_tests.rs"]
pub(crate) mod cluster_returns_touch_tests;
#[cfg(all(test, unix))]
#[path = "returns_waiting_tests.rs"]
pub(crate) mod cluster_returns_waiting_tests;
#[path = "returns_wire.rs"]
pub(crate) mod cluster_returns_wire;
#[path = "tail_mask.rs"]
pub mod cluster_tail_mask;
#[path = "wiring.rs"]
pub mod cluster_wiring;
