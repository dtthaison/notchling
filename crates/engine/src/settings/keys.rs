use super::agents::Access;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Int,
    Double,
    String,
    StringList,
    Dict,
    Json,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fallback {
    None,
    Bool(bool),
    Int(i64),
    Double(f64),
    Str(&'static str),
    List(&'static [&'static str]),
    Empty,
}

#[derive(Clone, Copy, Debug)]
pub struct KeySpec {
    pub name: &'static str,
    pub kind: Kind,
    pub default: Fallback,
    pub allowed: &'static [&'static str],
    pub from_awake: bool,
    pub doc: &'static str,
    pub range: Option<(i64, i64)>,
    pub access: Access,
    pub title: &'static str,
    pub about: &'static str,
    pub why: &'static str,
    pub needs: &'static str,
}

impl KeySpec {
    pub fn default_value(&self) -> Option<Value> {
        match (self.default, self.kind) {
            (Fallback::None, _) => None,
            (Fallback::Bool(b), _) => Some(json!(b)),
            (Fallback::Int(n), _) => Some(json!(n)),
            (Fallback::Double(n), _) => Some(json!(n)),
            (Fallback::Str(s), _) => Some(json!(s)),
            (Fallback::List(items), _) => Some(json!(items)),
            (Fallback::Empty, Kind::StringList) => Some(json!([])),
            (Fallback::Empty, _) => Some(json!({})),
        }
    }
}

impl KeySpec {
    pub fn normalize(&self, value: Value) -> Value {
        let Some((low, high)) = self.range else {
            return value;
        };
        if let Some(n) = value.as_i64() {
            json!(n.clamp(low, high))
        } else if value.is_u64() {
            json!(high)
        } else {
            value
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            Kind::Bool => value.is_boolean(),
            Kind::Int => value.is_i64() || value.is_u64(),
            Kind::Double => value.is_number(),
            Kind::String => value
                .as_str()
                .is_some_and(|s| self.allowed.is_empty() || self.allowed.contains(&s)),
            Kind::StringList => value.as_array().is_some_and(|a| {
                a.iter().all(Value::is_string)
                    && (self.allowed.is_empty()
                        || (a
                            .iter()
                            .all(|v| v.as_str().is_some_and(|s| self.allowed.contains(&s)))
                            && a.iter().enumerate().all(|(i, v)| !a[..i].contains(v))))
            }),
            Kind::Dict => value.is_object(),
            Kind::Json => !value.is_null(),
            Kind::Any => true,
        }
    }
}

const fn key(
    name: &'static str,
    kind: Kind,
    default: Fallback,
    from_awake: bool,
    doc: &'static str,
) -> KeySpec {
    KeySpec {
        name,
        kind,
        default,
        allowed: &[],
        from_awake,
        doc,
        range: None,
        access: Access::Unset,
        title: "",
        about: "",
        why: "",
        needs: "",
    }
}

impl KeySpec {
    const fn allowed(mut self, allowed: &'static [&'static str]) -> KeySpec {
        self.allowed = allowed;
        self
    }

    const fn needs(mut self, other: &'static str) -> KeySpec {
        self.needs = other;
        self
    }

    const fn ranged(mut self, low: i64, high: i64) -> KeySpec {
        self.range = Some((low, high));
        self
    }

    const fn class(
        mut self,
        access: Access,
        title: &'static str,
        about: &'static str,
        why: &'static str,
    ) -> KeySpec {
        self.access = access;
        self.title = title;
        self.about = about;
        self.why = why;
        self
    }

    pub const fn free(
        self,
        title: &'static str,
        about: &'static str,
        why: &'static str,
    ) -> KeySpec {
        self.class(Access::Free, title, about, why)
    }

    pub const fn ask(self, title: &'static str, about: &'static str, why: &'static str) -> KeySpec {
        self.class(Access::Ask, title, about, why)
    }

    pub const fn never(
        self,
        title: &'static str,
        about: &'static str,
        why: &'static str,
    ) -> KeySpec {
        self.class(Access::Never, title, about, why)
    }
}

const fn choice(
    name: &'static str,
    default: &'static str,
    allowed: &'static [&'static str],
    from_awake: bool,
    doc: &'static str,
) -> KeySpec {
    KeySpec {
        name,
        kind: Kind::String,
        default: Fallback::Str(default),
        allowed,
        from_awake,
        doc,
        range: None,
        access: Access::Unset,
        title: "",
        about: "",
        why: "",
        needs: "",
    }
}

use Fallback as D;
use Kind as K;

pub const SKILLS_AUTO_UPDATE: &str = "skillsAutoUpdate";
pub const DELEGATE_CODEX: &str = "delegateCodex";
pub const DELEGATE_AGY: &str = "delegateAgy";
pub const DELEGATE_CLAUDE: &str = "delegateClaude";
pub const DELEGATE_AGENT: &str = "delegateAgent";
pub const DELEGATE_CLAUDE_ACCOUNTS: &str = "delegateClaudeAccounts";
pub const DELEGATE_CODEX_ACCOUNTS: &str = "delegateCodexAccounts";
pub const DELEGATE_AGY_ACCOUNTS: &str = "delegateAgyAccounts";
pub const DISK_MIN_FREE_FOR_WRITE: &str = "diskMinFreeForWriteGb";
pub const DISK_WARN_FREE: &str = "diskWarnFreeGb";
pub const DISK_PAUSE_FREE: &str = "diskPauseFreeGb";
pub const DISK_MAX_BUILD_FOLDERS: &str = "diskMaxBuildFolders";
pub const CARGO_JOBS_AT_ONCE: &str = "cargoJobsAtOnce";
pub const DELEGATE_KEYS: [&str; 3] = [DELEGATE_CODEX, DELEGATE_AGY, DELEGATE_CLAUDE];

pub fn frees_when_off(name: &str, value: &Value) -> bool {
    DELEGATE_KEYS.contains(&name) && value.as_bool() == Some(false)
}

macro_rules! areas {
    ($($area:ident),* $(,)?) => {
        $(mod $area;)*
        const AREAS: &[&[KeySpec]] = &[$($area::KEYS),*];
        #[cfg(test)]
        const AREA_NAMES: &[&str] = &[$(stringify!($area)),*];
    };
}

areas! {
    notch,
    accounts,
    tools,
    chat,
    updates,
    delegation,
    agent,
    github,
    disk,
    app,
    search,
    cluster,
    cost,
    vault,
    bridge,
    whats_new,
}

const fn total(areas: &[&[KeySpec]]) -> usize {
    let (mut sum, mut i) = (0, 0);
    while i < areas.len() {
        sum += areas[i].len();
        i += 1;
    }
    sum
}

const fn joined<const N: usize>(areas: &[&[KeySpec]]) -> [KeySpec; N] {
    let mut out = [areas[0][0]; N];
    let (mut at, mut i) = (0, 0);
    while i < areas.len() {
        let mut j = 0;
        while j < areas[i].len() {
            out[at] = areas[i][j];
            at += 1;
            j += 1;
        }
        i += 1;
    }
    out
}

const COUNT: usize = total(AREAS);

pub const KEYS: &[KeySpec] = &joined::<COUNT>(AREAS);

pub fn spec(name: &str) -> Option<&'static KeySpec> {
    KEYS.iter().find(|k| k.name == name)
}

pub fn awake_keys() -> impl Iterator<Item = &'static KeySpec> {
    KEYS.iter().filter(|k| k.from_awake)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "keys_search_tests.rs"]
mod search_tests;

#[cfg(test)]
#[path = "keys_semantic_tests.rs"]
mod semantic_tests;

#[cfg(test)]
#[path = "keys_area_tests.rs"]
mod area_tests;
