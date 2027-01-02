use sha2::{Digest, Sha256};

use super::model::{
    CatchUp, Follow, Grant, Instance, Level, Overlap, TemplateRef, Trigger, TriggerKind,
};

pub const HEADS_RECIPE: &str = "review_heads";
pub const DIGEST_RECIPE: &str = "review_digest";
pub const HEADS_CRON: &str = "0 * * * *";
pub const DIGEST_CRON: &str = "0 9 * * 1-5";
pub const HEADS_BUDGET_SHARE: u32 = 50;
pub const DIGEST_BUDGET_SHARE: u32 = 0;
pub const REVIEW_TOOLS: &[&str] = &[];
pub const PLAN_RECIPE: &str = "plan";
pub const PLAN_QUEUE_RECIPE: &str = "plan_queue";
pub const PLAN_QUEUE_CRON: &str = "*/5 * * * *";
pub const PLAN_BUDGET_SHARE: u32 = 50;
pub const BUILD_BUG_RECIPE: &str = "build_bug";
pub const BUILD_FEATURE_RECIPE: &str = "build_feature";
pub const BUILD_DOCS_RECIPE: &str = "build_docs";
pub const BUILD_BUDGET_SHARE: u32 = 33;
pub const ITEM_STATE_PREFIX: &str = "item.state:";
pub const VERIFY_HEADS_RECIPE: &str = "verify_heads";
pub const VERIFY_HEADS_CRON: &str = "0 * * * *";
pub const VERIFY_HEADS_BUDGET_SHARE: u32 = 50;

pub struct Schedule {
    pub recipe: &'static str,
    pub cron: &'static str,
    pub share: u32,
}

pub struct ItemSchedule {
    pub recipe: &'static str,
    pub state: &'static str,
    pub share: u32,
}

pub struct BotSpec {
    pub bot: &'static str,
    pub recipe: &'static str,
    pub enabled: bool,
    pub was_locked: bool,
    pub only_active: bool,
    pub tools: &'static [&'static str],
    pub commands: &'static [&'static str],
    pub project_paths: bool,
    pub schedules: &'static [Schedule],
    pub items: &'static [ItemSchedule],
}

pub struct Template {
    pub id: &'static str,
    pub version: u32,
    pub level: Level,
    pub bots: &'static [BotSpec],
}

pub const GRANT_TTL_MS: i64 = 14 * 86_400_000;

const REVIEWER: BotSpec = BotSpec {
    bot: "reviewer",
    recipe: HEADS_RECIPE,
    enabled: true,
    was_locked: false,
    only_active: false,
    tools: REVIEW_TOOLS,
    commands: &[],
    project_paths: false,
    schedules: &[
        Schedule {
            recipe: HEADS_RECIPE,
            cron: HEADS_CRON,
            share: HEADS_BUDGET_SHARE,
        },
        Schedule {
            recipe: DIGEST_RECIPE,
            cron: DIGEST_CRON,
            share: DIGEST_BUDGET_SHARE,
        },
    ],
    items: &[],
};
const PLANNER: BotSpec = BotSpec {
    bot: "planner",
    recipe: "plan",
    enabled: true,
    was_locked: true,
    only_active: true,
    tools: &["Read", "Grep", "Glob"],
    commands: &[
        "git log",
        "rg",
        "notchling work task",
        "notchling work note",
        "notchling work report",
        "notchling work propose",
    ],
    project_paths: true,
    schedules: &[Schedule {
        recipe: PLAN_QUEUE_RECIPE,
        cron: PLAN_QUEUE_CRON,
        share: 0,
    }],
    items: &[
        ItemSchedule {
            recipe: PLAN_RECIPE,
            state: "queued",
            share: PLAN_BUDGET_SHARE,
        },
        ItemSchedule {
            recipe: PLAN_RECIPE,
            state: "planning",
            share: PLAN_BUDGET_SHARE,
        },
    ],
};
const BUILDER: BotSpec = BotSpec {
    bot: "builder",
    recipe: "build",
    enabled: true,
    was_locked: true,
    only_active: true,
    tools: &["Read", "Grep", "Glob", "Edit", "Write"],
    commands: &[
        "notchling work task",
        "notchling work note",
        "notchling work report",
    ],
    project_paths: true,
    schedules: &[],
    items: &[
        ItemSchedule {
            recipe: BUILD_BUG_RECIPE,
            state: "building",
            share: BUILD_BUDGET_SHARE,
        },
        ItemSchedule {
            recipe: BUILD_FEATURE_RECIPE,
            state: "building",
            share: BUILD_BUDGET_SHARE,
        },
        ItemSchedule {
            recipe: BUILD_DOCS_RECIPE,
            state: "building",
            share: BUILD_BUDGET_SHARE,
        },
    ],
};
const SCOUT: BotSpec = BotSpec {
    bot: "scout",
    recipe: "scout",
    enabled: false,
    was_locked: true,
    only_active: true,
    tools: &["Read", "Grep", "Glob"],
    commands: &["notchling work note", "notchling work propose"],
    project_paths: true,
    schedules: &[],
    items: &[],
};
const VERIFIER: BotSpec = BotSpec {
    bot: "verifier",
    recipe: VERIFY_HEADS_RECIPE,
    enabled: true,
    was_locked: false,
    only_active: false,
    tools: &[],
    commands: &[],
    project_paths: false,
    schedules: &[Schedule {
        recipe: VERIFY_HEADS_RECIPE,
        cron: VERIFY_HEADS_CRON,
        share: VERIFY_HEADS_BUDGET_SHARE,
    }],
    items: &[],
};

pub const TEMPLATES: &[Template] = &[
    Template {
        id: "review-only",
        version: 1,
        level: Level::ReviewOnly,
        bots: &[REVIEWER],
    },
    Template {
        id: "maintainer",
        version: 1,
        level: Level::Active,
        bots: &[PLANNER, BUILDER, REVIEWER, SCOUT, VERIFIER],
    },
];

pub fn planner() -> &'static BotSpec {
    &PLANNER
}

pub fn builder() -> &'static BotSpec {
    &BUILDER
}

pub fn verifier() -> &'static BotSpec {
    &VERIFIER
}

pub fn bot_runs(bot: &str) -> bool {
    let mut seen = false;
    for spec in TEMPLATES.iter().flat_map(|t| t.bots.iter()) {
        if spec.bot == bot {
            seen = true;
            if spec.enabled {
                return true;
            }
        }
    }
    !seen
}

pub fn only_active(bot: &str, recipe: &str) -> bool {
    TEMPLATES
        .iter()
        .flat_map(|t| t.bots.iter())
        .filter(|spec| spec.only_active)
        .any(|spec| spec.bot == bot || spec.has_recipe(recipe))
}

pub fn level_allows(bot: &str, recipe: &str, level: Level) -> bool {
    match level {
        Level::Active => true,
        Level::ReviewOnly | Level::Watch => !only_active(bot, recipe),
        Level::Off => false,
    }
}

pub fn find(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

pub fn hash_of(template: &Template) -> String {
    let mut text = format!("{}:{}", template.id, template.version);
    for b in template.bots {
        text.push_str(&format!(
            "|{}:{}:{}",
            b.bot,
            b.tools.join(","),
            b.commands.join(",")
        ));
    }
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

impl BotSpec {
    fn has_recipe(&self, recipe: &str) -> bool {
        self.recipe == recipe
            || self.schedules.iter().any(|s| s.recipe == recipe)
            || self.items.iter().any(|i| i.recipe == recipe)
    }

    pub fn triggers(&self, project: &str, since: i64) -> Vec<Trigger> {
        let mut out: Vec<Trigger> = self
            .schedules
            .iter()
            .map(|schedule| Trigger {
                id: format!("{project}:{}:{}", self.bot, schedule.recipe),
                bot: self.bot.to_string(),
                project: project.to_string(),
                kind: TriggerKind::Cron {
                    expr: schedule.cron.to_string(),
                    tz: "UTC".to_string(),
                },
                recipe: schedule.recipe.to_string(),
                active_hours: None,
                overlap: Overlap::Skip,
                catch_up: CatchUp::Merge,
                budget_share: schedule.share,
                on: true,
                since,
            })
            .collect();
        out.extend(self.items.iter().map(|item| Trigger {
            id: format!("{project}:{}:{}:{}", self.bot, item.recipe, item.state),
            bot: self.bot.to_string(),
            project: project.to_string(),
            kind: TriggerKind::Event {
                name: format!("{ITEM_STATE_PREFIX}{}", item.state),
            },
            recipe: item.recipe.to_string(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: item.share,
            on: true,
            since,
        }));
        out
    }
}

impl Template {
    pub fn enabled_bots(&self) -> Vec<&'static str> {
        self.bots
            .iter()
            .filter(|b| b.enabled)
            .map(|b| b.bot)
            .collect()
    }

    pub fn runs(&self, bot: &str) -> bool {
        self.bots.iter().any(|b| b.bot == bot && b.enabled)
    }

    pub fn bot_names(&self) -> Vec<&'static str> {
        self.bots.iter().map(|b| b.bot).collect()
    }

    pub fn instances(
        &self,
        project: &str,
        organization: &str,
        only: &[String],
    ) -> Vec<(Instance, Grant)> {
        self.bots
            .iter()
            .filter(|b| only.is_empty() || only.iter().any(|o| o == b.bot))
            .map(|b| {
                let instance = Instance {
                    bot: b.bot.to_string(),
                    project: project.to_string(),
                    organization: organization.to_string(),
                    level: self.level,
                    follow: Follow::Follow,
                    template: TemplateRef {
                        id: self.id.to_string(),
                        version: self.version,
                        hash: hash_of(self),
                    },
                };
                let grant = Grant {
                    bot: b.bot.to_string(),
                    project: project.to_string(),
                    tools: b.tools.iter().map(|s| s.to_string()).collect(),
                    paths: if b.project_paths {
                        vec![project.to_string()]
                    } else {
                        Vec::new()
                    },
                    network: Vec::new(),
                    commands: b.commands.iter().map(|s| s.to_string()).collect(),
                    card_id: String::new(),
                    expires_at: 0,
                };
                (instance, grant)
            })
            .collect()
    }
}
