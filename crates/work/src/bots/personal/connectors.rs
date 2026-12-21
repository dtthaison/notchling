use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolClass {
    Read,
    ReadPrivate,
    ReadUntrusted,
    WriteOwn,
    Draft,
    Send,
    Destroy,
    Generate,
    Spend,
}

impl ToolClass {
    pub fn is_read(self) -> bool {
        matches!(
            self,
            ToolClass::Read | ToolClass::ReadPrivate | ToolClass::ReadUntrusted
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Connector {
    pub id: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub package: &'static str,
    pub secret_var: &'static str,
    pub hosts: &'static [&'static str],
    pub private: bool,
    pub read_only: bool,
    pub tools: &'static [(&'static str, ToolClass)],
}

pub const NOTION: Connector = Connector {
    id: "notion",
    program: "npx",
    args: &["-y", "--prefer-offline"],
    package: "@notionhq/notion-mcp-server@1.9.1",
    secret_var: "NOTION_TOKEN",
    hosts: &["api.notion.com"],
    private: true,
    read_only: true,
    tools: &[
        ("API-post-search", ToolClass::ReadPrivate),
        ("API-get-self", ToolClass::Read),
        ("API-retrieve-a-page", ToolClass::ReadUntrusted),
        ("API-get-block-children", ToolClass::ReadUntrusted),
        ("API-retrieve-a-database", ToolClass::ReadPrivate),
        ("API-post-database-query", ToolClass::ReadUntrusted),
        ("API-retrieve-a-comment", ToolClass::ReadUntrusted),
    ],
};

pub const GMAIL: Connector = Connector {
    id: "gmail",
    program: "npx",
    args: &["-y", "--prefer-offline"],
    package: "@gongrzhe/server-gmail-autoauth-mcp@1.1.11",
    secret_var: "GMAIL_OAUTH_TOKEN",
    hosts: &["gmail.googleapis.com", "oauth2.googleapis.com"],
    private: true,
    read_only: true,
    tools: &[
        ("search_emails", ToolClass::ReadPrivate),
        ("list_email_labels", ToolClass::ReadPrivate),
        ("read_email", ToolClass::ReadUntrusted),
    ],
};

pub const PINNED: &[Connector] = &[NOTION, GMAIL];

pub fn find(id: &str) -> Option<&'static Connector> {
    PINNED.iter().find(|c| c.id == id)
}

impl Connector {
    pub fn class(&self, tool: &str) -> ToolClass {
        self.tools
            .iter()
            .find(|(name, _)| *name == tool)
            .map_or(ToolClass::Send, |(_, class)| *class)
    }

    pub fn argv(&self) -> Vec<String> {
        self.args
            .iter()
            .map(|a| a.to_string())
            .chain(std::iter::once(self.package.to_string()))
            .collect()
    }

    pub fn listed_host(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.hosts.iter().any(|h| *h == host)
    }
}
