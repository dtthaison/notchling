use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::bots::marks::{Mark, MarkKind};
use notchling_work::bots::placement::place;

use crate::bots_checks_here::MacChecks;
use crate::bots_ops::{store_error, BotsOps};

const KNOWN_MS: i64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChecksAt {
    Machine,
    ThisMac,
    None,
}

impl ChecksAt {
    pub fn words(self, missing: &[&str]) -> String {
        match self {
            Self::Machine => t::bots::checks_run_machine().to_string(),
            Self::ThisMac => t::bots::checks_run_here().to_string(),
            Self::None if missing.is_empty() => t::bots::checks_no_machine().to_string(),
            Self::None => t::bots::checks_here_lacks(&missing.join(", ")),
        }
    }
}

struct Known {
    read_ms: i64,
    marks: Vec<Mark>,
    at: ChecksAt,
}

#[derive(Default)]
pub(crate) struct ChecksPlace {
    here: OnceLock<Arc<MacChecks>>,
    known: Mutex<HashMap<String, Known>>,
}

impl BotsOps {
    pub fn bind_checks_here(&self, checks: Arc<MacChecks>) {
        let _ = self.place.here.set(checks);
    }

    pub(crate) fn checks_run_here(&self) -> bool {
        self.place.here.get().is_some_and(|here| here.ready())
    }

    pub(crate) fn prepares_here(&self, item: &str) -> bool {
        let here = self.place.here.get();
        here.is_some_and(|here| here.prepares(item))
    }

    pub(crate) fn checks_lack(&self, at: ChecksAt) -> Vec<&'static str> {
        let here = self.place.here.get().filter(|_| at == ChecksAt::None);
        here.map(|here| here.missing()).unwrap_or_default()
    }

    pub(crate) fn checks_at(&self, organization: &str) -> Result<ChecksAt, ApiError> {
        let marks = self.store.marks(organization).map_err(store_error)?;
        let now = (self.now)();
        let known = || self.place.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(last) = known().get(organization) {
            if last.marks == marks && (0..KNOWN_MS).contains(&(now - last.read_ms)) {
                return Ok(last.at);
            }
        }
        let machines = self
            .checks
            .get()
            .filter(|_| marks.iter().any(|m| m.kind == MarkKind::Checks))
            .map(|c| c.machines(organization))
            .unwrap_or_default();
        let placed = place(MarkKind::Checks, &marks, &machines, &["runner"], None);
        let at = match placed.node {
            Some(_) => ChecksAt::Machine,
            None if self.checks_run_here() => ChecksAt::ThisMac,
            None => ChecksAt::None,
        };
        known().insert(
            organization.to_string(),
            Known {
                read_ms: now,
                marks,
                at,
            },
        );
        Ok(at)
    }
}
