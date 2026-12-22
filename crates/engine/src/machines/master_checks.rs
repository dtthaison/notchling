#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckKind {
    Encrypted,
    SameHome,
    Space,
    Tools,
}

impl CheckKind {
    pub const ALL: [CheckKind; 4] = [
        CheckKind::Encrypted,
        CheckKind::SameHome,
        CheckKind::Space,
        CheckKind::Tools,
    ];

    pub fn key(self) -> &'static str {
        match self {
            CheckKind::Encrypted => "encrypted",
            CheckKind::SameHome => "home",
            CheckKind::Space => "space",
            CheckKind::Tools => "tools",
        }
    }

    pub fn from_key(key: &str) -> Option<CheckKind> {
        CheckKind::ALL.into_iter().find(|k| k.key() == key)
    }
}

pub type Checks = Vec<(CheckKind, Result<String, String>)>;
