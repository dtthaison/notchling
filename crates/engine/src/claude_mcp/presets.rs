use super::spec::{Kind, Scope, Spec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub sign_in: bool,
}

pub const PRESETS: [Preset; 5] = [
    Preset {
        id: "notion",
        name: "notion",
        url: "https://mcp.notion.com/mcp",
        sign_in: true,
    },
    Preset {
        id: "linear",
        name: "linear",
        url: "https://mcp.linear.app/mcp",
        sign_in: true,
    },
    Preset {
        id: "sentry",
        name: "sentry",
        url: "https://mcp.sentry.dev/mcp",
        sign_in: true,
    },
    Preset {
        id: "atlassian",
        name: "atlassian",
        url: "https://mcp.atlassian.com/v2/mcp",
        sign_in: true,
    },
    Preset {
        id: "asana",
        name: "asana",
        url: "https://mcp.asana.com/v2/mcp",
        sign_in: true,
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

impl Preset {
    pub fn spec(&self, scope: Scope) -> Spec {
        Spec {
            name: self.name.to_string(),
            kind: Kind::Http,
            command: None,
            args: Vec::new(),
            url: Some(self.url.to_string()),
            env: Vec::new(),
            headers: Vec::new(),
            scope,
        }
    }
}
