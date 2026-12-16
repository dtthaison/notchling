use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;

pub const API_VERSION: u32 = 1;

pub mod ops {
    pub const HELLO: &str = "hello";
    pub const DAEMON_STATUS: &str = "daemon.status";
    pub const DAEMON_CAPABILITIES: &str = "daemon.capabilities";
    pub const SESSIONS_LIST: &str = "sessions.list";
    pub const SESSIONS_HISTORY: &str = "sessions.history";
    pub const SESSIONS_MESSAGE: &str = "sessions.message";
    pub const EVENTS_SUBSCRIBE: &str = "events.subscribe";

    pub const SESSION_REPLY: &str = "session.reply";
    pub const SESSION_ANSWER: &str = "session.answer";
    pub const SESSION_PERMISSION: &str = "session.permission";
    pub const SESSION_INTERRUPT: &str = "session.interrupt";
    pub const SESSION_STOP: &str = "session.stop";
    pub const SESSION_REMOVE: &str = "session.remove";
    pub const SESSION_TAKE_BACK: &str = "session.take_back";
    pub const SESSION_NEW: &str = "session.new";
    pub const FOLDER_TRUST: &str = "folder.trust";
    pub const SESSION_MOVE: &str = "session.move";
    pub const SESSION_COMMAND: &str = "session.command";
    pub const SESSION_HELD_DISCARD: &str = "session.held.discard";
    pub const SETTINGS_SET_ACTING: &str = "settings.set_acting";
    pub const SETTINGS_GET_ACTING: &str = "settings.get_acting";
    pub const PROMPTS_LIST: &str = "prompts.list";
    pub const PROMPTS_MINE: &str = "prompts.mine";
    pub const SESSION_QUESTION: &str = "session.question";
    pub const SESSION_SHELL_OUTPUT: &str = "session.shell_output";
    pub const SESSION_DIALOG: &str = "session.dialog";
    pub const SESSION_DIALOG_PICK: &str = "session.dialog_pick";
    pub const SESSION_DIALOG_DISMISS: &str = "session.dialog_dismiss";
    pub const SESSION_CHROME: &str = "session.chrome";
    pub const SESSION_RELOAD: &str = "session.reload";
    pub const SESSION_RELOAD_STATE: &str = "session.reload.state";
    pub const HOOK_REQUEST: &str = "hook.request";
    pub const CODEX_SEND: &str = "codex.send";
    pub const CODEX_STOP: &str = "codex.stop";
    pub const CODEX_DELETE: &str = "codex.delete";
    pub const CODEX_CHILDREN: &str = "codex.children";
    pub const AGY_SESSIONS: &str = "agy.sessions";
    pub const AGY_STATE: &str = "agy.state";
    pub const AGY_CONVERSATION: &str = "agy.conversation";
    pub const AGY_OPEN: &str = "agy.open";
    pub const AGY_SEND: &str = "agy.send";
    pub const AGY_CANCEL: &str = "agy.cancel";
    pub const AGY_SET_OPTION: &str = "agy.set_option";
    pub const AGY_PERMISSION: &str = "agy.permission";
    pub const AGY_SIDECAR_TAKE: &str = "agy.sidecar.take";
    pub const AGY_SIDECAR_REPORT: &str = "agy.sidecar.report";
    pub const AGY_SIDECAR_STATUS: &str = "agy.sidecar.status";
    pub const AGY_SIDECAR_SETUP: &str = "agy.sidecar.setup";
    pub const AGY_HOOK: &str = "agy.hook";

    pub const BRIDGE_SET: &str = "bridge.set";
    pub const BRIDGE_STATUS: &str = "bridge.status";
    pub const BRIDGE_PAIR_BEGIN: &str = "bridge.pair.begin";
    pub const BRIDGE_PAIR_ANSWER: &str = "bridge.pair.answer";
    pub const BRIDGE_DEVICES: &str = "bridge.devices";
    pub const BRIDGE_REVOKE: &str = "bridge.revoke";
    pub const BRIDGE_TUNNEL_STATUS: &str = "bridge.tunnel.status";

    pub const SEARCH_QUERY: &str = "search.query";
    pub const SEARCH_FACETS: &str = "search.facets";
    pub const PAGES_LIST: &str = "pages.list";
    pub const PAGES_FIND: &str = "pages.find";
    pub const EMBED_REFRESH: &str = "embed.refresh";
    pub const EMBED_STATUS: &str = "embed.status";
    pub const EMBED_SETTINGS: &str = "embed.settings";
    pub const EMBED_REMOVE: &str = "embed.remove";
    pub const EMBED_FETCH: &str = "embed.fetch";
    pub const EMBED_FETCH_CANCEL: &str = "embed.fetch.cancel";
    pub const EMBED_REQUEST: &str = "embed.request";

    pub const AGENT_STATE: &str = "agent.state";
    pub const AGENT_TRUST: &str = "agent.trust";
    pub const AGENT_PERMISSION: &str = "agent.permission";
    pub const AGENT_SET_OPTION: &str = "agent.set_option";
    pub const AGENT_ENDPOINTS: &str = "agent.endpoints";
    pub const AGENT_ENDPOINT_TEST: &str = "agent.endpoint.test";
    pub const AGENT_ENDPOINT_REQUEST: &str = "agent.endpoint.request";
    pub const AGENT_ENDPOINT_SAVE: &str = "agent.endpoint.save";
    pub const AGENT_ENDPOINT_REMOVE: &str = "agent.endpoint.remove";
    pub const AGENT_MCP_LIST: &str = "agent.mcp.list";
    pub const AGENT_MCP_SET: &str = "agent.mcp.set";
    pub const AGENT_MCP_REMOVE: &str = "agent.mcp.remove";
    pub const AGENT_MCP_REQUEST: &str = "agent.mcp.request";
    pub const CLAUDE_MCP_LIST: &str = "claude.mcp.list";
    pub const CLAUDE_MCP_REQUEST: &str = "claude.mcp.request";
    pub const CLAUDE_MCP_ADD: &str = "claude.mcp.add";
    pub const CLAUDE_MCP_REMOVE: &str = "claude.mcp.remove";
    pub const CLAUDE_MCP_LOGIN: &str = "claude.mcp.login";

    pub const INSTALL_PLAN: &str = "install.plan";
    pub const INSTALL_APPLY: &str = "install.apply";
    pub const INSTALL_REMOVE: &str = "install.remove";
    pub const SETTINGS_SET_SWITCH: &str = "settings.set_switch";
    pub const SETTINGS_SWITCHES: &str = "settings.switches";
    pub const SETTINGS_LIST: &str = "settings.list";
    pub const SETTINGS_GET: &str = "settings.get";
    pub const SETTINGS_SET: &str = "settings.set";
    pub const SETTINGS_ASKED: &str = "settings.asked";

    pub const ACCOUNTS_LIST: &str = "accounts.list";
    pub const ACCOUNTS_SWITCH: &str = "accounts.switch";
    pub const ACCOUNTS_ADD_BEGIN: &str = "accounts.add.begin";
    pub const ACCOUNTS_ADD_FINISH: &str = "accounts.add.finish";
    pub const ACCOUNTS_REMOVE: &str = "accounts.remove";
    pub const ACCOUNTS_MOVE_ALL: &str = "accounts.move_all";
    pub const ACCOUNTS_RESULT: &str = "accounts.result";
    pub const LANES_LIST: &str = "lanes.list";
    pub const LANES_CREATE: &str = "lanes.create";
    pub const LANES_REMOVE: &str = "lanes.remove";
    pub const LANES_SWITCH: &str = "lanes.switch";
    pub const LANES_RESTART_SERVICE: &str = "lanes.restart_service";

    pub const PROVIDERS_LIST: &str = "providers.list";
    pub const PROVIDERS_SWITCH: &str = "providers.switch";
    pub const PROVIDERS_ADD_BEGIN: &str = "providers.add.begin";
    pub const PROVIDERS_ADD_CANCEL: &str = "providers.add.cancel";
    pub const PROVIDERS_REMOVE: &str = "providers.remove";
    pub const PROVIDERS_REFRESH: &str = "providers.refresh";
    pub const PROVIDERS_USAGE: &str = "providers.usage";

    pub const VAULT_FIND: &str = "vault.find";
    pub const VAULT_USE: &str = "vault.use";
    pub const VAULT_REQUEST: &str = "vault.request";
    pub const VAULT_LIST: &str = "vault.list";
    pub const VAULT_SAVE: &str = "vault.save";
    pub const VAULT_REMOVE: &str = "vault.remove";
    pub const VAULT_APPROVAL_ANSWER: &str = "vault.approval.answer";
    pub const VAULT_REQUEST_CANCEL: &str = "vault.request.cancel";
    pub const VAULT_PENDING: &str = "vault.pending";
    pub const VAULT_ADMIN: &str = "vault.admin";

    pub const CATALOG_GET: &str = "catalog.get";
    pub const CATALOG_ROLES: &str = "catalog.roles";
    pub const MODELS_CHECK: &str = "models.check";
    pub const MODELS_UPDATE: &str = "models.update";
    pub const COST_PROFILE_GET: &str = "cost.profile.get";
    pub const COST_PROFILE_SET: &str = "cost.profile.set";
    pub const COST_SETUP_PLAN: &str = "cost.setup.plan";
    pub const COST_SETUP_APPLY: &str = "cost.setup.apply";
    pub const COST_SETUP_UNDO: &str = "cost.setup.undo";
    pub const COST_SETUP_CHECK: &str = "cost.setup.check";

    pub const INBOX_LIST: &str = "inbox.list";
    pub const INBOX_MINE: &str = "inbox.mine";
    pub const ACCOUNTS_SUMMARY: &str = "accounts.summary";
    pub const LANES_SUMMARY: &str = "lanes.summary";
    pub const LIMITS_SUMMARY: &str = "limits.summary";
    pub const LIMITS_RECHECK: &str = "limits.recheck";
    pub const ORGANIZATIONS_MINE: &str = "organizations.mine";
    pub const INBOX_ANSWER: &str = "inbox.answer";
    pub const INBOX_SEEN: &str = "inbox.seen";

    pub const GIT_STATUS: &str = "git.status";
    pub const GIT_DIFF: &str = "git.diff";
    pub const GIT_BRANCH_DIFF_STAT: &str = "git.branch_diff_stat";
    pub const GIT_BRANCH_DIFF_FILE: &str = "git.branch_diff_file";
    pub const GIT_BRANCHES: &str = "git.branches";
    pub const GIT_WORKTREES: &str = "git.worktrees";
    pub const GIT_BRANCH_LIST: &str = "git.branch_list";

    pub const ACTIVITY_LIST: &str = "activity.list";
    pub const ACTIVITY_MINE: &str = "activity.mine";
    pub const LOG_VERIFY: &str = "log.verify";
    pub const LOG_CHAIN_START: &str = "log.chain.start";
    pub const LOG_AUDIT_DELETE: &str = "log.audit.delete";

    pub const VERSIONS_GET: &str = "versions.get";
    pub const VERSIONS_WORKERS: &str = "versions.workers";
    pub const VERSIONS_CHECK: &str = "versions.check";
    pub const VERSIONS_LATEST: &str = "versions.latest";
    pub const VERSIONS_UPDATE_LOCAL: &str = "versions.update_local";

    pub const AWAKE_STATE: &str = "awake.state";

    pub const TAILSCALE_SWITCH: &str = "tailscale.switch";

    pub const CLUSTER_STATUS: &str = "cluster.status";
    pub const CLUSTER_CREATE: &str = "cluster.create";
    pub const CLUSTER_JOIN_TOKEN: &str = "cluster.join.token";
    pub const CLUSTER_JOIN: &str = "cluster.join";
    pub const CLUSTER_MEMBER_SET: &str = "cluster.member.set";
    pub const CLUSTER_REMOVE: &str = "cluster.remove";
    pub const CLUSTER_MAIN_SET: &str = "cluster.main.set";
    pub const CLUSTER_MOVE_HOME: &str = "cluster.move_home";
    pub const CLUSTER_MOVE_NOW: &str = "cluster.move.now";
    pub const CLUSTER_FOLLOW: &str = "cluster.follow";
    pub const CLUSTER_DISPATCH: &str = "cluster.dispatch";
    pub const SHELL_STOP: &str = "shell.stop";
    pub const CLUSTER_RETURN: &str = "cluster.return";
    pub const CLUSTER_FAILOVER_SET: &str = "cluster.failover.set";
    pub const CLUSTER_ALLOW_SET: &str = "cluster.allow.set";
    pub const CLUSTER_PROMOTE: &str = "cluster.promote";
    pub const CLUSTER_TAKE_BACK: &str = "cluster.take_back";
    pub const CLUSTER_CONTINUE_HERE: &str = "cluster.continue_here";
    pub const CLUSTER_SIDE_COPY_HIDE: &str = "cluster.side_copy.hide";

    pub const SESSION_SEND: &str = "session.send";
    pub const OUTBOX_LIST: &str = "outbox.list";
    pub const OUTBOX_MINE: &str = "outbox.mine";
    pub const OUTBOX_EDIT: &str = "outbox.edit";
    pub const OUTBOX_REMOVE: &str = "outbox.remove";
    pub const OUTBOX_HOLD: &str = "outbox.hold";
    pub const OUTBOX_RESEND: &str = "outbox.resend";
    pub const OUTBOX_DISCARD: &str = "outbox.discard";

    pub const CLUSTER_INVITE: &str = "cluster.invite";
    pub const CLUSTER_ADMIN_REQUEST: &str = "cluster.admin.request";
    pub const CLUSTER_ADD: &str = "cluster.add";
    pub const CLUSTER_ADD_STATUS: &str = "cluster.add.status";
    pub const ACCOUNTS_REQUEST: &str = "accounts.request";

    pub const MACHINES_LIST: &str = "machines.list";
    pub const MACHINES_CHECK: &str = "machines.check";
    pub const MACHINES_PLAN: &str = "machines.plan";
    pub const MACHINES_PEERS: &str = "machines.peers";
    pub const MACHINES_REMOTE: &str = "machines.remote";
    pub const MACHINES_REQUEST: &str = "machines.request";
    pub const MACHINES_UPDATE: &str = "machines.update";
    pub const MACHINES_UPDATE_STATUS: &str = "machines.update.status";
    pub const MACHINES_APPLY: &str = "machines.apply";
    pub const NETWORK_LIST: &str = "network.list";
    pub const INSTALL_REQUEST: &str = "install.request";
    pub const COST_REQUEST: &str = "cost.request";
    pub const VERSIONS_REQUEST: &str = "versions.request";

    pub const ASK_OPEN: &str = "ask.open";
    pub const ASK_WAIT: &str = "ask.wait";
    pub const ASK_MINE: &str = "ask.mine";
    pub const ASK_ANSWER: &str = "ask.answer";
    pub const ASK_DISMISS: &str = "ask.dismiss";
    pub const ASK_LIST: &str = "ask.list";
    pub const SHELLS_MINE: &str = "shells.mine";
    pub const SHELLS_STOP: &str = "shells.stop";
    pub const CHAT_OPEN_FILE: &str = "chat.open_file";
    pub const SETTINGS_OPEN: &str = "settings.open";
    pub const SHELLS_STUCK: &str = "shells.stuck";
    pub const CONSENT_GET: &str = "consent.get";
    pub const CONSENT_MINE: &str = "consent.mine";
    pub const CONSENT_CANCEL: &str = "consent.cancel";
    pub const CONSENT_LIST: &str = "consent.list";
    pub const CONSENT_ANSWER: &str = "consent.answer";
    pub const CONSENT_OPENED: &str = "consent.opened";
    pub const SWITCH_REQUEST: &str = "switch.request";
    pub const SWITCH_OFF: &str = "switch.off";
    pub const BOTS_PUBLISHES: &str = "bots.publishes";
    pub const BOTS_PUBLISH_PROBE: &str = "bots.publish.probe";
    pub const BOTS_CHECKS: &str = "bots.checks";
    pub const BOTS_CHECKS_PROBE: &str = "bots.checks.probe";
    pub const BOTS_MARKS: &str = "bots.marks";
    pub const BOTS_MARK_SET: &str = "bots.mark.set";
    pub const BOTS_PLACEMENT: &str = "bots.placement";
    pub const BOTS_GRANT_REQUEST: &str = "bots.grant.request";
    pub const WORK_PROOF: &str = "work.proof";
    pub const WORK_COST: &str = "work.cost";
    pub const BOTS_COST: &str = "bots.cost";
    pub const BOTS_ISSUE_OPEN: &str = "bots.issue.open";
    pub const BOTS_REPLAY: &str = "bots.replay";
    pub const BOTS_REPLAYS: &str = "bots.replays";
    pub const CLUSTER_JOB_FILES: &str = "cluster.job.files";
    pub const WORKSPACE_REMOVE: &str = "workspace.remove";
    pub const BOTS_LIST: &str = "bots.list";
    pub const BOTS_GET: &str = "bots.get";
    pub const BOTS_TRIGGERS: &str = "bots.triggers";
    pub const BOTS_RUNS: &str = "bots.runs";
    pub const BOTS_TEMPLATES: &str = "bots.templates";
    pub const BOTS_REVIEWS: &str = "bots.reviews";
    pub const BOTS_FEEDBACK: &str = "bots.feedback";
    pub const BOTS_STOP: &str = "bots.stop";
    pub const BOTS_PR_READY: &str = "bots.pr.ready";
    pub const BOTS_VERIFY: &str = "bots.verify";
    pub const BOTS_VERDICTS: &str = "bots.verdicts";
    pub const BOTS_VERIFY_SETTINGS_GET: &str = "bots.verify.settings.get";
    pub const BOTS_VERIFY_SETTINGS_REQUEST: &str = "bots.verify.settings.request";
    pub const BOTS_VERIFY_SETTINGS_APPLY: &str = "bots.verify.settings.apply";
    pub const BOTS_REVIEW_RUN: &str = "bots.review.run";
    pub const BOTS_REVIEW_SETTINGS_GET: &str = "bots.review.settings.get";
    pub const BOTS_REVIEW_SETTINGS_REQUEST: &str = "bots.review.settings.request";
    pub const BOTS_REVIEW_SETTINGS_APPLY: &str = "bots.review.settings.apply";
    pub const BOTS_WORK_STATUS_SET: &str = "bots.work_status.set";
    pub const BOTS_WORK_STATUS_APPLY: &str = "bots.work_status.apply";
    pub const BOTS_POSTS: &str = "bots.posts";
    pub const BOTS_ISSUE_STATUS_GET: &str = "bots.issue_status.get";
    pub const BOTS_VERDICT_SEND_REQUEST: &str = "bots.verdict.send.request";
    pub const BOTS_VERDICT_EDIT: &str = "bots.verdict.edit";
    pub const GITHUB_APP_GET: &str = "github.app.get";
    pub const GITHUB_APP_CHECK: &str = "github.app.check";
    pub const GITHUB_PERMISSIONS: &str = "github.permissions";
    pub const GITHUB_APP_CREATE: &str = "github.app.create";
    pub const GITHUB_APP_CREATE_PASTE: &str = "github.app.create.paste";
    pub const GITHUB_APP_LINK: &str = "github.app.link";
    pub const GITHUB_APP_FORGET: &str = "github.app.forget";
    pub const GITHUB_APP_REQUEST: &str = "github.app.request";
    pub const GITHUB_APP_FLOW: &str = "github.app.flow";
    pub const GITHUB_POLL_NOW: &str = "github.poll.now";
    pub const GITHUB_REPOS: &str = "github.repos";
    pub const GITHUB_GRANTS: &str = "github.grants";
    pub const GITHUB_ENABLE: &str = "github.enable";
    pub const GITHUB_ENABLE_APPLY: &str = "github.enable.apply";
    pub const BOTS_PROPOSE: &str = "bots.propose";
    pub const BOTS_INSTALL: &str = "bots.install";
    pub const BOTS_TRIGGER_ADD: &str = "bots.trigger.add";
    pub const BOTS_TRIGGER_UPDATE: &str = "bots.trigger.update";
    pub const BOTS_TRIGGER_REMOVE: &str = "bots.trigger.remove";
    pub const BOTS_LEVEL_SET: &str = "bots.level.set";
    pub const BOTS_PERSONAL_LIST: &str = "bots.personal.list";
    pub const BOTS_PERSONAL_INSTALL: &str = "bots.personal.install";
    pub const BOTS_PERSONAL_STOP: &str = "bots.personal.stop";
    pub const BOTS_PERSONAL_PAUSE: &str = "bots.personal.pause";
    pub const BOTS_PERSONAL_REMOVE: &str = "bots.personal.remove";
    pub const BOTS_PERSONAL_RESUME: &str = "bots.personal.resume";
    pub const BOTS_SAY: &str = "bots.say";
    pub const BOTS_TURNS: &str = "bots.turns";
    pub const BOTS_CHAT_NEW: &str = "bots.chat.new";
    pub const BOTS_SOUL_GET: &str = "bots.soul.get";
    pub const BOTS_SOUL_HISTORY: &str = "bots.soul.history";
    pub const BOTS_SOUL_APPLY: &str = "bots.soul.apply";
    pub const BOTS_MEMORY_GET: &str = "bots.memory.get";
    pub const BOTS_MEMORY_PROPOSE: &str = "bots.memory.propose";
    pub const BOTS_MEMORY_APPLY: &str = "bots.memory.apply";
    pub const BOTS_MEMORY_UNDO: &str = "bots.memory.undo";
    pub const BOTS_JOURNAL: &str = "bots.journal";
    pub const BOTS_SECRET_LIST: &str = "bots.secret.list";
    pub const BOTS_SECRET_SHARE_REQUEST: &str = "bots.secret.share.request";
    pub const BOTS_SECRET_SHARE: &str = "bots.secret.share";
    pub const BOTS_SECRET_REVOKE: &str = "bots.secret.revoke";
    pub const VAULT_USES: &str = "vault.uses";
    pub const BOTS_SECRET_REQUEST: &str = "bots.secret.request";
    pub const BOTS_CONNECTOR_TOOLS: &str = "bots.connector.tools";
    pub const BOTS_CONNECTOR_CALL: &str = "bots.connector.call";
    pub const BOTS_CHANNELS: &str = "bots.channels";
    pub const BOTS_CHANNEL_REQUEST: &str = "bots.channel.request";
    pub const BOTS_CHANNEL_ADD: &str = "bots.channel.add";
    pub const BOTS_CHANNEL_PAIR_REQUEST: &str = "bots.channel.pair.request";
    pub const BOTS_CHANNEL_PAIR: &str = "bots.channel.pair";
    pub const BOTS_CHANNEL_REMOVE: &str = "bots.channel.remove";
    pub const BOTS_SKILLS: &str = "bots.skills";
    pub const BOTS_SKILL_GET: &str = "bots.skill.get";
    pub const BOTS_SKILL_PREVIEW: &str = "bots.skill.preview";
    pub const BOTS_SKILL_REQUEST: &str = "bots.skill.request";
    pub const BOTS_SKILL_INSTALL: &str = "bots.skill.install";
    pub const BOTS_SKILL_REMOVE: &str = "bots.skill.remove";
    pub const BOTS_SKILL_OFF: &str = "bots.skill.off";
    pub const BOTS_SOUL_PROPOSE: &str = "bots.soul.propose";
    pub const BOTS_SOUL_REVERT_REQUEST: &str = "bots.soul.revert.request";
    pub const BOTS_PERSONAL_INSTALL_REQUEST: &str = "bots.personal.install.request";
    pub const BOTS_ROUTINES: &str = "bots.routines";
    pub const BOTS_DIGEST: &str = "bots.digest";
    pub const BOTS_ROUTINE_SET: &str = "bots.routine.set";
    pub const BOTS_REMINDERS: &str = "bots.reminders";
    pub const BOTS_REMINDER_ADD: &str = "bots.reminder.add";
    pub const BOTS_REMINDER_CANCEL: &str = "bots.reminder.cancel";
    pub const BOTS_MEMORY_EPISODES: &str = "bots.memory.episodes";
    pub const BOTS_MEMORY_EPISODE_GET: &str = "bots.memory.episode.get";
    pub const BOTS_MEMORY_EPISODE_FORGET: &str = "bots.memory.episode.forget";
    pub const BOTS_MEDIA_LIST: &str = "bots.media.list";
    pub const BOTS_MEDIA_GET: &str = "bots.media.get";
    pub const BOTS_MEDIA_READ: &str = "bots.media.read";
    pub const BOTS_MEDIA_THUMB: &str = "bots.media.thumb";
    pub const BOTS_MEDIA_PIN: &str = "bots.media.pin";
    pub const BOTS_PIN: &str = "bots.pin";
    pub const BOTS_WHERE: &str = "bots.where";
    pub const BOTS_MEDIA_PUT: &str = "bots.media.put";
    pub const BOTS_MEDIA_REMOVE: &str = "bots.media.remove";
    pub const BOTS_GENERATORS: &str = "bots.generators";
    pub const BOTS_PAGE_MAKE: &str = "bots.page.make";
    pub const BOTS_PAGES: &str = "bots.pages";
    pub const BOTS_PAGE_REMOVE: &str = "bots.page.remove";
    pub const BOTS_PAGE_PUBLISH_REQUEST: &str = "bots.page.publish.request";
    pub const BOTS_PAGE_PUBLISH: &str = "bots.page.publish";
    pub const BOTS_EVAL_RUN: &str = "bots.eval.run";
    pub const BOTS_ACTIONS: &str = "bots.actions";
    pub const BOTS_ACTION_PROPOSE: &str = "bots.action.propose";
    pub const BOTS_ACTION_DECIDE: &str = "bots.action.decide";
    pub const BOTS_ACTION_GRANT_REVOKE: &str = "bots.action.grant.revoke";
    pub const BOTS_MEMORY_SEARCH: &str = "bots.memory.search";
    pub const BOTS_MEMORY_REBUILD: &str = "bots.memory.rebuild";
    pub const BOTS_MEMORY_NOTES: &str = "bots.memory.notes";
    pub const BOTS_MEMORY_NOTES_SET: &str = "bots.memory.notes.set";
    pub const BOTS_MEMORY_FORGET: &str = "bots.memory.forget";
    pub const DELIVERY_METRICS: &str = "delivery.metrics";
    pub const DELIVERY_STATUS: &str = "delivery.status";
    pub const DELIVERY_CONFIG_GET: &str = "delivery.config.get";
    pub const DELIVERY_CONFIG_SET: &str = "delivery.config.set";
    pub const DELIVERY_CONFIG_PREVIEW: &str = "delivery.config.preview";
    pub const DELIVERY_CONFIG_PROPOSE: &str = "delivery.config.propose";
    pub const DELIVERY_QUARANTINE_LIST: &str = "delivery.quarantine.list";
    pub const DELIVERY_QUARANTINE_PROPOSE: &str = "delivery.quarantine.propose";
    pub const DELIVERY_TRAIN_STATUS: &str = "delivery.train.status";
    pub const DELIVERY_TRAIN_RUN: &str = "delivery.train.run";
    pub const DELIVERY_TRAIN_HOLD: &str = "delivery.train.hold";
    pub const DELIVERY_TRAIN_RESUME: &str = "delivery.train.resume";
    pub const DELIVERY_TRAIN_ASK: &str = "delivery.train.ask";
    pub const CHECKS_SCAN: &str = "checks.scan";
    pub const CHECKS_SCORECARD: &str = "checks.scorecard";
    pub const CHECKS_CONFIG_GET: &str = "checks.config.get";
    pub const CHECKS_CONFIG_APPROVE: &str = "checks.config.approve";
    pub const CHECKS_RUN: &str = "checks.run";
    pub const CHECKS_GATE_REQUEST: &str = "checks.gate.request";
    pub const CHECKS_GATE_STATUS: &str = "checks.gate.status";
    pub const CHECKS_GATE_SET: &str = "checks.gate.set";
    pub const CHECKS_GATE_PAUSE: &str = "checks.gate.pause";
    pub const CHECKS_MISTAKES_LIST: &str = "checks.mistakes.list";
    pub const CHECKS_MISTAKES_PROPOSE: &str = "checks.mistakes.propose";
    pub const CHECKS_MISTAKES_RECORD: &str = "checks.mistakes.record";
    pub const CHECKS_MISTAKES_ANSWER: &str = "checks.mistakes.answer";
    pub const CHECKS_NIGHTLY_STATUS: &str = "checks.nightly.status";
    pub const CHECKS_NIGHTLY_RUN_NOW: &str = "checks.nightly.run_now";
    pub const CHECKS_NIGHTLY_WINDOW: &str = "checks.nightly.window";
    pub const CHECKS_EVALS_LIST: &str = "checks.evals.list";
    pub const CHECKS_EVALS_RUN: &str = "checks.evals.run";
    pub const CHECKS_EVALS_SHOW: &str = "checks.evals.show";
    pub const CHECKS_UPGRADES_LIST: &str = "checks.upgrades.list";
    pub const CHECKS_UPGRADES_START: &str = "checks.upgrades.start";
    pub const CHECKS_UPGRADES_ANSWER: &str = "checks.upgrades.answer";
    pub const CHECKS_UPGRADES_PULL: &str = "checks.upgrades.pull";
    pub const CHECKS_APPROVAL_REQUEST: &str = "checks.approval.request";
    pub const FILE_EDIT_REQUEST: &str = "file.edit_request";
    pub const FILE_EDIT_DONE: &str = "file.edit_done";
    pub const DELIVERY_TRAIN_LOG: &str = "delivery.train.log";
    pub const DELIVERY_GATE_STATUS: &str = "delivery.gate.status";
    pub const PROJECTS_LIST: &str = "projects.list";
    pub const PROJECTS_GET: &str = "projects.get";
    pub const PROJECTS_SET: &str = "projects.set";
    pub const WORK_LIST: &str = "work.list";
    pub const WORK_GET: &str = "work.get";
    pub const WORK_PROPOSE: &str = "work.propose";
    pub const WORK_TASK_ADD: &str = "work.task.add";
    pub const WORK_TASK_UPDATE: &str = "work.task.update";
    pub const WORK_NOTE: &str = "work.note";
    pub const WORK_REPORT: &str = "work.report";
    pub const WORK_APPROVE: &str = "work.approve";
    pub const WORK_REJECT: &str = "work.reject";
    pub const WORK_PARK: &str = "work.park";
    pub const WORK_STOP: &str = "work.stop";
    pub const WORK_RETRY: &str = "work.retry";
    pub const WORK_PRIORITY_SET: &str = "work.priority.set";
    pub const WORK_STEER: &str = "work.steer";
    pub const WORK_OUTPUTS: &str = "work.outputs";
    pub const WORK_OUTPUT_ADD: &str = "work.output.add";
    pub const OUTPUTS_LIST: &str = "outputs.list";
    pub const OUTPUTS_GET: &str = "outputs.get";
    pub const OUTPUTS_PIN: &str = "outputs.pin";
    pub const OUTPUTS_REMOVE: &str = "outputs.remove";
    pub const SESSION_START: &str = "session.start";
    pub const SESSION_SAY: &str = "session.say";
    pub const SESSION_UNSAY: &str = "session.unsay";
    pub const SESSION_HALT: &str = "session.halt";
    pub const SESSION_DISCARD: &str = "session.discard";
    pub const SESSION_RESUME: &str = "session.resume";
    pub const SESSION_CONTINUE: &str = "session.continue";
    pub const SESSION_CHOOSE: &str = "session.choose";
    pub const SESSION_RUN: &str = "session.run";
    pub const SESSION_PICK: &str = "session.pick";
    pub const SESSION_BROWSE: &str = "session.browse";
    pub const SESSION_TUNE: &str = "session.tune";
    pub const JOBS_MINE: &str = "jobs.mine";
    pub const JOBS_GET: &str = "jobs.get";
    pub const JOBS_TAIL: &str = "jobs.tail";
    pub const JOBS_RETURN: &str = "jobs.return";
    pub const JOBS_STOP: &str = "jobs.stop";
    pub const DELEGATE_BEGIN: &str = "delegate.begin";
    pub const DELEGATE_END: &str = "delegate.end";
    pub const DELEGATE_FOLLOWUP: &str = "delegate.followup";
    pub const DELEGATE_QUOTA: &str = "delegate.quota";
    pub const DELEGATE_QUOTA_STATUS: &str = "delegate.quota_status";
    pub const DELEGATE_CLAUDE_ACCOUNT: &str = "delegate.claude_account";
    pub const DELEGATE_CLAUDE_DONE: &str = "delegate.claude_done";
    pub const DELEGATE_CLAUDE_STARTED: &str = "delegate.claude_started";
    pub const DELEGATE_AGY_ACCOUNT: &str = "delegate.agy_account";
    pub const DELEGATE_AGY_DONE: &str = "delegate.agy_done";

    pub const ORGANIZATIONS_LIST: &str = "organizations.list";
    pub const ORGANIZATIONS_CREATE: &str = "organizations.create";
    pub const ORGANIZATIONS_RENAME: &str = "organizations.rename";
    pub const ORGANIZATIONS_COLOR_SET: &str = "organizations.color.set";
    pub const ORGANIZATIONS_FOLDERS_SET: &str = "organizations.folders.set";
    pub const ORGANIZATIONS_FOLDERS_PREVIEW: &str = "organizations.folders.preview";
    pub const ORGANIZATIONS_DELETE: &str = "organizations.delete";
}

pub mod topics {
    pub const SESSIONS: &str = "sessions";
    pub const EMBED: &str = "embed";
    pub const EMBED_CHANGED: &str = "embed.changed";
    pub const SESSIONS_CHANGED: &str = "sessions.changed";
    pub const SESSIONS_REMOTE_SHELL: &str = "sessions.remote.shell";
    pub const SESSIONS_REMOTE_CODEX: &str = "sessions.remote.codex";
    pub const CHECKS_GATE: &str = "checks.gate";
    pub const PROMPTS: &str = "prompts";
    pub const PROMPT_PENDING: &str = "prompt.pending";
    pub const PROMPT_RESOLVED: &str = "prompt.resolved";
    pub const SETTINGS: &str = "settings";
    pub const ACTING_CHANGED: &str = "settings.acting";
    pub const SWITCH_CHANGED: &str = "settings.switch";
    pub const SETTINGS_CHANGED: &str = "settings.changed";
    pub const AWAKE_CHANGED: &str = "awake.changed";
    pub const ACCOUNTS: &str = "accounts";
    pub const ACCOUNTS_CHANGED: &str = "accounts.changed";
    pub const ACCOUNTS_ADD_ENDED: &str = "accounts.add.ended";
    pub const ACCOUNTS_DONE: &str = "accounts.done";
    pub const TOOLS: &str = "tools";
    pub const CATALOG_CHANGED: &str = "catalog.changed";
    pub const CODEX_TURN: &str = "codex.turn";
    pub const SESSION_CHANGED: &str = "session.changed";
    pub const SESSION_HELD: &str = "session.held";
    pub const AGY_PERMISSION_PENDING: &str = "agy.permission.pending";
    pub const AGY_PERMISSION_RESOLVED: &str = "agy.permission.resolved";
    pub const LOG: &str = "log";
    pub const LOG_EVENT: &str = "log.event";
    pub const LOG_CHECK: &str = "log.check";
    pub const BRIDGE: &str = "bridge";
    pub const BRIDGE_PAIR_REQUEST: &str = "bridge.pair.request";
    pub const BRIDGE_CHANGED: &str = "bridge.changed";
    pub const PROVIDERS: &str = "providers";
    pub const PROVIDERS_CHANGED: &str = "providers.changed";

    pub const VAULT: &str = "vault";
    pub const VAULT_APPROVAL_PENDING: &str = "vault.approval.pending";
    pub const VAULT_APPROVAL_RESOLVED: &str = "vault.approval.resolved";
    pub const VAULT_REQUEST_PENDING: &str = "vault.request.pending";
    pub const VAULT_REQUEST_RESOLVED: &str = "vault.request.resolved";
    pub const VAULT_CHANGED: &str = "vault.changed";

    pub const INBOX: &str = "inbox";
    pub const INBOX_CHANGED: &str = "inbox.changed";
    pub const INBOX_REMOVED: &str = "inbox.removed";

    pub const VERSIONS: &str = "versions";
    pub const VERSIONS_CHANGED: &str = "versions.changed";
    pub const VERSIONS_CHECKED: &str = "versions.checked";
    pub const VERSIONS_UPDATED: &str = "versions.updated";

    pub const CLUSTER: &str = "cluster";
    pub const CLUSTER_CHANGED: &str = "cluster.changed";
    pub const CLUSTER_REFUSED: &str = "cluster.refused";

    pub const MACHINES: &str = "machines";
    pub const MACHINES_CHANGED: &str = "machines.changed";

    pub const OUTBOX: &str = "outbox";
    pub const OUTBOX_CHANGED: &str = "outbox.changed";
    pub const OUTBOX_REMOVED: &str = "outbox.removed";

    pub const CHAT: &str = "chat";
    pub const CHAT_OPEN_FILE: &str = "chat.open_file";
    pub const SETTINGS_OPEN: &str = "settings.open";

    pub const RELOADS: &str = "reloads";
    pub const RELOAD_CHANGED: &str = "reload.changed";

    pub const ASKS: &str = "asks";
    pub const ASK_CHANGED: &str = "ask.changed";
    pub const ASK_REMOVED: &str = "ask.removed";

    pub const MINE_CONSENTS: &str = "mine.consents";
    pub const MINE_ASKS: &str = "mine.asks";
    pub const MINE_INBOX: &str = "mine.inbox";
    pub const MINE_WORK: &str = "mine.work";
    pub const WORK: &str = "work";
    pub const WORK_CHANGED: &str = "work.changed";
    pub const WORK_REMOVED: &str = "work.removed";
    pub const MINE_JOBS: &str = "mine.jobs";
    pub const MINE_SESSIONS: &str = "mine.sessions";
    pub const CONSENT_CHANGED: &str = "consent.changed";
    pub const MINE_PREFIX: &str = "mine.";
    pub const SCOPED: [&str; 4] = [MINE_CONSENTS, MINE_ASKS, MINE_INBOX, MINE_WORK];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    App,
    Cli,
    Hook,
    Node,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    App,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    UnknownOp,
    Forbidden,
    NeedsApproval,
    Internal,
    Unimplemented,
    Unavailable,
    Failed,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "bad_request",
            ErrorCode::UnknownOp => "unknown_op",
            ErrorCode::Forbidden => "forbidden",
            ErrorCode::NeedsApproval => "needs_approval",
            ErrorCode::Internal => "internal",
            ErrorCode::Unimplemented => "unimplemented",
            ErrorCode::Unavailable => "unavailable",
            ErrorCode::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ApiError {
        ApiError {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> ApiError {
        self.data = Some(data);
        self
    }

    pub fn with_reason(mut self, reason: &str) -> ApiError {
        let mut data = match self.data.take() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        data.insert("reason".into(), Value::String(reason.to_string()));
        self.data = Some(Value::Object(data));
        self
    }

    pub fn with_field(mut self, name: &str, value: Value) -> ApiError {
        let mut data = match self.data.take() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        data.insert(name.into(), value);
        self.data = Some(Value::Object(data));
        self
    }

    pub fn bad_request(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorCode::BadRequest, message)
    }

    pub fn internal(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorCode::Internal, message)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for ApiError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub op: String,
    #[serde(default)]
    pub args: Value,
}

impl Request {
    pub fn parse(line: &[u8]) -> Result<Request, (u64, ApiError)> {
        let value: Value = serde_json::from_slice(line)
            .map_err(|e| (0, ApiError::bad_request(format!("not JSON: {e}"))))?;
        let id = value.get("id").and_then(Value::as_u64).unwrap_or(0);
        serde_json::from_value(value)
            .map_err(|e| (id, ApiError::bad_request(format!("not a request: {e}"))))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub client: ClientKind,
    pub version: String,
    pub api: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloReply {
    pub api: u32,
    pub daemon: String,
    pub tier: Tier,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCounts {
    pub app: u32,
    pub cli: u32,
    pub hook: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatus {
    pub version: String,
    pub pid: u32,
    pub uptime_secs: u64,
    pub clients: ClientCounts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscribe {
    pub topics: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub event: String,
    #[serde(default)]
    pub data: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Reply {
        id: u64,
        result: Result<Value, ApiError>,
    },
    Event(Event),
}

impl Incoming {
    pub fn parse(line: &[u8]) -> Result<Incoming, String> {
        let value: Value = serde_json::from_slice(line).map_err(|e| format!("not JSON: {e}"))?;
        let Value::Object(mut map) = value else {
            return Err("not an object".into());
        };
        if let Some(name) = map.get("event").and_then(Value::as_str) {
            let event = name.to_string();
            let data = map.remove("data").unwrap_or(Value::Null);
            return Ok(Incoming::Event(Event { event, data }));
        }
        let id = map
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("a reply without an id")?;
        if let Some(err) = map.remove("err") {
            let err: ApiError =
                serde_json::from_value(err).map_err(|e| format!("a bad error: {e}"))?;
            return Ok(Incoming::Reply {
                id,
                result: Err(err),
            });
        }
        match map.remove("ok") {
            Some(ok) => Ok(Incoming::Reply { id, result: Ok(ok) }),
            None => Err("a reply with neither ok nor err".into()),
        }
    }
}

pub fn ok_reply(id: u64, result: Value) -> Value {
    json!({ "id": id, "ok": result })
}

pub fn err_reply(id: u64, error: &ApiError) -> Value {
    let mut err = json!({ "code": error.code.as_str(), "message": error.message });
    if let (Some(data), Some(map)) = (&error.data, err.as_object_mut()) {
        map.insert("data".to_owned(), data.clone());
    }
    json!({ "id": id, "err": err })
}

pub fn event_line(event: &str, data: &Value) -> Value {
    json!({ "event": event, "data": data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outbox_names_are_on_the_wire() {
        assert_eq!(ops::SESSION_SEND, "session.send");
        assert_eq!(ops::OUTBOX_LIST, "outbox.list");
        assert_eq!(ops::OUTBOX_EDIT, "outbox.edit");
        assert_eq!(ops::OUTBOX_REMOVE, "outbox.remove");
        assert_eq!(ops::OUTBOX_RESEND, "outbox.resend");
        assert_eq!(ops::OUTBOX_DISCARD, "outbox.discard");
        assert_eq!(ops::OUTBOX_HOLD, "outbox.hold");
        assert_eq!(topics::OUTBOX, "outbox");
        assert_eq!(topics::OUTBOX_CHANGED, "outbox.changed");
        assert_eq!(topics::OUTBOX_REMOVED, "outbox.removed");
    }

    #[test]
    fn the_ask_names_are_on_the_wire() {
        assert_eq!(ops::ASK_OPEN, "ask.open");
        assert_eq!(ops::ASK_WAIT, "ask.wait");
        assert_eq!(ops::ASK_MINE, "ask.mine");
        assert_eq!(ops::ASK_ANSWER, "ask.answer");
        assert_eq!(ops::ASK_DISMISS, "ask.dismiss");
        assert_eq!(ops::ASK_LIST, "ask.list");
        assert_eq!(topics::ASKS, "asks");
        assert_eq!(topics::ASK_CHANGED, "ask.changed");
        assert_eq!(topics::ASK_REMOVED, "ask.removed");
    }

    #[test]
    fn a_request_reads_with_default_args() {
        let r = Request::parse(br#"{"id":7,"op":"sessions.list"}"#).unwrap();
        assert_eq!(r.id, 7);
        assert_eq!(r.op, "sessions.list");
        assert_eq!(r.args, Value::Null);
    }

    #[test]
    fn a_bad_request_keeps_its_id_when_it_has_one() {
        let (id, e) = Request::parse(br#"{"id":9,"op":5}"#).unwrap_err();
        assert_eq!(id, 9);
        assert_eq!(e.code, ErrorCode::BadRequest);
        let (id, _) = Request::parse(b"\xff\xfe garbage").unwrap_err();
        assert_eq!(id, 0);
    }

    #[test]
    fn replies_and_events_round_trip() {
        let ok = serde_json::to_vec(&ok_reply(3, json!(null))).unwrap();
        assert_eq!(
            Incoming::parse(&ok).unwrap(),
            Incoming::Reply {
                id: 3,
                result: Ok(Value::Null)
            }
        );
        let e = ApiError::new(ErrorCode::NeedsApproval, "no app attached");
        let err = serde_json::to_vec(&err_reply(4, &e)).unwrap();
        assert_eq!(
            Incoming::parse(&err).unwrap(),
            Incoming::Reply {
                id: 4,
                result: Err(e)
            }
        );
        let ev = serde_json::to_vec(&event_line("sessions.changed", &json!([1]))).unwrap();
        assert_eq!(
            Incoming::parse(&ev).unwrap(),
            Incoming::Event(Event {
                event: "sessions.changed".into(),
                data: json!([1])
            })
        );
    }

    #[test]
    fn an_error_may_carry_data_and_one_without_still_reads_the_old_way() {
        let plain = ApiError::new(ErrorCode::Failed, "no");
        assert_eq!(
            err_reply(2, &plain),
            json!({"id": 2, "err": {"code": "failed", "message": "no"}}),
            "nothing is added when there is no data"
        );
        let held = ApiError::new(ErrorCode::Failed, "no").with_data(json!({"box": "a draft"}));
        let line = serde_json::to_vec(&err_reply(5, &held)).unwrap();
        assert_eq!(
            Incoming::parse(&line).unwrap(),
            Incoming::Reply {
                id: 5,
                result: Err(held)
            }
        );
        let old = br#"{"id":6,"err":{"code":"failed","message":"no"}}"#;
        assert_eq!(
            Incoming::parse(old).unwrap(),
            Incoming::Reply {
                id: 6,
                result: Err(plain)
            }
        );
    }

    #[test]
    fn error_codes_are_the_wire_names() {
        let text = serde_json::to_string(&ErrorCode::NeedsApproval).unwrap();
        assert_eq!(text, "\"needs_approval\"");
        for code in [
            ErrorCode::BadRequest,
            ErrorCode::UnknownOp,
            ErrorCode::Forbidden,
            ErrorCode::NeedsApproval,
            ErrorCode::Internal,
        ] {
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                Value::String(code.as_str().into())
            );
        }
    }

    #[test]
    fn the_m3_codes_are_wire_names_too() {
        for (code, name) in [
            (ErrorCode::Unimplemented, "unimplemented"),
            (ErrorCode::Unavailable, "unavailable"),
            (ErrorCode::Failed, "failed"),
        ] {
            assert_eq!(code.as_str(), name);
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                Value::String(name.into())
            );
        }
        assert_eq!(ops::SETTINGS_SET_ACTING, "settings.set_acting");
        assert_eq!(ops::HOOK_REQUEST, "hook.request");
        assert_eq!(ops::INSTALL_PLAN, "install.plan");
        assert_eq!(ops::INSTALL_APPLY, "install.apply");
        assert_eq!(ops::INSTALL_REMOVE, "install.remove");
        assert_eq!(topics::PROMPT_PENDING, "prompt.pending");
        assert_eq!(topics::PROMPT_RESOLVED, "prompt.resolved");
    }

    #[test]
    fn the_phase_8_ops_and_topics_keep_their_names() {
        for (have, want) in [
            (ops::MACHINES_LIST, "machines.list"),
            (ops::MACHINES_CHECK, "machines.check"),
            (ops::MACHINES_PLAN, "machines.plan"),
            (ops::MACHINES_PEERS, "machines.peers"),
            (ops::MACHINES_REMOTE, "machines.remote"),
            (ops::MACHINES_REQUEST, "machines.request"),
            (ops::MACHINES_UPDATE, "machines.update"),
            (ops::MACHINES_UPDATE_STATUS, "machines.update.status"),
            (ops::CLUSTER_ADD, "cluster.add"),
            (ops::CLUSTER_ADD_STATUS, "cluster.add.status"),
            (ops::MACHINES_APPLY, "machines.apply"),
            (ops::NETWORK_LIST, "network.list"),
            (ops::INSTALL_REQUEST, "install.request"),
            (ops::COST_REQUEST, "cost.request"),
            (ops::VERSIONS_REQUEST, "versions.request"),
            (ops::EMBED_REQUEST, "embed.request"),
            (ops::AGENT_STATE, "agent.state"),
            (ops::AGENT_TRUST, "agent.trust"),
            (ops::AGENT_PERMISSION, "agent.permission"),
            (ops::AGENT_SET_OPTION, "agent.set_option"),
            (ops::AGENT_ENDPOINTS, "agent.endpoints"),
            (ops::AGENT_ENDPOINT_TEST, "agent.endpoint.test"),
            (ops::AGENT_ENDPOINT_REQUEST, "agent.endpoint.request"),
            (ops::AGENT_ENDPOINT_SAVE, "agent.endpoint.save"),
            (ops::AGENT_ENDPOINT_REMOVE, "agent.endpoint.remove"),
            (ops::AGENT_MCP_LIST, "agent.mcp.list"),
            (ops::AGENT_MCP_SET, "agent.mcp.set"),
            (ops::AGENT_MCP_REMOVE, "agent.mcp.remove"),
            (ops::AGENT_MCP_REQUEST, "agent.mcp.request"),
            (ops::CLAUDE_MCP_LIST, "claude.mcp.list"),
            (ops::CLAUDE_MCP_REQUEST, "claude.mcp.request"),
            (ops::CLAUDE_MCP_ADD, "claude.mcp.add"),
            (ops::CLAUDE_MCP_REMOVE, "claude.mcp.remove"),
            (ops::CLAUDE_MCP_LOGIN, "claude.mcp.login"),
            (topics::MACHINES, "machines"),
            (topics::MACHINES_CHANGED, "machines.changed"),
        ] {
            assert_eq!(have, want);
        }
    }

    #[test]
    fn hello_reads_the_plan_shape() {
        let h: Hello =
            serde_json::from_str(r#"{"client":"cli","version":"0.1.0","api":1}"#).unwrap();
        assert_eq!(h.client, ClientKind::Cli);
        let r = HelloReply {
            api: 1,
            daemon: "0.1.0".into(),
            tier: Tier::Agent,
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"api":1,"daemon":"0.1.0","tier":"agent"})
        );
    }
}
