use super::choices::{
    AgentResult, AgentTool, Answerer, AskMode, AskThen, AskerKind, ConsentAction, ConsentAnswerOn,
    ConsentKind, ConsentThen, DoneOrFailed, FailWhy, SayGrantThen, SwitchName, ToolName,
};
use super::settings::SettingKey;
use crate::field::{Count, ErrorCode, Hex, Millis, Op, Tokens, Tool, Version};
use crate::field_ref::{
    Account, Agent, Consent, Device, Folder, Grant, Job, Lane, Machine, Model, Organization, Page,
    Ref, Secret, Session,
};
use crate::spec::{AgentsRead, Durability, Group, Level, Lock, Proc};

log_choice! {
    pub enum ReplyVia {
        Chat = "chat",
        Notch = "notch",
        Phone = "phone",
        Held = "held",
        Agent = "agent",
    }
}

log_choice! {
    pub enum ReviewState {
        Allow = "allow",
        Deny = "deny",
        Ask = "ask",
    }
}

log_choice! {
    pub enum SendResult {
        Sent = "sent",
        Failed = "failed",
    }
}

log_choice! {
    pub enum RespawnEnd {
        Refused = "refused",
        TimedOut = "timed_out",
    }
}

log_choice! {
    pub enum HeldThen {
        SentAtTurnEnd = "sent_at_turn_end",
        Replaced = "replaced",
        Cancelled = "cancelled",
        SessionGone = "session_gone",
    }
}

log_choice! {
    pub enum OutboxThen {
        Queued = "queued",
        InQueue = "in_queue",
        Sent = "sent",
        Unsure = "unsure",
        Box = "box",
        Stopped = "stopped",
        Gone = "gone",
        Edited = "edited",
        Removed = "removed",
        Discarded = "discarded",
        SessionRemoved = "session_removed",
        RestoredUnsure = "restored_unsure",
        Noticed = "noticed",
        Combined = "combined",
        Aside = "aside",
        MarkedSent = "marked_sent",
        Joined = "joined",
    }
}

log_choice! {
    pub enum StuckGuess {
        NoDequeueSeen = "no_dequeue_seen",
        ClaudeRestarted = "claude_restarted",
        StillWorking = "still_working",
        BashInputUnmatched = "bash_input_unmatched",
    }
}

log_choice! {
    pub enum PromptKind {
        Question = "question",
        Permission = "permission",
        Plan = "plan",
    }
}

log_choice! {
    pub enum AnswerKind {
        AllowOnce = "allow_once",
        AllowAlways = "allow_always",
        Deny = "deny",
        Picked = "option",
        Typed = "typed",
    }
}

log_choice! {
    pub enum AnswerSurface {
        Chat = "chat",
        Notch = "notch",
        Phone = "phone",
    }
}

log_choice! {
    pub enum ControlAction {
        New = "new",
        Stop = "stop",
        Remove = "remove",
        Move = "move",
        MoveAll = "move_all",
        TrustFolder = "trust_folder",
        Interrupt = "interrupt",
        TakeBack = "take_back",
        SlashCommand = "slash_command",
    }
}

log_choice! {
    pub enum HookEvent {
        PermissionRequest = "permission_request",
        PreToolUse = "pre_tool_use",
        PostToolUse = "post_tool_use",
        PostToolUseFailure = "post_tool_use_failure",
        Notification = "notification",
        Stop = "stop",
        SessionStart = "session_start",
    }
}

log_choice! {
    pub enum HookOutcome {
        AskedApp = "asked_app",
        PassedNoApp = "passed_no_app",
        PassedActingOff = "passed_acting_off",
        PassedTooBig = "passed_too_big",
        PassedTimeout = "passed_timeout",
        RefusedNotDescendant = "refused_not_descendant",
    }
}

log_choice! {
    pub enum TurnResult {
        Done = "done",
        Failed = "failed",
        Stopped = "stopped",
    }
}

log_choice! {
    pub enum PageAction {
        Published = "published",
        ReadRedirected = "read_redirected",
    }
}

log_choice! {
    pub enum VersionedTool {
        Claude = "claude",
        Codex = "codex",
        Agy = "agy",
    }
}

kinds! {
    group: Group::Agents,
    SessionReply = "session.reply", kv 1 {
        title: "Messages Sent",
        records: "A message was typed into a session: where it came from, how long it was, and whether it arrived.",
        why: "Shows what was sent to which agent and from where. The text itself is never recorded.",
        default: On,
        lock: Lock::Toggle,
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::CommitFromAgent,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            via: ReplyVia,
            chars: Count,
            images: Count,
            result: SendResult,
            why: Option<FailWhy>,
            waited_ms: Option<Millis>,
            respawn: Option<RespawnEnd>,
        }
    }
    SessionReplyHeld = "session.reply_held", kv 1 {
        title: "Messages Held",
        records: "A message was kept until the turn ended, and what happened to it then.",
        why: "Shows that a message you typed while an agent was working was not lost.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            then: HeldThen,
        }
    }
    SessionOutbox = "session.outbox", kv 1 {
        title: "Outbox",
        records: "A message entered or left a session's Outbox, and why.",
        why: "Shows that a message waited, was sent, or needs you, without its text.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            then: OutboxThen,
            chars: Count,
            via: ReplyVia,
        }
    }
    SessionAsk = "session.ask", kv 1 {
        title: "Questions Asked",
        records: "An agent asked a question and what happened to it, without any text.",
        why: "Shows that a question waited, was answered or was lost, and who answered.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            then: AskThen,
            asker: AskerKind,
            by: Answerer,
            mode: AskMode,
            chars: Count,
            choices: Count,
            answer_chars: Count,
            waited: Millis,
        }
    }
    SessionQueueStuck = "session.queue_stuck", kv 1 {
        title: "Messages Stuck in Queued",
        records: "A message stayed Queued for over two minutes, and the app's best guess why.",
        why: "Helps find messages that Claude Code never took, such as after it restarted.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::App],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            waited_ms: Millis,
            guess: StuckGuess,
        }
    }
    SessionAnswered = "session.answered", kv 1 {
        title: "Questions and Permissions Answered",
        records: "A question or a permission prompt from an agent was answered: which tool, what answer, and from where.",
        why: "Shows what you or your phone allowed an agent to do.",
        default: On,
        lock: Lock::Toggle,
        sinks: AUDIT | ACTIVITY,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            prompt: PromptKind,
            tool: Option<Tool>,
            answer: AnswerKind,
            by: AnswerSurface,
            device: Option<Ref<Device>>,
            waited_ms: Option<Millis>,
        }
    }
    SessionControl = "session.control", kv 1 {
        title: "Sessions Started, Stopped or Moved",
        records: "A session was started, stopped, removed, moved or sent a slash command, and how it ended.",
        why: "Shows who started, stopped or moved which session, and under which account.",
        default: On,
        lock: Lock::Toggle,
        sinks: AUDIT | ACTIVITY,
        durability: Durability::CommitFromAgent,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            action: ControlAction,
            command: Option<Tool>,
            session: Option<Ref<Session>>,
            folder: Option<Ref<Folder>>,
            account: Option<Ref<Account>>,
            result: DoneOrFailed,
        }
    }
    HookDecided = "hook.decided", kv 1 {
        title: "Prompts From Claude Code",
        records: "Why a prompt was shown in Notchling or left to Claude Code's own terminal.",
        why: "Explains why a permission prompt appeared in Notchling, or why it did not.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon, Proc::Hook],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Option<Ref<Session>>,
            event: HookEvent,
            tool: Option<Tool>,
            outcome: HookOutcome,
            waited_ms: Option<Millis>,
        }
    }
    ToolTurn = "tool.turn", kv 1 {
        title: "Codex and Antigravity Turns",
        records: "A Codex or Antigravity turn finished: the model, how long it took and how many tokens it used.",
        why: "Shows how much each delegated turn cost in time and tokens.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            tool: ToolName,
            session: Ref<Session>,
            model: Option<Ref<Model>>,
            result: TurnResult,
            duration_ms: Millis,
            tokens_in: Tokens,
            tokens_out: Tokens,
        }
    }
    DelegateJob = "delegate.job", kv 1 {
        title: "Jobs Handed to Another Tool",
        records: "An agent handed a job to Codex or Antigravity with notchling delegate, and how it ended.",
        why: "Sent by the command itself, so it is the agent's own account of what it delegated.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Cli],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            tool: ToolName,
            model: Option<Ref<Model>>,
            write: bool,
            result: DoneOrFailed,
            duration_ms: Millis,
        }
    }
    PagesSaved = "pages.saved", kv 1 {
        title: "Artifact Copies",
        records: "A page published with the Artifact tool was saved locally, or a read was redirected to the local copy.",
        why: "Shows which pages Notchling keeps a copy of, and under which account.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon, Proc::Hook],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            page: Ref<Page>,
            action: PageAction,
            account: Option<Ref<Account>>,
        }
    }
    ToolVersionSeen = "tool.version_seen", kv 1 {
        title: "Tool Versions",
        records: "The first time a Claude Code, Codex or Antigravity version was seen. The tool is never run to find out.",
        why: "Shows when a tool updated, which helps when a change in behavior needs explaining.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            tool: VersionedTool,
            version: Version,
        }
    }
    AgentCalled = "agent.called", kv 1 {
        title: "Agent Actions",
        records: "An agent asked Notchling to change, run, send or ask for something: the tool, the session, whether Notchling vouches for it and how the call ended.",
        why: "Shows everything an agent asked Notchling to do, and whether it was done, refused, failed or is waiting for you.",
        default: On,
        lock: Lock::Always("Every acting agent call is part of the audit trail."),
        sinks: AUDIT | ACTIVITY,
        durability: Durability::CommitFromAgent,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 0,
        fields {
            op: Op,
            tool: AgentTool,
            verified: bool,
            result: AgentResult,
            code: Option<ErrorCode>,
            ms: Millis,
            consent: Option<Ref<Consent>>,
            organization: Option<Ref<Organization>>,
            cmd_hash: Option<Hex>,
            out_hash: Option<Hex>,
        }
    }
    AgentConsent = "agent.consent", kv 1 {
        title: "Requests for Your Yes",
        records: "An agent's request for your yes and what happened to it: asked, answered, applied or ended. The agent's reason is never recorded.",
        why: "Shows what an agent asked you to allow, who answered, and what it did with the yes.",
        default: On,
        lock: Lock::Always("Requests for the user's yes are part of the audit trail."),
        sinks: AUDIT | ACTIVITY,
        durability: Durability::CommitFromAgent,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 0,
        fields {
            consent: Ref<Consent>,
            then: ConsentThen,
            kind: ConsentKind,
            by: Option<Answerer>,
            answer_on: ConsentAnswerOn,
            switch: Option<SwitchName>,
            key: Option<SettingKey>,
            secret: Option<Ref<Secret>>,
            session: Option<Ref<Session>>,
            machine: Option<Ref<Machine>>,
            account: Option<Ref<Account>>,
            lane: Option<Ref<Lane>>,
            job: Option<Ref<Job>>,
            action: Option<ConsentAction>,
            tool: AgentTool,
            reason_chars: Count,
            parts: Count,
            parts_allowed: Count,
            waited: Millis,
            noted: Option<bool>,
        }
    }
    AgentSayGrant = "agent.say_grant", kv 1 {
        title: "Messages Allowed for a While",
        records: "A yes that lets one session message another for a while: made, used, ended or expired. The message is never recorded.",
        why: "Shows which messages went without their own card, and under which yes.",
        default: On,
        lock: Lock::Always("Requests for the user's yes are part of the audit trail."),
        sinks: AUDIT | ACTIVITY,
        durability: Durability::CommitFromAgent,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 0,
        fields {
            grant: Ref<Grant>,
            then: SayGrantThen,
            session: Option<Ref<Session>>,
            target: Option<Ref<Session>>,
            tool: AgentTool,
            organization: Option<Ref<Organization>>,
        }
    }
    AgentNamed = "agent.named", kv 1 {
        title: "Agent Labels",
        records: "Which agent inside a session made a call, as its transcript names it. The label's text is never recorded.",
        why: "Tells the main agent from a subagent in Activity. It is a label from the transcript, not proof.",
        default: On,
        lock: Lock::Always("Every acting agent call is part of the audit trail."),
        sinks: AUDIT | ACTIVITY,
        durability: Durability::CommitFromAgent,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 0,
        fields {
            asker: AskerKind,
            agent: Option<Ref<Agent>>,
        }
    }
    AgentAutoReviewed = "agent.auto_reviewed", kv 1 {
        title: "Auto Mode Decisions",
        records: "An Auto mode call went to its reviewer model: the tool, the verdict, the model, the read role's model if it couldn't be reached, and the reason's length. The reason stays in the log.",
        why: "Shows what an agent was allowed to do while you were away, and by which model.",
        default: On,
        lock: Lock::Toggle,
        sinks: AUDIT | ACTIVITY,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::Own,
        keep_days: 30,
        fields {
            session: Ref<Session>,
            tool: Tool,
            verdict: ReviewState,
            model: Option<Ref<Model>>,
            unreached: Option<Ref<Model>>,
            reason_chars: Count,
        }
    }
}
