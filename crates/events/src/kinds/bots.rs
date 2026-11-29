use crate::field::Count;
use crate::field_ref::{Job, Ref};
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
        Sessions = "sessions",
        SessionsInProject = "sessions_in_project",
        Cards = "cards",
        Lease = "lease",
        Held = "held",
        Overlap = "overlap",
        Capped = "capped",
        NoRecipe = "no_recipe",
        Store = "store",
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
}
