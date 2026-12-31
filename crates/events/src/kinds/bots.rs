use crate::field::Count;
use crate::field_ref::{Item, Job, Machine, Ref};
use crate::spec::{AgentsRead, Durability, Group, Level, Lock, Proc};

log_choice! {
    pub enum BotStep {
        Tick = "tick",
        Fired = "fired",
        Skipped = "skipped",
        Parked = "parked",
        Resumed = "resumed",
        Interrupted = "interrupted",
        Ended = "ended",
        Failed = "failed",
        Noticed = "noticed",
    }
}

log_choice! {
    pub enum BotWhy {
        NoGrant = "no_grant",
        FiveHour = "five_hour",
        Weekly = "weekly",
        Unusable = "unusable",
        NoReading = "no_reading",
        NoAccount = "no_account",
        Sessions = "sessions",
        SessionsInProject = "sessions_in_project",
        Cards = "cards",
        Lease = "lease",
        Held = "held",
        Overlap = "overlap",
        Capped = "capped",
        Budget = "budget",
        NoRecipe = "no_recipe",
        Store = "store",
        SwitchOff = "switch_off",
        NoBot = "no_bot",
        Paused = "paused",
        NoTrigger = "no_trigger",
    }
}

log_choice! {
    pub enum BuildDetail {
        Writing = "writing",
        CheckingRepro = "checking_repro",
        Checking = "checking",
        Preparing = "preparing",
        Fixing = "fixing",
        StepUp = "step_up",
        Reviewing = "reviewing",
        ReReviewing = "re_reviewing",
        Publishing = "publishing",
        Ci = "ci",
        Ready = "ready",
        Limit = "limit",
        Budget = "budget",
        Wip = "wip",
        NoMachine = "no_machine",
        LowDisk = "low_disk",
        LowMemory = "low_memory",
        SlowHere = "slow_here",
        Leftover = "leftover",
        VaultOff = "vault_off",
        NeedsNetwork = "needs_network",
        Unsaved = "unsaved",
        CiRed = "ci_red",
        TooBig = "too_big",
        Protected = "protected",
        ReproUnclear = "repro_unclear",
        ReviewSplit = "review_split",
    }
}

log_choice! {
    pub enum PublishAction {
        Push = "push",
        DraftPr = "draft_pr",
        Ready = "ready",
        Issue = "issue",
        Child = "child",
        Label = "label",
        Unlabel = "unlabel",
        Comment = "comment",
    }
}

log_choice! {
    pub enum PublishState {
        Intent = "intent",
        Done = "done",
        Failed = "failed",
        Refused = "refused",
    }
}

log_choice! {
    pub enum CheckKind {
        ReproMain = "repro_main",
        ReproBranch = "repro_branch",
        Full = "full",
        Docs = "docs",
        Flutter = "flutter",
        SelfTest = "self_test",
    }
}

log_choice! {
    pub enum CheckState {
        Queued = "queued",
        Running = "running",
        Passed = "passed",
        Failed = "failed",
        Timeout = "timeout",
        Lost = "lost",
        NoMachine = "no_machine",
    }
}

log_choice! {
    pub enum GuardStep {
        StartRefused = "start_refused",
        TextWithheld = "text_withheld",
        SessionUnmarked = "session_unmarked",
        CleanUpFailed = "clean_up_failed",
    }
}

kinds! {
    group: Group::Agents,
    BotsStep = "bots.step", kv 1 {
        title: "Maintainer Bot Steps",
        records: "The Dispatcher fired, skipped, parked, resumed, interrupted or ended a bot run, with a count and the run's id. No text from a project is recorded.",
        why: "Shows when a bot ran, why it did not, and that every parked run waited for its limit to reset.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            step: BotStep,
            why: Option<BotWhy>,
            count: Count,
            run: Option<Ref<Job>>,
        }
    }
    BotBuild = "bot.build", kv 1 {
        title: "Builder Steps",
        records: "Records the detail reached by a Builder item and the attempt number.",
        why: "Shows which step the Builder reached for each item.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            item: Ref<Item>,
            detail: BuildDetail,
            attempt: Count,
        }
    }
    BotPublish = "bot.publish", kv 1 {
        title: "Bot Publishing",
        records: "Records the publishing action and its state for a work item.",
        why: "Shows which publishing actions reached GitHub or were refused.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            item: Ref<Item>,
            action: PublishAction,
            state: PublishState,
        }
    }
    BotCheck = "bot.check", kv 1 {
        title: "Bot Checks",
        records: "Records a check kind, worker, state and attempt for a work item.",
        why: "Shows where a check ran and how it ended.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            item: Ref<Item>,
            node: Option<Ref<Machine>>,
            kind: CheckKind,
            state: CheckState,
            attempt: Count,
        }
    }
    BotGuard = "bot.guard", kv 1 {
        title: "Assistant Guard Errors",
        records: "Records that the mark of an assistant's session could not be saved or cleaned up, and what Notchling did instead. No text and no name is recorded.",
        why: "Shows why an assistant's turn or read was refused when Notchling could not write its data folder.",
        default: On,
        lock: Lock::Toggle,
        sinks: ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 30,
        fields {
            step: GuardStep,
        }
    }
}
