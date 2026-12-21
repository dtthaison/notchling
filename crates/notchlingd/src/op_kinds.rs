use notchling_local_api::OpHome;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    Kind(&'static str),
    Called,
    Quiet,
}

pub struct Family {
    pub homes: &'static [(&'static str, Home)],
    pub reads_by_agents: &'static [&'static str],
    pub own_quiet: &'static [&'static str],
    pub never_quiet: &'static [&'static str],
    pub reads: &'static [&'static str],
    pub acts: &'static [&'static str],
}

impl Family {
    pub const NONE: Family = Family {
        homes: &[],
        reads_by_agents: &[],
        own_quiet: &[],
        never_quiet: &[],
        reads: &[],
        acts: &[],
    };
}

macro_rules! families {
    ($($family:ident),* $(,)?) => {
        $(mod $family;)*
        #[cfg(test)]
        pub const FAMILY_NAMES: &[&str] = &[$(stringify!($family)),*];
        pub const FAMILIES: &[&Family] = &[$(&$family::FAMILY),*];
    };
}

families! {
    accounts,
    agent,
    agy,
    app_update,
    ask,
    bots,
    bots_channel,
    bots_media,
    bots_memory,
    bots_page,
    bots_personal,
    bots_review,
    bots_secret,
    bots_skill,
    bots_soul,
    bots_verify,
    bridge,
    checks,
    claude,
    cluster,
    codex,
    consent,
    cost,
    delegate,
    delivery,
    embed,
    git,
    github,
    inbox,
    install,
    jobs,
    lanes,
    log,
    machines,
    organizations,
    other,
    outbox,
    outputs,
    projects,
    providers,
    release,
    session,
    sessions,
    settings,
    shells,
    vault,
    versions,
    work,
}

pub fn homes() -> &'static [(&'static str, Home)] {
    static ALL: OnceLock<Vec<(&'static str, Home)>> = OnceLock::new();
    ALL.get_or_init(|| {
        FAMILIES
            .iter()
            .flat_map(|f| f.homes.iter().copied())
            .collect()
    })
}

pub fn family_lists(pick: fn(&Family) -> &'static [&'static str]) -> Vec<&'static str> {
    FAMILIES
        .iter()
        .flat_map(|f| pick(f).iter().copied())
        .collect()
}

pub fn home(op: &str) -> OpHome {
    match homes().iter().find(|(name, _)| *name == op) {
        Some((_, Home::Kind(_))) => OpHome::Kind,
        Some((_, Home::Quiet)) => OpHome::Quiet,
        _ => OpHome::Called,
    }
}

pub fn known_ops() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| homes().iter().map(|(name, _)| *name).collect())
}

#[cfg(test)]
#[path = "op_kinds_tests.rs"]
mod tests;
