#[cfg(test)]
#[path = "agent_remove_tests.rs"]
pub(crate) mod control_agent_remove_tests;
#[cfg(test)]
#[path = "first_message_tests.rs"]
pub(crate) mod control_first_message_tests;
#[cfg(test)]
#[path = "login_tests.rs"]
pub(crate) mod control_login_tests;
#[path = "ops.rs"]
pub mod control_ops;
#[cfg(test)]
#[path = "ops_lane_service_tests.rs"]
pub(crate) mod control_ops_lane_service_tests;
#[cfg(test)]
#[path = "ops_move_null_tests.rs"]
pub(crate) mod control_ops_move_null_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod control_ops_tests;
#[cfg(test)]
#[path = "remove_kept_tests.rs"]
pub(crate) mod control_remove_kept_tests;
#[path = "stops.rs"]
pub mod control_stops;
