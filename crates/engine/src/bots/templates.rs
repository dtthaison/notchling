use sha2::{Digest, Sha256};

use super::model::{Follow, Grant, Instance, Level, TemplateRef};

pub struct BotSpec {
    pub bot: &'static str,
    pub recipe: &'static str,
    pub tools: &'static [&'static str],
    pub commands: &'static [&'static str],
}

pub struct Template {
    pub id: &'static str,
    pub version: u32,
    pub level: Level,
    pub bots: &'static [BotSpec],
}

pub const GRANT_TTL_MS: i64 = 30 * 86_400_000;

const REVIEWER: BotSpec = BotSpec {
    bot: "reviewer",
    recipe: "review",
    tools: &["Read", "Grep", "Glob"],
    commands: &[
        "notchling work note",
        "notchling work report",
        "notchling work propose",
    ],
};
const PLANNER: BotSpec = BotSpec {
    bot: "planner",
    recipe: "plan",
    tools: &["Read", "Grep", "Glob"],
    commands: &[
        "notchling work task",
        "notchling work note",
        "notchling work report",
        "notchling work propose",
    ],
};
const BUILDER: BotSpec = BotSpec {
    bot: "builder",
    recipe: "build",
    tools: &["Read", "Grep", "Glob", "Edit", "Write"],
    commands: &[
        "notchling work task",
        "notchling work note",
        "notchling work report",
    ],
};
const SCOUT: BotSpec = BotSpec {
    bot: "scout",
    recipe: "scout",
    tools: &["Read", "Grep", "Glob"],
    commands: &["notchling work note", "notchling work propose"],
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
        bots: &[PLANNER, BUILDER, REVIEWER, SCOUT],
    },
];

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

impl Template {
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
                    paths: vec![project.to_string()],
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
