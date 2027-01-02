pub mod accounts {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn lane_holds_sessions(lane: &str, names: &str) -> String {
        say("accounts-lane-holds-sessions", &[Arg::Str(lane), Arg::Str(names)])
    }

    pub fn lane_in_use() -> &'static str {
        text("accounts-lane-in-use")
    }

    pub fn move_all_held(lane: &str, names: &str) -> String {
        say("accounts-move-all-held", &[Arg::Str(lane), Arg::Str(names)])
    }

    pub fn lane_login_kept(lane: &str) -> String {
        say("accounts-lane-login-kept", &[Arg::Str(lane)])
    }

    pub fn sessions_moving() -> &'static str {
        text("accounts-sessions-moving")
    }

    pub fn lane_folder_stays(lane: &str, path: &str, why: &str) -> String {
        say("accounts-lane-folder-stays", &[Arg::Str(lane), Arg::Str(path), Arg::Str(why)])
    }

    pub fn lane_folder_held(names: &str) -> String {
        say("accounts-lane-folder-held", &[Arg::Str(names)])
    }

    pub fn lane_folder_in_use() -> &'static str {
        text("accounts-lane-folder-in-use")
    }
}

pub mod chat {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn continued_in(name: &str) -> String {
        say("chat-continued-in", &[Arg::Str(name)])
    }

    pub fn delegated_claude(account: &str) -> String {
        say("chat-delegated-claude", &[Arg::Str(account)])
    }

    pub fn delegated_claude_bare() -> &'static str {
        text("chat-delegated-claude-bare")
    }

    pub fn slash_agent_compact() -> &'static str {
        text("chat-slash-agent-compact")
    }

    pub fn slash_agent_model() -> &'static str {
        text("chat-slash-agent-model")
    }

    pub fn slash_agent_mode() -> &'static str {
        text("chat-slash-agent-mode")
    }

    pub fn slash_agent_effort() -> &'static str {
        text("chat-slash-agent-effort")
    }

    pub fn slash_agent_todos() -> &'static str {
        text("chat-slash-agent-todos")
    }

    pub fn slash_terminal(command: &str, tool: &str) -> String {
        say("chat-slash-terminal", &[Arg::Str(command), Arg::Str(tool)])
    }

    pub fn slash_compact_nothing() -> &'static str {
        text("chat-slash-compact-nothing")
    }

    pub fn slash_model_picker(command: &str) -> String {
        say("chat-slash-model-picker", &[Arg::Str(command)])
    }

    pub fn slash_new_session(command: &str) -> String {
        say("chat-slash-new-session", &[Arg::Str(command)])
    }

    pub fn slash_delete(command: &str) -> String {
        say("chat-slash-delete", &[Arg::Str(command)])
    }

    pub fn slash_nothing(command: &str) -> String {
        say("chat-slash-nothing", &[Arg::Str(command)])
    }

    pub fn slash_use_command(command: &str) -> String {
        say("chat-slash-use-command", &[Arg::Str(command)])
    }

    pub fn folder_gone(path: &str) -> String {
        say("chat-folder-gone", &[Arg::Str(path)])
    }
}

pub mod cluster {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn update_no_notchling(name: &str) -> String {
        say("cluster-update-no-notchling", &[Arg::Str(name)])
    }

    pub fn update_changed() -> &'static str {
        text("cluster-update-changed")
    }

    pub fn update_interrupted() -> &'static str {
        text("cluster-update-interrupted")
    }

    pub fn update_step_timeout() -> &'static str {
        text("cluster-update-step-timeout")
    }

    pub fn update_password_required() -> &'static str {
        text("cluster-update-password-required")
    }
}

pub mod consent {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn autonomy_title(who: &str, project: &str, level: &str) -> String {
        say("consent-autonomy-title", &[Arg::Str(who), Arg::Str(project), Arg::Str(level)])
    }

    pub fn bots_title_forget_about(who: &str) -> String {
        say("consent-bots-title-forget-about", &[Arg::Str(who)])
    }

    pub fn bots_title_forget_all(who: &str) -> String {
        say("consent-bots-title-forget-all", &[Arg::Str(who)])
    }

    pub fn bots_title_notes(who: &str) -> String {
        say("consent-bots-title-notes", &[Arg::Str(who)])
    }

    pub fn bots_title_media_remove(who: &str) -> String {
        say("consent-bots-title-media-remove", &[Arg::Str(who)])
    }

    pub fn bots_title_media_pin(who: &str) -> String {
        say("consent-bots-title-media-pin", &[Arg::Str(who)])
    }

    pub fn bots_title_machine_pin(who: &str) -> String {
        say("consent-bots-title-machine-pin", &[Arg::Str(who)])
    }

    pub fn bots_title_bot_settings(who: &str) -> String {
        say("consent-bots-title-bot-settings", &[Arg::Str(who)])
    }

    pub fn outbox_title_edit(who: &str, name: &str) -> String {
        say("consent-outbox-title-edit", &[Arg::Str(who), Arg::Str(name)])
    }

    pub fn outbox_title_remove(who: &str, name: &str) -> String {
        say("consent-outbox-title-remove", &[Arg::Str(who), Arg::Str(name)])
    }

    pub fn outbox_title_hold(who: &str, name: &str) -> String {
        say("consent-outbox-title-hold", &[Arg::Str(who), Arg::Str(name)])
    }

    pub fn outbox_title_release(who: &str, name: &str) -> String {
        say("consent-outbox-title-release", &[Arg::Str(who), Arg::Str(name)])
    }

    pub fn outbox_title_resend(who: &str, name: &str) -> String {
        say("consent-outbox-title-resend", &[Arg::Str(who), Arg::Str(name)])
    }

    pub fn outbox_title_discard(who: &str, name: &str) -> String {
        say("consent-outbox-title-discard", &[Arg::Str(who), Arg::Str(name)])
    }

    pub fn update_app_title(who: &str, from: &str, to: &str) -> String {
        say("consent-update-app-title", &[Arg::Str(who), Arg::Str(from), Arg::Str(to)])
    }

    pub fn update_app_detail() -> &'static str {
        text("consent-update-app-detail")
    }
}

pub mod delegate {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn quota_retried(account: &str) -> String {
        say("delegate-quota-retried", &[Arg::Str(account)])
    }

    pub fn quota_tried(accounts: &str) -> String {
        say("delegate-quota-tried", &[Arg::Str(accounts)])
    }

    pub fn quota_resumed(account: &str) -> String {
        say("delegate-quota-resumed", &[Arg::Str(account)])
    }

    pub fn continue_network() -> &'static str {
        text("delegate-continue-network")
    }

    pub fn continue_resume() -> &'static str {
        text("delegate-continue-resume")
    }

    pub fn continue_restart() -> &'static str {
        text("delegate-continue-restart")
    }

    pub fn continue_said(text: &str) -> String {
        say("delegate-continue-said", &[Arg::Str(text)])
    }

    pub fn continue_handoff() -> &'static str {
        text("delegate-continue-handoff")
    }

    pub fn wrapped_up() -> &'static str {
        text("delegate-wrapped-up")
    }

    pub fn followup(command: &str) -> String {
        say("delegate-followup", &[Arg::Str(command)])
    }

    pub fn map_saved(path: &str) -> String {
        say("delegate-map-saved", &[Arg::Str(path)])
    }

    pub fn tool_codex() -> &'static str {
        text("delegate-tool-codex")
    }

    pub fn tool_agy() -> &'static str {
        text("delegate-tool-agy")
    }

    pub fn tool_claude() -> &'static str {
        text("delegate-tool-claude")
    }

    pub fn tool_off(tool: &str) -> String {
        say("delegate-tool-off", &[Arg::Str(tool)])
    }

    pub fn tool_off_note(tool: &str) -> String {
        say("delegate-tool-off-note", &[Arg::Str(tool)])
    }

    pub fn tool_off_ask(tool: &str, command: &str) -> String {
        say("delegate-tool-off-ask", &[Arg::Str(tool), Arg::Str(command)])
    }

    pub fn claude_account_off(account: &str) -> String {
        say("delegate-claude-account-off", &[Arg::Str(account)])
    }

    pub fn claude_none_on() -> &'static str {
        text("delegate-claude-none-on")
    }

    pub fn claude_account_unknown(account: &str) -> String {
        say("delegate-claude-account-unknown", &[Arg::Str(account)])
    }

    pub fn claude_account_signed_out(account: &str) -> String {
        say("delegate-claude-account-signed-out", &[Arg::Str(account)])
    }

    pub fn claude_account_bots_full(account: &str, session: &str, week: &str) -> String {
        say("delegate-claude-account-bots-full", &[Arg::Str(account), Arg::Str(session), Arg::Str(week)])
    }

    pub fn claude_account_ask(account: &str) -> String {
        say("delegate-claude-account-ask", &[Arg::Str(account)])
    }

    pub fn claude_account_signed_out_ask(account: &str) -> String {
        say("delegate-claude-account-signed-out-ask", &[Arg::Str(account)])
    }

    pub fn claude_none_on_ask() -> &'static str {
        text("delegate-claude-none-on-ask")
    }

    pub fn claude_all_out() -> &'static str {
        text("delegate-claude-all-out")
    }

    pub fn claude_all_out_at(when: &str) -> String {
        say("delegate-claude-all-out-at", &[Arg::Str(when)])
    }

    pub fn claude_all_out_ask() -> &'static str {
        text("delegate-claude-all-out-ask")
    }

    pub fn claude_more() -> &'static str {
        text("delegate-claude-more")
    }

    pub fn agy_not_tracked() -> &'static str {
        text("delegate-agy-not-tracked")
    }

    pub fn agy_save_failed() -> &'static str {
        text("delegate-agy-save-failed")
    }

    pub fn agy_not_prepared() -> &'static str {
        text("delegate-agy-not-prepared")
    }

    pub fn shell_declined_write() -> &'static str {
        text("delegate-shell-declined-write")
    }

    pub fn shell_declined_read() -> &'static str {
        text("delegate-shell-declined-read")
    }

    pub fn continue_task() -> &'static str {
        text("delegate-continue-task")
    }

    pub fn builder_run_checks(checks: &str) -> String {
        say("delegate-builder-run-checks", &[Arg::Str(checks)])
    }

    pub fn builder_windows() -> &'static str {
        text("delegate-builder-windows")
    }

    pub fn builder_command_rules() -> &'static str {
        text("delegate-builder-command-rules")
    }

    pub fn builder_commands_from(file: &str) -> String {
        say("delegate-builder-commands-from", &[Arg::Str(file)])
    }

    pub fn declined_no_edits() -> &'static str {
        text("delegate-declined-no-edits")
    }

    pub fn stalled(minutes: &str) -> String {
        say("delegate-stalled", &[Arg::Str(minutes)])
    }

    pub fn stalled_retried(first: &str, minutes: &str, account: &str) -> String {
        say("delegate-stalled-retried", &[Arg::Str(first), Arg::Str(minutes), Arg::Str(account)])
    }

    pub fn stalled_not_retried(first: &str, minutes: &str) -> String {
        say("delegate-stalled-not-retried", &[Arg::Str(first), Arg::Str(minutes)])
    }

    pub fn stalled_retry_failed(first: &str, minutes: &str) -> String {
        say("delegate-stalled-retry-failed", &[Arg::Str(first), Arg::Str(minutes)])
    }

    pub fn review_not_fixed_seat(account: &str) -> String {
        say("delegate-review-not-fixed-seat", &[Arg::Str(account)])
    }

    pub fn needs_checks() -> &'static str {
        text("delegate-needs-checks")
    }

    pub fn review_fix(round: &str, rounds: &str) -> String {
        say("delegate-review-fix", &[Arg::Str(round), Arg::Str(rounds)])
    }

    pub fn run_these_checks(commands: &str) -> String {
        say("delegate-run-these-checks", &[Arg::Str(commands)])
    }

    pub fn checks_fix(round: &str, rounds: &str) -> String {
        say("delegate-checks-fix", &[Arg::Str(round), Arg::Str(rounds)])
    }

    pub fn review_escalate(model: &str) -> String {
        say("delegate-review-escalate", &[Arg::Str(model)])
    }

    pub fn review_escalated(model: &str) -> String {
        say("delegate-review-escalated", &[Arg::Str(model)])
    }

    pub fn review_needs_person() -> &'static str {
        text("delegate-review-needs-person")
    }

    pub fn review_findings_by(by: &str) -> String {
        say("delegate-review-findings-by", &[Arg::Str(by)])
    }

    pub fn review_findings() -> &'static str {
        text("delegate-review-findings")
    }

    pub fn review_rounds(rounds: &str) -> String {
        say("delegate-review-rounds", &[Arg::Str(rounds)])
    }

    pub fn review_exhausted(rounds: &str) -> String {
        say("delegate-review-exhausted", &[Arg::Str(rounds)])
    }

    pub fn review_by_author() -> &'static str {
        text("delegate-review-by-author")
    }

    pub fn error_code(code: &str) -> String {
        say("delegate-error-code", &[Arg::Str(code)])
    }

    pub fn pool_usage_both(account: &str, session: &str, week: &str) -> String {
        say("delegate-pool-usage-both", &[Arg::Str(account), Arg::Str(session), Arg::Str(week)])
    }

    pub fn pool_usage_session(account: &str, session: &str) -> String {
        say("delegate-pool-usage-session", &[Arg::Str(account), Arg::Str(session)])
    }

    pub fn pool_usage_week(account: &str, week: &str) -> String {
        say("delegate-pool-usage-week", &[Arg::Str(account), Arg::Str(week)])
    }

    pub fn pool_usage_unknown(account: &str) -> String {
        say("delegate-pool-usage-unknown", &[Arg::Str(account)])
    }

    pub fn pool_none_has_room() -> &'static str {
        text("delegate-pool-none-has-room")
    }

    pub fn pool_every_account_out() -> &'static str {
        text("delegate-pool-every-account-out")
    }

    pub fn pool_reason_jobs(reason: &str, jobs: &str) -> String {
        say("delegate-pool-reason-jobs", &[Arg::Str(reason), Arg::Str(jobs)])
    }

    pub fn pool_reason_week(reason: &str, when: &str) -> String {
        say("delegate-pool-reason-week", &[Arg::Str(reason), Arg::Str(when)])
    }

    pub fn pool_capped_gemini(account: &str, jobs: &str) -> String {
        say("delegate-pool-capped-gemini", &[Arg::Str(account), Arg::Str(jobs)])
    }

    pub fn pool_capped_busy(account: &str, used: &str, jobs: &str) -> String {
        say("delegate-pool-capped-busy", &[Arg::Str(account), Arg::Str(used), Arg::Str(jobs)])
    }

    pub fn pool_all_busy() -> &'static str {
        text("delegate-pool-all-busy")
    }

    pub fn pool_off(account: &str) -> String {
        say("delegate-pool-off", &[Arg::Str(account)])
    }

    pub fn pool_all_off() -> &'static str {
        text("delegate-pool-all-off")
    }

    pub fn codex_home_failed(account: &str) -> String {
        say("delegate-codex-home-failed", &[Arg::Str(account)])
    }

    pub fn codex_save_failed(account: &str) -> String {
        say("delegate-codex-save-failed", &[Arg::Str(account)])
    }

    pub fn codex_seat_unsupported() -> &'static str {
        text("delegate-codex-seat-unsupported")
    }

    pub fn antigravity_remove_busy() -> &'static str {
        text("delegate-antigravity-remove-busy")
    }

    pub fn codex_seat_unsupervised(why: &str) -> String {
        say("delegate-codex-seat-unsupervised", &[Arg::Str(why)])
    }

    pub fn codex_seat_unwatched() -> &'static str {
        text("delegate-codex-seat-unwatched")
    }

    pub fn codex_session_not_copied() -> &'static str {
        text("delegate-codex-session-not-copied")
    }

    pub fn seat_full(account: &str) -> String {
        say("delegate-seat-full", &[Arg::Str(account)])
    }

    pub fn seat_unavailable(account: &str) -> String {
        say("delegate-seat-unavailable", &[Arg::Str(account)])
    }

    pub fn seat_signed_out(account: &str) -> String {
        say("delegate-seat-signed-out", &[Arg::Str(account)])
    }

    pub fn seat_attempts(accounts: &str) -> String {
        say("delegate-seat-attempts", &[Arg::Str(accounts)])
    }

    pub fn seat_skipped(reason: &str) -> String {
        say("delegate-seat-skipped", &[Arg::Str(reason)])
    }

    pub fn agent_title() -> &'static str {
        text("delegate-agent-title")
    }

    pub fn agent_no_endpoint(endpoint: &str) -> String {
        say("delegate-agent-no-endpoint", &[Arg::Str(endpoint)])
    }

    pub fn agent_needs_endpoint() -> &'static str {
        text("delegate-agent-needs-endpoint")
    }

    pub fn agent_needs_model() -> &'static str {
        text("delegate-agent-needs-model")
    }

    pub fn agent_needs_prompt() -> &'static str {
        text("delegate-agent-needs-prompt")
    }

    pub fn agent_needs_value(flag: &str) -> String {
        say("delegate-agent-needs-value", &[Arg::Str(flag)])
    }

    pub fn agent_bad_timeout() -> &'static str {
        text("delegate-agent-bad-timeout")
    }

    pub fn agent_unknown_flag(flag: &str) -> String {
        say("delegate-agent-unknown-flag", &[Arg::Str(flag)])
    }

    pub fn agent_no_folder(folder: &str) -> String {
        say("delegate-agent-no-folder", &[Arg::Str(folder)])
    }

    pub fn agent_no_result() -> &'static str {
        text("delegate-agent-no-result")
    }

    pub fn agent_exited(code: &str) -> String {
        say("delegate-agent-exited", &[Arg::Str(code)])
    }

    pub fn agent_denied(what: &str) -> String {
        say("delegate-agent-denied", &[Arg::Str(what)])
    }

    pub fn agent_endpoint_gone(endpoint: &str) -> String {
        say("delegate-agent-endpoint-gone", &[Arg::Str(endpoint)])
    }

    pub fn agent_pick_bad_file(file: &str) -> String {
        say("delegate-agent-pick-bad-file", &[Arg::Str(file)])
    }

    pub fn agent_pick_bad_role(role: &str) -> String {
        say("delegate-agent-pick-bad-role", &[Arg::Str(role)])
    }

    pub fn agent_picked(pick: &str) -> String {
        say("delegate-agent-picked", &[Arg::Str(pick)])
    }

    pub fn agent_unpicked(role: &str) -> String {
        say("delegate-agent-unpicked", &[Arg::Str(role)])
    }

    pub fn stalled_moved_tool(first: &str, minutes: &str, tool: &str) -> String {
        say("delegate-stalled-moved-tool", &[Arg::Str(first), Arg::Str(minutes), Arg::Str(tool)])
    }

    pub fn network_waiting() -> &'static str {
        text("delegate-network-waiting")
    }

    pub fn claude_reviews() -> &'static str {
        text("delegate-claude-reviews")
    }

    pub fn claude_reviews_or(first: &str, second: &str) -> String {
        say("delegate-claude-reviews-or", &[Arg::Str(first), Arg::Str(second)])
    }

    pub fn claude_reviews_final() -> &'static str {
        text("delegate-claude-reviews-final")
    }

    pub fn claude_reviews_not_writer(writer: &str, reviewer: &str) -> String {
        say("delegate-claude-reviews-not-writer", &[Arg::Str(writer), Arg::Str(reviewer)])
    }

    pub fn review_cost_off() -> &'static str {
        text("delegate-review-cost-off")
    }

    pub fn review_all_wrote() -> &'static str {
        text("delegate-review-all-wrote")
    }

    pub fn review_switch_on() -> &'static str {
        text("delegate-review-switch-on")
    }

    pub fn choice_reason(usage: &str, why: &str) -> String {
        say("delegate-choice-reason", &[Arg::Str(usage), Arg::Str(why)])
    }

    pub fn choice_why_only() -> &'static str {
        text("delegate-choice-why-only")
    }

    pub fn choice_why_resets(when: &str) -> String {
        say("delegate-choice-why-resets", &[Arg::Str(when)])
    }

    pub fn choice_why_cheaper() -> &'static str {
        text("delegate-choice-why-cheaper")
    }

    pub fn choice_why_least_used() -> &'static str {
        text("delegate-choice-why-least-used")
    }

    pub fn choice_why_other_maker() -> &'static str {
        text("delegate-choice-why-other-maker")
    }

    pub fn choice_why_no_other_maker() -> &'static str {
        text("delegate-choice-why-no-other-maker")
    }

    pub fn choice_why_marked() -> &'static str {
        text("delegate-choice-why-marked")
    }

    pub fn choice_why_known() -> &'static str {
        text("delegate-choice-why-known")
    }

    pub fn choice_why_spares_main() -> &'static str {
        text("delegate-choice-why-spares-main")
    }

    pub fn choice_why_borrowed(percent: &str) -> String {
        say("delegate-choice-why-borrowed", &[Arg::Str(percent)])
    }

    pub fn choice_why_borrowed_chat(percent: &str) -> String {
        say("delegate-choice-why-borrowed-chat", &[Arg::Str(percent)])
    }

    pub fn choice_why_borrowed_both(percent: &str, chat: &str) -> String {
        say("delegate-choice-why-borrowed-both", &[Arg::Str(percent), Arg::Str(chat)])
    }

    pub fn choice_until(reason: &str, when: &str) -> String {
        say("delegate-choice-until", &[Arg::Str(reason), Arg::Str(when)])
    }

    pub fn choice_fits() -> &'static str {
        text("delegate-choice-fits")
    }

    pub fn choice_cannot_do() -> &'static str {
        text("delegate-choice-cannot-do")
    }

    pub fn choice_wrote_it() -> &'static str {
        text("delegate-choice-wrote-it")
    }

    pub fn choice_may_have_written() -> &'static str {
        text("delegate-choice-may-have-written")
    }

    pub fn choice_off() -> &'static str {
        text("delegate-choice-off")
    }

    pub fn choice_signed_out() -> &'static str {
        text("delegate-choice-signed-out")
    }

    pub fn choice_limit_hit() -> &'static str {
        text("delegate-choice-limit-hit")
    }

    pub fn choice_full(percent: &str) -> String {
        say("delegate-choice-full", &[Arg::Str(percent)])
    }

    pub fn choice_busy(percent: &str) -> String {
        say("delegate-choice-busy", &[Arg::Str(percent)])
    }

    pub fn choice_crowded() -> &'static str {
        text("delegate-choice-crowded")
    }

    pub fn choice_not_known() -> &'static str {
        text("delegate-choice-not-known")
    }

    pub fn choice_too_big() -> &'static str {
        text("delegate-choice-too-big")
    }

    pub fn choice_session_short() -> &'static str {
        text("delegate-choice-session-short")
    }

    pub fn choice_week_short() -> &'static str {
        text("delegate-choice-week-short")
    }

    pub fn choice_kept(needed: &str, chat: &str) -> String {
        say("delegate-choice-kept", &[Arg::Str(needed), Arg::Str(chat)])
    }

    pub fn choice_wait(role: &str, when: &str) -> String {
        say("delegate-choice-wait", &[Arg::Str(role), Arg::Str(when)])
    }

    pub fn choice_wait_unknown(role: &str) -> String {
        say("delegate-choice-wait-unknown", &[Arg::Str(role)])
    }

    pub fn choice_urgent_hint() -> &'static str {
        text("delegate-choice-urgent-hint")
    }

    pub fn choice_urgent_hint_writer() -> &'static str {
        text("delegate-choice-urgent-hint-writer")
    }

    pub fn choice_waiting_since(since: &str) -> String {
        say("delegate-choice-waiting-since", &[Arg::Str(since)])
    }

    pub fn choice_waiting_since_urgent(since: &str, when: &str) -> String {
        say("delegate-choice-waiting-since-urgent", &[Arg::Str(since), Arg::Str(when)])
    }

    pub fn choice_bot_no_room(account: &str) -> String {
        say("delegate-choice-bot-no-room", &[Arg::Str(account)])
    }

    pub fn choice_bot_no_room_ask() -> &'static str {
        text("delegate-choice-bot-no-room-ask")
    }

    pub fn choice_busy_ask() -> &'static str {
        text("delegate-choice-busy-ask")
    }

    pub fn choice_no_turn() -> &'static str {
        text("delegate-choice-no-turn")
    }

    pub fn choice_turn_closed() -> &'static str {
        text("delegate-choice-turn-closed")
    }

    pub fn choice_logins_taken() -> &'static str {
        text("delegate-choice-logins-taken")
    }

    pub fn choice_waiting_since_wrong(given: &str) -> String {
        say("delegate-choice-waiting-since-wrong", &[Arg::Str(given)])
    }

    pub fn choice_wait_job(role: &str) -> String {
        say("delegate-choice-wait-job", &[Arg::Str(role)])
    }

    pub fn choice_no_second(role: &str) -> String {
        say("delegate-choice-no-second", &[Arg::Str(role)])
    }

    pub fn choice_candidates(role: &str) -> String {
        say("delegate-choice-candidates", &[Arg::Str(role)])
    }

    pub fn choice_candidates_only_shown(role: &str) -> String {
        say("delegate-choice-candidates-only-shown", &[Arg::Str(role)])
    }

    pub fn choice_candidate(what: &str, who: &str, reason: &str) -> String {
        say("delegate-choice-candidate", &[Arg::Str(what), Arg::Str(who), Arg::Str(reason)])
    }

    pub fn choice_candidate_alone(what: &str, reason: &str) -> String {
        say("delegate-choice-candidate-alone", &[Arg::Str(what), Arg::Str(reason)])
    }

    pub fn choice_taken(why: &str) -> String {
        say("delegate-choice-taken", &[Arg::Str(why)])
    }

    pub fn choice_writer_unknown(given: &str) -> String {
        say("delegate-choice-writer-unknown", &[Arg::Str(given)])
    }
}

pub mod disk {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn clean_title(who: &str) -> String {
        say("disk-clean-title", &[Arg::Str(who)])
    }
}

pub mod github {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn permissions_off(permission: &str, project: &str) -> String {
        say("github-permissions-off", &[Arg::Str(permission), Arg::Str(project)])
    }

    pub fn permissions_issues_title() -> &'static str {
        text("github-permissions-issues-title")
    }

    pub fn permissions_issues_detail() -> &'static str {
        text("github-permissions-issues-detail")
    }

    pub fn permissions_comment_title() -> &'static str {
        text("github-permissions-comment-title")
    }

    pub fn permissions_comment_detail() -> &'static str {
        text("github-permissions-comment-detail")
    }

    pub fn permissions_push_title() -> &'static str {
        text("github-permissions-push-title")
    }

    pub fn permissions_push_detail() -> &'static str {
        text("github-permissions-push-detail")
    }

    pub fn permissions_pr_title() -> &'static str {
        text("github-permissions-pr-title")
    }

    pub fn permissions_pr_detail() -> &'static str {
        text("github-permissions-pr-detail")
    }

    pub fn permissions_merge_title() -> &'static str {
        text("github-permissions-merge-title")
    }

    pub fn permissions_merge_detail() -> &'static str {
        text("github-permissions-merge-detail")
    }

    pub fn permissions_release_title() -> &'static str {
        text("github-permissions-release-title")
    }

    pub fn permissions_release_detail() -> &'static str {
        text("github-permissions-release-detail")
    }

    pub fn permissions_off_issues() -> &'static str {
        text("github-permissions-off-issues")
    }

    pub fn permissions_off_comment() -> &'static str {
        text("github-permissions-off-comment")
    }

    pub fn permissions_off_push() -> &'static str {
        text("github-permissions-off-push")
    }

    pub fn permissions_off_pr() -> &'static str {
        text("github-permissions-off-pr")
    }

    pub fn permissions_off_merge() -> &'static str {
        text("github-permissions-off-merge")
    }

    pub fn permissions_off_release() -> &'static str {
        text("github-permissions-off-release")
    }
}

pub mod settings {
    #[allow(unused_imports)]
    use crate::words::{say, text, Arg, Num};

    pub fn autonomy_ask() -> &'static str {
        text("settings-autonomy-ask")
    }

    pub fn autonomy_tiered() -> &'static str {
        text("settings-autonomy-tiered")
    }

    pub fn autonomy_full() -> &'static str {
        text("settings-autonomy-full")
    }
}
