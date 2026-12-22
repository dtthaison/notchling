use crate::daemon_wiring::{Ops, Wired};
use crate::git_ops::Folders;
use crate::identity::Identifier;
use crate::layout::Layout;
use crate::reads_ops::ReadsOps;
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub(super) struct Parts<'a> {
    pub wired: &'a Wired,
    pub layout: &'a Layout,
    pub sessions: &'a Arc<Mutex<Value>>,
    pub identity: &'a Arc<Identifier>,
    pub reads: &'a Arc<ReadsOps>,
    pub folders: &'a Folders,
}

macro_rules! areas {
    ($($area:ident),* $(,)?) => {
        $(mod $area;)*
        const AREAS: &[fn(Ops, &Parts) -> Ops] = &[$($area::wire),*];
        #[cfg(test)]
        const AREA_NAMES: &[&str] = &[$(stringify!($area)),*];
    };
}

areas! {
    system,
    accounts,
    inbox,
    settings,
    cluster,
    sessions,
    mac,
    phase8,
    activity,
}

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    AREAS.iter().fold(ops, |ops, area| area(ops, parts))
}

#[cfg(test)]
#[path = "../groups_tests.rs"]
mod tests;
