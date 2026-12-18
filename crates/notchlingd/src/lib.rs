#![allow(clippy::result_large_err)]
pub mod account_asks;
pub mod account_asks_live;
mod account_history;
mod account_ids;
pub mod accounts_cli;
mod accounts_late;
pub mod accounts_ops;
mod accounts_signin;
pub mod acting;
mod acting_events;
pub mod acting_ops;
mod acting_permission;
pub mod activity_ops;
pub mod agent_cards;
pub mod agent_cli;
pub mod agent_endpoint_asks;
pub mod agent_endpoint_cli;
pub mod agent_endpoints;
pub mod agent_launch;
pub mod agent_mcp_cli;
pub mod agent_mcp_ops;
pub mod agent_named;
pub mod agent_ops;
pub mod agent_options;
pub mod agent_runner;
pub mod agent_sink;
pub mod agent_skills;
pub mod agent_vault;
pub mod agy_app;
pub mod agy_elsewhere;
pub mod agy_hook_run;
pub mod agy_link;
pub mod agy_ops;
pub mod agy_phone;
pub mod agy_sidecar_ops;
pub mod agy_sidecar_run;
pub mod agy_sink;
mod ask_agent;
mod ask_cli;
mod ask_cli_args;
mod ask_cli_run;
mod ask_events;
mod ask_find;
mod ask_inbox;
mod ask_live;
mod ask_main;
pub mod ask_ops;
mod ask_rows;
mod ask_tick;
mod ask_waiters;
pub mod ask_wiring;
pub mod attach;
pub mod awake_loop;
pub mod awake_ops;
pub mod bots_action_sender;
pub mod bots_acts;
pub mod bots_asks;
pub mod bots_bind;
pub mod bots_broker;
pub mod bots_build;
pub mod bots_build_budget;
pub mod bots_build_budget_real;
pub mod bots_build_ci;
pub mod bots_build_fakes;
pub mod bots_build_gates;
mod bots_build_grant;
pub mod bots_build_notices;
pub mod bots_build_ports;
mod bots_build_reads;
mod bots_build_stubs;
pub mod bots_build_week;
pub mod bots_build_wire;
pub mod bots_build_write;
mod bots_checks;
mod bots_checks_node;
pub mod bots_cli;
pub mod bots_cli_build;
pub mod bots_cli_issue;
pub mod bots_commit;
pub mod bots_cost;
pub mod bots_digest;
pub mod bots_dispatch;
pub mod bots_eval;
pub mod bots_fence;
pub mod bots_gateway;
pub mod bots_issue;
pub mod bots_loop;
mod bots_marks_ops;
pub mod bots_merge;
pub mod bots_merge_ops;
pub mod bots_ops;
pub mod bots_personal_brain;
pub mod bots_personal_judge;
pub mod bots_personal_ops;
pub mod bots_personal_wire;
pub mod bots_plan;
pub mod bots_plan_card;
pub mod bots_plan_card_port;
pub mod bots_plan_notices;
pub mod bots_plan_session;
pub mod bots_plan_session_real;
pub mod bots_ports;
pub mod bots_publish;
pub mod bots_publish_config;
pub mod bots_publish_git;
pub mod bots_publish_ops;
pub mod bots_publish_probe;
mod bots_reach;
pub mod bots_reads;
pub mod bots_real;
pub mod bots_recipe;
pub mod bots_replay;
mod bots_replay_case;
pub mod bots_replay_host;
pub mod bots_review;
pub mod bots_review_ports;
pub mod bots_review_post;
pub mod bots_review_real;
pub mod bots_review_step;
pub mod bots_reviews;
pub mod bots_secret_notices;
pub mod bots_session_stop;
pub mod bots_verify;
pub mod bots_verify_ops;
pub mod bots_verify_repro;
pub mod bots_work_status;
pub mod bots_worktrees;
pub mod bots_writer;
pub mod bridge_backend;
pub mod bridge_bots;
pub mod bridge_cluster;
pub mod bridge_machines;
pub mod bridge_ops;
pub mod bridge_reads;
pub mod bridge_work;
pub mod caller_session;
pub mod capabilities_ops;
pub mod catalog_ops;
pub mod chat_cli;
pub mod chat_ops;
pub mod checks_agent_gate;
pub mod checks_asks;
mod checks_ci;
pub mod checks_cli;
pub mod checks_corrections;
pub mod checks_corrections_cli;
pub mod checks_evals;
pub mod checks_evals_cli;
pub mod checks_features_cli;
pub mod checks_gate;
pub mod checks_gate_cli;
pub mod checks_gate_run;
pub mod checks_mistakes;
pub mod checks_mistakes_build;
pub mod checks_mistakes_cli;
mod checks_nightly;
pub mod checks_ops;
pub mod checks_reviewer;
pub mod checks_sets;
pub mod checks_turn_end;
pub mod checks_upgrades;
pub mod checks_upgrades_cli;
pub mod chrome_ops;
pub mod cited;
pub mod claude_mcp_cli;
pub mod claude_mcp_ops;
pub mod cli;
pub mod clients;
pub mod cluster_admin_cli;
pub mod cluster_asks;
pub mod cluster_asks_live;
pub mod cluster_blobs;
pub mod cluster_cli;
pub mod cluster_dispatch;
pub mod cluster_dispatch_delegate;
mod cluster_driver;
#[cfg(test)]
mod cluster_driver_order_tests;
#[cfg(test)]
mod cluster_driver_rebuild_tests;
#[cfg(test)]
mod cluster_driver_save_error_tests;
pub mod cluster_failover_setting;
pub mod cluster_fence;
pub mod cluster_fence_feed;
pub mod cluster_fence_keeper;
pub mod cluster_forward;
pub mod cluster_host_facts;
pub mod cluster_inbox;
pub mod cluster_inbox_follow;
#[cfg(test)]
pub(crate) mod cluster_inbox_testkit;
pub mod cluster_invite;
pub mod cluster_join;
pub mod cluster_logins;
pub mod cluster_logins_jobs;
pub mod cluster_logins_notes;
pub mod cluster_logins_probe;
pub mod cluster_logins_run;
pub mod cluster_logins_send;
pub mod cluster_main;
pub mod cluster_mirror;
pub mod cluster_move;
pub mod cluster_move_calls;
pub mod cluster_move_promote;
pub mod cluster_move_run;
pub mod cluster_move_snaps;
pub mod cluster_node;
pub mod cluster_ops;
pub mod cluster_outbox;
pub mod cluster_promote;
mod cluster_promote_acts;
mod cluster_promote_facts;
pub mod cluster_promote_items;
pub mod cluster_promote_watch;
pub mod cluster_prompts;
mod cluster_prompts_book;
mod cluster_prompts_clean;
pub mod cluster_publisher;
pub mod cluster_reach;
pub mod cluster_redact;
pub mod cluster_relay;
pub mod cluster_relay_wiring;
pub mod cluster_returns;
mod cluster_returns_aside;
mod cluster_returns_claim;
mod cluster_returns_items;
mod cluster_returns_step;
mod cluster_returns_touch;
pub mod cluster_returns_waiting;
mod cluster_returns_wire;
pub mod cluster_sessions;
pub mod cluster_switches;
pub mod cluster_tail_mask;
pub mod cluster_versions;
pub mod cluster_wiring;
pub mod cluster_workspace;
pub mod cluster_workspace_send;
pub mod codex_children;
pub mod codex_fence;
pub mod codex_ops;
pub mod commands;
pub mod commands_accounts;
pub mod commands_agent;
pub mod commands_bots;
pub mod commands_bridge;
pub mod commands_checks;
pub mod commands_claude_mcp;
pub mod commands_cluster;
pub mod commands_github;
mod commands_inbox;
pub mod commands_internal;
pub mod commands_jobs;
pub mod commands_limits;
pub mod commands_machines;
pub mod commands_search;
pub mod commands_sessions;
pub mod commands_settings;
pub mod commands_setup;
mod consent_answers;
mod consent_apart;
pub mod consent_cli;
mod consent_events;
mod consent_failure;
mod consent_keyed;
mod consent_live;
pub mod consent_ops;
pub mod consent_parts;
mod consent_reads;
mod consent_retry;
#[cfg(test)]
pub(crate) mod consent_testkit;
mod consent_wire;
pub mod contract;
pub mod control_ops;
pub mod cost_asks;
pub mod cost_ops;
pub mod cost_profile_json;
pub mod cost_profile_ops;
pub mod cost_report_cli;
pub mod cost_report_ops;
pub mod cost_report_text;
pub mod cost_setup_cli;
pub mod daemon;
pub mod daemon_wiring;
pub mod daemon_wiring_bots;
pub(crate) mod daemon_wiring_checks;
pub(crate) mod daemon_wiring_embed;
pub mod daemon_wiring_endpoints;
pub mod daemon_wiring_install;
pub mod daemon_wiring_machines;
pub mod daemon_wiring_phase8;
mod daemon_wiring_release;
mod daemon_wiring_search;
mod daemon_wiring_setup;
pub mod daemon_wiring_updates;
mod delegate_agy_cli;
mod delegate_agy_ops;
pub mod delegate_checks;
mod delegate_claude_cli;
mod delegate_claude_ops;
mod delegate_claude_pids;
pub mod delegate_cli;
pub mod delegate_followup_ops;
mod delegate_pool_ops;
mod delegate_quota_cli;
mod delegate_quota_ops;
#[cfg(test)]
mod delegate_quota_ops_tests;
mod delivery_checks;
pub mod delivery_cli;
pub mod delivery_gate;
pub mod delivery_host;
pub mod delivery_ops;
pub mod delivery_propose;
pub mod delivery_quarantine;
mod delivery_text_sources;
pub mod delivery_train;
pub mod embed_asks;
pub mod embed_fetch;
mod embed_jobs;
pub mod embed_ops;
pub mod embed_paths;
mod embed_scope;
pub mod every_session;
pub mod file_asks;
pub mod file_cli;
pub mod git_args;
pub mod git_branch_list;
pub mod git_cache;
pub mod git_ops;
pub mod git_targets;
pub mod git_view;
pub mod git_work_reads;
pub mod git_worktrees;
pub mod github_app_asks;
pub mod github_app_ops;
pub mod github_app_receiver;
pub mod github_app_vault;
pub mod github_app_wiring;
pub mod github_cli;
pub mod github_watch;
pub mod github_watch_inbox;
pub mod grant_broker;
pub mod grant_calls;
pub mod grant_janitor;
pub mod grant_roots;
pub mod grant_use;
pub mod grant_wiring;
pub mod help_cli;
pub mod hook;
pub mod hook_bots;
pub mod hook_fence;
pub mod hook_gate;
pub mod hook_guard;
pub mod hook_ops;
pub mod hook_output;
pub mod hook_pages;
pub mod host_id;
pub mod identity;
mod inbox_events;
pub mod inbox_mirrors;
pub mod inbox_ops;
pub mod install_asks;
pub mod install_cli;
pub mod install_ops;
pub mod job_asks;
pub mod job_book;
pub mod job_live;
pub mod jobs_cli;
pub mod late_emit;
pub mod late_reply;
pub mod launch_spawn;
pub mod layout;
pub mod limits_ops;
pub mod limits_sources;
pub mod limits_usage;
pub mod log_activity;
pub mod log_audit;
mod log_audit_key;
pub mod log_bus;
pub mod log_checks;
pub mod log_fold;
pub mod log_keys;
pub mod log_ops;
pub mod log_queue;
pub mod log_retention;
pub mod log_rotate;
pub mod log_start;
pub mod machines_cli;
pub mod mine_cli;
pub mod model_asks;
pub mod models_cli;
pub mod models_ops;
pub mod network_cli;
pub mod not_built;
pub mod op_group;
pub mod op_kinds;
pub mod organizations_ops;
pub mod outbox_anchor;
pub mod outbox_cli;
pub mod outbox_courier;
pub mod outbox_hosted;
pub mod outbox_inbox;
mod outbox_login;
pub mod outbox_ops;
pub mod outbox_postman;
mod outbox_rows;
pub mod outbox_runners;
mod outbox_settle;
pub mod outbox_verify;
pub mod outputs_acts;
pub mod outputs_cli;
pub mod outputs_ops;
mod outputs_path;
pub mod pages_cli;
pub mod pages_ops;
pub mod phase8_cli;
pub mod postmen_wiring;
mod presence;
mod process_facts;
pub mod project_cli;
pub mod prompts;
pub mod providers_cli;
pub mod providers_daemon;
mod providers_gate;
pub mod providers_ops;
pub mod quiet_ops;
pub mod reads_cli;
pub mod reads_ops;
mod refresh_words;
pub mod reload_cli;
pub mod reload_ops;
mod reply_attempts;
mod reply_outbox;
mod reply_screen;
mod screen_keep;
mod search_accounts;
mod search_redact;
pub mod search_scope;
mod search_since;
pub mod semantic_cli;
pub mod service;
pub(crate) use service::current_uid;
pub mod session_asks;
pub mod session_children;
pub mod session_cli;
pub mod session_directory;
pub mod session_live;
mod sessions_args;
pub mod settings_cli;
pub mod settings_ops;
pub mod setup_cards;
pub mod shell_jobs;
pub mod shells_cli;
pub mod shells_ops;
pub mod shells_watch;
pub mod signals;
pub mod skill_accounts;
pub mod skill_cluster;
pub mod skill_jobs;
pub mod skill_machines;
pub mod skill_sessions;
pub mod skills_family;
pub mod skills_index;
pub mod skills_scan;
#[cfg(test)]
pub(crate) mod slots_turn_tests;
pub mod snap_copy;
pub mod snap_db;
pub mod snap_files;
pub mod snap_observe;
pub mod snap_ready;
pub mod snap_recv;
pub mod snap_repo;
pub mod snap_restore;
mod snap_restore_fs;
pub mod snap_run;
pub mod snap_send;
pub mod switch_asks;
pub mod switch_cli;
pub mod switch_worker;
pub mod switches;
pub mod tailscale_ops;
mod turn_gate;
pub mod typing_locks;
pub mod update_asks;
pub mod update_cli;
pub mod update_helper;
pub mod update_ops;
pub mod vault_args;
pub mod vault_caller;
pub mod vault_cli;
pub mod vault_ops;
pub mod vault_skill_wiring;
pub mod vault_wait;
pub mod versions_check;
pub mod versions_cli;
pub mod versions_drift;
pub mod versions_ops;
pub mod versions_update;
pub mod wake_loop;
pub mod watch_cli;
pub mod whats_new_cli;
pub mod work_acts;
pub mod work_cli;
pub mod work_ops;
pub mod work_stop;
pub mod work_tell;

#[cfg(test)]
mod accounts_late_tests;
#[cfg(test)]
mod accounts_ops_log_tests;
#[cfg(test)]
mod accounts_ops_tests;
#[cfg(test)]
mod acting_dialog_tests;
#[cfg(test)]
mod acting_events_tests;
#[cfg(test)]
mod acting_login_tests;
#[cfg(test)]
mod acting_ops_tests;
#[cfg(test)]
mod acting_permission_tests;
#[cfg(test)]
mod acting_shell_output_tests;
#[cfg(test)]
mod acting_signed_out_tests;
#[cfg(test)]
mod acting_worker_login_tests;
#[cfg(test)]
mod activity_mine_tests;
#[cfg(test)]
mod activity_ops_tests;
#[cfg(test)]
mod agent_classes_tests;
#[cfg(test)]
mod agent_skills_tests;
#[cfg(test)]
mod agy_phone_tests;
#[cfg(all(test, unix))]
mod ask_cluster_tests;
#[cfg(test)]
mod ask_find_tests;
#[cfg(test)]
mod ask_inbox_tests;
#[cfg(test)]
mod ask_load_tests;
#[cfg(test)]
mod ask_main_tests;
#[cfg(test)]
mod ask_marks_tests;
#[cfg(test)]
mod ask_testkit;
#[cfg(test)]
mod awake_follow_tests;
#[cfg(test)]
mod awake_loop_tests;
#[cfg(test)]
mod bots_dispatch_tests;
#[cfg(test)]
mod bots_gate_tests;
#[cfg(test)]
mod bots_personal_brain_tests;
#[cfg(test)]
mod bots_review_tests;
#[cfg(test)]
mod bridge_models_tests;
#[cfg(test)]
mod caller_session_tests;
#[cfg(test)]
mod caller_session_trailing_tests;
#[cfg(test)]
mod caller_trusted_tests;
#[cfg(test)]
mod catalog_ops_tests;
#[cfg(test)]
mod catalog_roles_tests;
#[cfg(test)]
mod chat_cli_tests;
#[cfg(test)]
mod chat_ops_tests;
#[cfg(test)]
mod chrome_ops_tests;
#[cfg(all(test, unix))]
mod cluster_fence_keeper_kit;
#[cfg(all(test, unix))]
mod cluster_fence_keeper_stop_tests;
#[cfg(all(test, unix))]
mod cluster_fence_keeper_tests;
#[cfg(test)]
mod cluster_fence_stale_tests;
#[cfg(test)]
mod cluster_fence_tests;
#[cfg(all(test, unix))]
mod cluster_fence_turn_tests;
#[cfg(test)]
mod cluster_fence_write_tests;
#[cfg(all(test, unix))]
mod cluster_move_fence_fail_tests;
#[cfg(all(test, unix))]
mod cluster_move_fence_tests;
#[cfg(all(test, unix))]
mod cluster_move_fix2_tests;
#[cfg(all(test, unix))]
mod cluster_move_fix_tests;
#[cfg(all(test, unix))]
mod cluster_move_tests;
#[cfg(test)]
mod cluster_node_tools_tests;
#[cfg(all(test, unix))]
mod cluster_promote_codex_tests;
#[cfg(all(test, unix))]
pub(crate) mod cluster_promote_kit;
#[cfg(all(test, unix))]
mod cluster_promote_ops_tests;
#[cfg(test)]
mod cluster_promote_reach_tests;
#[cfg(all(test, unix))]
mod cluster_promote_tests;
#[cfg(all(test, unix))]
mod cluster_promote_watch_tests;
#[cfg(test)]
mod cluster_reach_tests;
#[cfg(test)]
mod cluster_redact_tests;
#[cfg(test)]
mod cluster_relay_testkit;
#[cfg(all(test, unix))]
mod cluster_returns_claim_tests;
#[cfg(all(test, unix))]
pub(crate) mod cluster_returns_kit;
#[cfg(all(test, unix))]
mod cluster_returns_ops_tests;
#[cfg(all(test, unix))]
mod cluster_returns_step_tests;
#[cfg(all(test, unix))]
mod cluster_returns_tests;
#[cfg(all(test, unix))]
mod cluster_returns_touch_tests;
#[cfg(all(test, unix))]
mod cluster_returns_waiting_tests;
#[cfg(test)]
mod cluster_testkit;
#[cfg(test)]
mod cluster_workspace_testkit;
#[cfg(test)]
mod codex_children_tests;
#[cfg(test)]
mod control_agent_remove_tests;
#[cfg(test)]
mod control_first_message_tests;
#[cfg(test)]
mod control_ops_lane_service_tests;
#[cfg(test)]
mod control_ops_tests;
#[cfg(test)]
mod control_remove_kept_tests;
#[cfg(test)]
mod cost_guard_report_tests;
#[cfg(test)]
mod cost_ops_tests;
#[cfg(test)]
mod cost_profile_ops_tests;
#[cfg(test)]
mod cost_report_tests;
#[cfg(test)]
mod daemon_tests;
#[cfg(test)]
mod daemon_wiring_embed_tests;
#[cfg(test)]
mod embed_fetch_tests;
#[cfg(test)]
mod embed_jobs_tests;
#[cfg(test)]
mod embed_ops_tests;
#[cfg(test)]
mod embed_scope_tests;
#[cfg(test)]
mod event_assert;
#[cfg(test)]
mod every_session_cap_tests;
#[cfg(test)]
mod every_session_notchling_tests;
#[cfg(test)]
mod every_session_tests;
#[cfg(all(test, unix))]
mod fd_testkit;
#[cfg(all(test, unix))]
mod git_args_tests;
#[cfg(test)]
mod git_cache_tests;
#[cfg(all(test, unix))]
mod git_ops_allowlist_tests;
#[cfg(all(test, unix))]
mod git_ops_branch_list_tests;
#[cfg(test)]
mod git_ops_branch_tests;
#[cfg(test)]
mod git_ops_listed_tests;
#[cfg(all(test, unix))]
mod git_ops_targets_tests;
#[cfg(test)]
mod git_ops_tests;
#[cfg(all(test, unix))]
mod git_ops_worktrees_tests;
#[cfg(all(test, unix))]
mod git_testkit;
#[cfg(test)]
mod hook_fence_tests;
#[cfg(test)]
mod hook_guard_tests;
#[cfg(test)]
mod hook_ops_tests;
#[cfg(test)]
mod hook_pages_tests;
#[cfg(test)]
mod hook_tests;
#[cfg(test)]
mod inbox_mine_tests;
#[cfg(test)]
mod inbox_ops_events_tests;
#[cfg(test)]
mod inbox_ops_more_tests;
#[cfg(test)]
mod inbox_ops_tests;
#[cfg(test)]
mod install_events_tests;
#[cfg(test)]
mod install_guard_tests;
#[cfg(test)]
mod install_ops_cluster_tests;
#[cfg(test)]
mod install_ops_fence_tests;
#[cfg(test)]
mod install_ops_tests;
#[cfg(test)]
mod limits_inbox_tests;
#[cfg(test)]
mod limits_ops_tests;
#[cfg(test)]
mod log_activity_tests;
#[cfg(test)]
mod log_audit_keychain_tests;
#[cfg(test)]
pub(crate) mod log_audit_tests;
#[cfg(test)]
mod log_bus_tests;
#[cfg(test)]
pub(crate) mod log_checks_tests;
#[cfg(test)]
mod log_ops_tests;
#[cfg(test)]
mod log_retention_tests;
#[cfg(test)]
mod mine_cli_tests;
#[cfg(test)]
mod models_ops_tests;
#[cfg(test)]
mod organizations_ops_tests;
#[cfg(test)]
mod outbox_cantwake_tests;
#[cfg(test)]
mod outbox_login_tests;
#[cfg(test)]
mod outbox_restart_tests;
#[cfg(test)]
mod outbox_testkit;
#[cfg(test)]
mod pages_ops_corpora_tests;
#[cfg(test)]
mod pages_ops_facets_tests;
#[cfg(test)]
mod pages_ops_tests;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod process_facts_tests;
#[cfg(test)]
mod prompts_mine_tests;
#[cfg(test)]
mod providers_add_halt_tests;
#[cfg(test)]
mod providers_add_rig_tests;
#[cfg(test)]
mod providers_add_tests;
#[cfg(test)]
mod providers_cli_tests;
#[cfg(test)]
mod providers_daemon_sweep_tests;
#[cfg(test)]
mod providers_ops_tests;
#[cfg(test)]
mod providers_refresh_tests;
#[cfg(test)]
mod providers_sync_tests;
#[cfg(test)]
mod reload_cli_tests;
#[cfg(test)]
mod reload_ops_tests;
#[cfg(test)]
mod reply_clear_tests;
#[cfg(test)]
mod reply_screen_tests;
#[cfg(test)]
mod reply_screens_kept_tests;
#[cfg(test)]
mod session_live_agent_tests;
#[cfg(test)]
mod session_of_tests;
#[cfg(test)]
mod setup_guard_card_tests;
#[cfg(test)]
mod setup_testkit;
#[cfg(all(test, unix))]
mod snap_copy_tests;
#[cfg(all(test, unix))]
mod snap_files_safety_tests;
#[cfg(all(test, unix))]
mod snap_files_stage_tests;
#[cfg(all(test, unix))]
mod snap_files_tests;
#[cfg(all(test, unix))]
mod snap_repo_safety_tests;
#[cfg(all(test, unix))]
mod snap_repo_tests;
#[cfg(all(test, unix))]
mod snap_restore_files_tests;
#[cfg(all(test, unix))]
mod snap_restore_testkit;
#[cfg(all(test, unix))]
mod snap_restore_tests;
#[cfg(all(test, unix))]
mod snap_testkit;
#[cfg(test)]
mod test_tmp;
#[cfg(test)]
mod vault_ops_lock_tests;
#[cfg(test)]
mod versions_check_tests;
#[cfg(test)]
mod versions_drift_tests;
#[cfg(all(test, unix))]
mod versions_inbox_tests;
#[cfg(test)]
mod versions_ops_tests;
#[cfg(all(test, unix))]
mod versions_soak_tests;
#[cfg(all(test, unix))]
mod versions_update_tests;
#[cfg(test)]
mod wake_loop_tests;
#[cfg(test)]
mod watch_cli_tests;
#[cfg(test)]
mod whats_new_cli_tests;
#[cfg(test)]
mod work_acts_retry_tests;
use cli::Command;
use layout::{client_layout, with_env_layout, Layout};
use std::path::Path;
pub const LOG_NAME: &str = "notchlingd.log";
pub fn run(command: Command) -> i32 {
    match command {
        Command::Version => {
            println!("{}", cli::version_line());
            0
        }
        Command::Help { json } => help_cli::help(json, &mut std::io::stdout()),
        Command::Capabilities { json, socket } => help_cli::capabilities(json, socket.as_deref()),
        Command::Daemon { socket } => run_daemon(socket.as_deref()),
        Command::Status { json, socket } => match client_layout(socket.as_deref(), json) {
            Ok(l) => clients::status(&l.socket, json),
            Err(code) => code,
        },
        Command::Sessions { json, socket } => match client_layout(socket.as_deref(), json) {
            Ok(l) => clients::sessions(&l.socket, json),
            Err(code) => code,
        },
        Command::Pages {
            query,
            json,
            socket,
        } => match client_layout(socket.as_deref(), json) {
            Ok(l) => pages_cli::run(&l, &query, true, json),
            Err(code) => code,
        },
        Command::Page {
            query,
            json,
            socket,
        } => match client_layout(socket.as_deref(), json) {
            Ok(l) => pages_cli::run(&l, &query, false, json),
            Err(code) => code,
        },
        Command::Providers { json } => providers_cli::run(json, &mut std::io::stdout()),
        Command::Agent { args } => agent_cli::run(&args),
        Command::Delegate { args } => delegate_cli::run(&args),
        Command::DelegateModels { args } => delegate_cli::models(&args),
        Command::Models { args } => models_cli::run(&args),
        Command::WhatsNew { args } => whats_new_cli::run(&args, &mut std::io::stdout()),
        Command::Cost { args } => match args.first().map(String::as_str) {
            Some("profile") => install_cli::cost_profile(&args[1..]),
            Some("report") => cost_report_cli::run(&args),
            _ => cost_setup_cli::run(&args),
        },
        Command::Secrets { args } => vault_cli::secrets(&args),
        Command::Secret { args } => vault_cli::secret(&args),
        Command::SecretRequest { args } => vault_cli::secret_request(&args),
        Command::Switch { args } => switch_cli::run(&args),
        Command::Settings { args } => settings_cli::run(&args),
        Command::Consent { args } => consent_cli::run(&args, false),
        Command::Consents { args } => consent_cli::run(&args, true),
        Command::Read { name, args }
            if name == "accounts" && args.first().is_some_and(|w| accounts_cli::handles(w)) =>
        {
            accounts_cli::run(&args)
        }
        Command::Read { name, args }
            if name == "versions" && args.first().map(String::as_str) == Some("update") =>
        {
            versions_cli::update(&args[1..])
        }
        Command::Read { name, args }
            if name == "semantic" && args.first().is_some_and(|w| semantic_cli::handles(w)) =>
        {
            semantic_cli::dispatch(&args)
        }
        Command::Read { name, args } => reads_cli::run(&name, &args),
        Command::Machines { args } => machines_cli::run(&args),
        Command::Bot { args } => bots_cli::run(&args),
        Command::Work { args } => work_cli::run(&args),
        Command::Project { args } => project_cli::run(&args),
        Command::Github { args } => github_cli::run(&args),
        Command::Checks { args } => checks_cli::run(&args),
        Command::File { args } => file_cli::run(&args),
        Command::Delivery { args } => delivery_cli::run(&args),
        Command::Outputs { args } => outputs_cli::run_list(&args),
        Command::Output { args } => outputs_cli::run(&args),
        Command::Network { args } => network_cli::run(&args),
        Command::Install { args } => install_cli::run(&args),
        Command::CheckUpdates { args } => versions_cli::check_updates(&args),
        Command::Update { args } => update_cli::run(&args),
        Command::Watch { args } => watch_cli::run(&args),
        Command::Mine { read, args } => mine_cli::run(read, &args),
        Command::Shells { args } => shells_cli::run(&args),
        Command::ClaudeMcp { args } => claude_mcp_cli::run(&args),
        Command::Chat { args } => chat_cli::run(&args),
        Command::Cluster { args } => match args.first().map(String::as_str) {
            Some(word) if cluster_admin_cli::handles(word) => cluster_admin_cli::run(&args),
            _ => cluster_cli::run(&args),
        },
        Command::Lanes { args } => accounts_cli::run_lanes(&args),
        Command::Session { args } => match args.first().map(String::as_str) {
            Some("reload") => reload_cli::run(&args),
            _ => session_cli::run(&args),
        },
        Command::Dispatch { args } => jobs_cli::dispatch(&args),
        Command::Jobs { args } => jobs_cli::jobs(&args),
        Command::Job { args } => jobs_cli::job(&args),
        Command::Ask { args } => ask_cli::run_ask(&args, None),
        Command::Asks { args } => ask_cli::run_asks(&args, None),
        Command::Answer { args } => ask_cli::run_answer(&args, None),
        Command::Service { action, dir } => service::run_service(action, dir.as_deref()),
        Command::AgySidecar => with_env_layout(None, agy_sidecar_run::run),
        Command::AgyHook { event } => with_env_layout(None, |l| agy_hook_run::run(l, &event)),
        Command::HookFence => with_env_layout(None, hook_fence::run),
        Command::HookGuard => with_env_layout(None, hook_guard::run),
        Command::HookGate => with_env_layout(None, hook_gate::run),
        Command::HookBot { run, fetch } => hook_bots::main(&run, fetch),
        Command::Hook { socket } => with_env_layout(socket.as_deref(), hook::run),
    }
}

fn layout_for(socket: Option<&Path>) -> Option<Layout> {
    let layout = Layout::from_env(socket);
    if layout.is_none() {
        eprintln!("notchling: no home folder in the environment, so no data folder");
    }
    layout
}

fn run_daemon(socket: Option<&Path>) -> i32 {
    let Some(layout) = layout_for(socket) else {
        return 1;
    };
    signals::install();
    match daemon::run(
        layout,
        daemon::DaemonOptions::default(),
        &signals::stop_requested,
    ) {
        Ok(()) => 0,
        Err(e @ daemon::DaemonError::AlreadyRunning(_)) => {
            eprintln!("notchling: {e}");
            0
        }
        Err(e) => {
            eprintln!("notchling: {e}");
            1
        }
    }
}
