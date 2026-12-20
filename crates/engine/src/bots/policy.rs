#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    #[default]
    Ask,
    Small,
    Off,
}

impl Policy {
    pub const ALL: [Policy; 3] = [Policy::Ask, Policy::Small, Policy::Off];

    pub fn parse(text: &str) -> Option<Policy> {
        Policy::ALL.into_iter().find(|p| p.as_str() == text)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Policy::Ask => "ask",
            Policy::Small => "small",
            Policy::Off => "off",
        }
    }
}
