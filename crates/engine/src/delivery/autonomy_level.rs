use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    #[default]
    Ask,
    Tiered,
    Full,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Ask, Level::Tiered, Level::Full];

    pub fn parse(text: &str) -> Option<Level> {
        match text.trim().to_ascii_lowercase().as_str() {
            "ask" => Some(Level::Ask),
            "tiered" => Some(Level::Tiered),
            "full" => Some(Level::Full),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Ask => "ask",
            Level::Tiered => "tiered",
            Level::Full => "full",
        }
    }
}
