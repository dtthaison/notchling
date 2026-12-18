use serde::Serialize;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeErrorKind {
    NotFound,
    Denied,
    RateLimited,
    Unavailable,
    Invalid,
}

impl ForgeErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            ForgeErrorKind::NotFound => "not_found",
            ForgeErrorKind::Denied => "denied",
            ForgeErrorKind::RateLimited => "rate_limited",
            ForgeErrorKind::Unavailable => "unavailable",
            ForgeErrorKind::Invalid => "invalid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ForgeError {
    pub kind: ForgeErrorKind,
    pub message: String,
}

impl ForgeError {
    pub fn new(kind: ForgeErrorKind, message: impl Into<String>) -> ForgeError {
        ForgeError {
            kind,
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> ForgeError {
        ForgeError::new(ForgeErrorKind::NotFound, message)
    }

    pub fn denied(message: impl Into<String>) -> ForgeError {
        ForgeError::new(ForgeErrorKind::Denied, message)
    }

    pub fn rate_limited(message: impl Into<String>) -> ForgeError {
        ForgeError::new(ForgeErrorKind::RateLimited, message)
    }

    pub fn unavailable(message: impl Into<String>) -> ForgeError {
        ForgeError::new(ForgeErrorKind::Unavailable, message)
    }

    pub fn invalid(message: impl Into<String>) -> ForgeError {
        ForgeError::new(ForgeErrorKind::Invalid, message)
    }

    pub fn code(&self) -> &'static str {
        self.kind.code()
    }
}

impl fmt::Display for ForgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ForgeError {}
