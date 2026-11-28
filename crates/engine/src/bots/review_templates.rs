use super::model::{CatchUp, Grant, Level, Overlap, Trigger, TriggerKind};

pub const HEADS_RECIPE: &str = "review_heads";
pub const DIGEST_RECIPE: &str = "review_digest";
pub const HEADS_CRON: &str = "0 * * * *";
pub const DIGEST_CRON: &str = "0 9 * * 1-5";
pub const REVIEW_TOOLS: &[&str] = &["Read", "Grep", "Glob"];
pub const HEADS_BUDGET_SHARE: u32 = 50;
pub const DIGEST_BUDGET_SHARE: u32 = 0;

pub struct RosterBot {
    pub bot: &'static str,
    pub enabled: bool,
}

pub struct ReviewTemplate {
    pub id: &'static str,
    pub version: u32,
    pub level: Level,
    pub roster: &'static [RosterBot],
}

pub const REVIEW_ONLY: ReviewTemplate = ReviewTemplate {
    id: "review-only",
    version: 1,
    level: Level::ReviewOnly,
    roster: &[RosterBot {
        bot: "reviewer",
        enabled: true,
    }],
};

pub const MAINTAINER: ReviewTemplate = ReviewTemplate {
    id: "maintainer",
    version: 1,
    level: Level::Active,
    roster: &[
        RosterBot {
            bot: "planner",
            enabled: false,
        },
        RosterBot {
            bot: "builder",
            enabled: false,
        },
        RosterBot {
            bot: "reviewer",
            enabled: true,
        },
        RosterBot {
            bot: "scout",
            enabled: false,
        },
    ],
};

pub const ALL: &[&ReviewTemplate] = &[&REVIEW_ONLY, &MAINTAINER];

pub fn find(id: &str) -> Option<&'static ReviewTemplate> {
    ALL.iter().copied().find(|t| t.id == id)
}

impl ReviewTemplate {
    pub fn enabled_bots(&self) -> Vec<&'static str> {
        self.roster
            .iter()
            .filter(|b| b.enabled)
            .map(|b| b.bot)
            .collect()
    }

    pub fn runs(&self, bot: &str) -> bool {
        self.roster.iter().any(|b| b.bot == bot && b.enabled)
    }
}

fn cron(id: String, project: &str, recipe: &str, expr: &str, share: u32, since: i64) -> Trigger {
    Trigger {
        id,
        bot: "reviewer".to_string(),
        project: project.to_string(),
        kind: TriggerKind::Cron {
            expr: expr.to_string(),
            tz: "UTC".to_string(),
        },
        recipe: recipe.to_string(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: share,
        on: true,
        since,
    }
}

pub fn reviewer_triggers(project: &str, since: i64) -> Vec<Trigger> {
    vec![
        cron(
            format!("{project}:reviewer:{HEADS_RECIPE}"),
            project,
            HEADS_RECIPE,
            HEADS_CRON,
            HEADS_BUDGET_SHARE,
            since,
        ),
        cron(
            format!("{project}:reviewer:{DIGEST_RECIPE}"),
            project,
            DIGEST_RECIPE,
            DIGEST_CRON,
            DIGEST_BUDGET_SHARE,
            since,
        ),
    ]
}

pub fn reviewer_grant(project: &str, card_id: &str, expires_at: i64) -> Grant {
    Grant {
        bot: "reviewer".to_string(),
        project: project.to_string(),
        tools: REVIEW_TOOLS.iter().map(|s| s.to_string()).collect(),
        paths: Vec::new(),
        network: Vec::new(),
        commands: Vec::new(),
        card_id: card_id.to_string(),
        expires_at,
    }
}
