use super::machine::State;

macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            pub fn parse(text: &str) -> Option<$name> {
                match text {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

text_enum!(Level {
    Active => "active",
    ReviewOnly => "review_only",
    Watch => "watch",
    Off => "off",
});

text_enum!(Follow {
    Pin => "pin",
    Follow => "follow",
    Ejected => "ejected",
});

text_enum!(Overlap { Skip => "skip" });

text_enum!(CatchUp { Merge => "merge" });

text_enum!(Outcome {
    Pass => "pass",
    Issues => "issues",
    Blocked => "blocked",
    Interrupted => "interrupted",
    Parked => "parked",
    Failed => "failed",
    Offline => "offline",
});

text_enum!(TaskStatus {
    Todo => "todo",
    Doing => "doing",
    Done => "done",
    Skipped => "skipped",
});

text_enum!(EventKind {
    Created => "created",
    Transitioned => "transitioned",
    RunStarted => "run_started",
    RunEnded => "run_ended",
    LeaseAcquired => "lease_acquired",
    LeaseExpired => "lease_expired",
    TaskChanged => "task_changed",
    Linked => "linked",
    Noted => "noted",
    Reported => "reported",
    Steered => "steered",
    PriorityChanged => "priority_changed",
    Seen => "seen",
    Held => "held",
    Released => "released",
    Swept => "swept",
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateRef {
    pub id: String,
    pub version: u32,
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub bot: String,
    pub project: String,
    pub organization: String,
    pub level: Level,
    pub follow: Follow,
    pub template: TemplateRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub bot: String,
    pub project: String,
    pub tools: Vec<String>,
    pub paths: Vec<String>,
    pub network: Vec<String>,
    pub commands: Vec<String>,
    pub card_id: String,
    pub expires_at: i64,
}

impl Grant {
    pub fn is_live(&self, now: i64) -> bool {
        now < self.expires_at
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    Cron { expr: String, tz: String },
    OneOff { at: i64 },
    Event { name: String },
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveHours {
    pub start_hour: u8,
    pub end_hour: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub id: String,
    pub bot: String,
    pub project: String,
    pub kind: TriggerKind,
    pub recipe: String,
    pub active_hours: Option<ActiveHours>,
    pub overlap: Overlap,
    pub catch_up: CatchUp,
    pub budget_share: u32,
    pub on: bool,
    pub since: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: String,
    pub item: Option<String>,
    pub trigger: Option<String>,
    pub machine: String,
    pub tool: String,
    pub model: String,
    pub idem_key: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub outcome: Option<Outcome>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkItem {
    pub id: String,
    pub project: String,
    pub parent: Option<String>,
    pub kind: String,
    pub title: String,
    pub state: State,
    pub owner: Option<String>,
    pub priority: String,
    pub dedupe_key: Option<String>,
    pub links: Vec<String>,
    pub created: i64,
    pub updated: i64,
    pub organization: String,
    pub origin: String,
    pub detail: Option<String>,
    pub since: i64,
    pub rev: i64,
    pub seen: i64,
    pub size: Option<String>,
    pub proposed_by: Option<String>,
    pub issue: Option<i64>,
    pub pinned_sha: Option<String>,
    pub closed: Option<i64>,
    pub until: Option<i64>,
    pub attempt: i64,
    pub held: bool,
    pub spec: Option<String>,
}

impl WorkItem {
    pub fn new(id: &str, project: &str, kind: &str, title: &str, now: i64) -> WorkItem {
        WorkItem {
            id: id.to_string(),
            project: project.to_string(),
            parent: None,
            kind: kind.to_string(),
            title: title.to_string(),
            state: State::Proposed,
            owner: None,
            priority: "normal".to_string(),
            dedupe_key: None,
            links: Vec::new(),
            created: now,
            updated: now,
            organization: String::new(),
            origin: "agent".to_string(),
            detail: None,
            since: now,
            rev: 0,
            seen: 1,
            size: None,
            proposed_by: None,
            issue: None,
            pinned_sha: None,
            closed: None,
            until: None,
            attempt: 0,
            held: false,
            spec: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub item: String,
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub order: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub item: String,
    pub holder: String,
    pub heartbeat: i64,
    pub expires: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEvent {
    pub n: i64,
    pub by: String,
    pub card: Option<String>,
    pub device: Option<String>,
    pub item: String,
    pub at: i64,
    pub kind: EventKind,
    pub from: Option<State>,
    pub to: Option<State>,
    pub run: Option<String>,
    pub count: Option<i64>,
}
