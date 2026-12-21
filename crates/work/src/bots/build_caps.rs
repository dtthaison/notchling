use super::machine::{Detail, FIX_ATTEMPTS, STEP_UPS};

pub const NEW_PER_DAY: u32 = 4;
pub const BUILDING_AT_ONCE: u32 = 2;
pub const PRS_WAITING: u32 = 3;
pub const WRITER_RUNS: u32 = 3;
pub const WRITER_RUN_S: u64 = 1_400;
pub const CHECK_MS: u64 = 45 * 60_000;
pub const MAX_LINES: u32 = 400;
pub const MAX_FILES: u32 = 15;
pub const REVIEW_FIX_ROUNDS: u32 = 1;
pub const CI_FIX_ROUNDS: u32 = 1;
pub const BUILD_RUN_FAILURES: i64 = 3;
pub const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    pub started_today: u32,
    pub building: u32,
    pub prs_waiting: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capped {
    NewToday,
    Building,
    PrsWaiting,
}

pub fn admit_new(load: &Load) -> Result<(), Capped> {
    if load.started_today >= NEW_PER_DAY {
        Err(Capped::NewToday)
    } else if load.building >= BUILDING_AT_ONCE {
        Err(Capped::Building)
    } else if load.prs_waiting >= PRS_WAITING {
        Err(Capped::PrsWaiting)
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixStep {
    Fix,
    StepUp,
    Stuck,
}

impl FixStep {
    pub fn detail(self) -> Option<Detail> {
        match self {
            FixStep::Fix => Some(Detail::Fixing),
            FixStep::StepUp => Some(Detail::StepUp),
            FixStep::Stuck => None,
        }
    }
}

pub fn next_fix(fix_rounds: u32, step_ups: u32, writer_runs: u32) -> FixStep {
    if fix_rounds < FIX_ATTEMPTS && writer_runs < WRITER_RUNS {
        FixStep::Fix
    } else if step_ups < STEP_UPS {
        FixStep::StepUp
    } else {
        FixStep::Stuck
    }
}

pub fn may_write(writer_runs: u32) -> bool {
    writer_runs < WRITER_RUNS
}

pub fn checks_spent(check_ms: u64) -> bool {
    check_ms >= CHECK_MS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub files: u32,
    pub lines: u32,
}

impl Scope {
    pub fn fits(self) -> bool {
        self.files <= MAX_FILES && self.lines <= MAX_LINES
    }
}

pub fn inside(path: &str, where_: &[String], adds: &[String]) -> bool {
    if path.starts_with("changes/") {
        return true;
    }
    let under = |root: &String| {
        let root = root.trim_end_matches('/');
        path == root || path.strip_prefix(root).is_some_and(|r| r.starts_with('/'))
    };
    where_.iter().any(under) || adds.iter().any(under)
}

pub fn docs_only(paths: &[String]) -> bool {
    !paths.is_empty()
        && paths
            .iter()
            .all(|p| p.ends_with(".md") || p.starts_with("docs/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_stop_new_work_in_order() {
        let ok = Load::default();
        assert_eq!(admit_new(&ok), Ok(()));
        let day = Load {
            started_today: 4,
            ..ok
        };
        assert_eq!(admit_new(&day), Err(Capped::NewToday));
        let two = Load { building: 2, ..ok };
        assert_eq!(admit_new(&two), Err(Capped::Building));
        let waiting = Load {
            prs_waiting: 3,
            ..ok
        };
        assert_eq!(admit_new(&waiting), Err(Capped::PrsWaiting));
        assert_eq!(
            admit_new(&Load {
                started_today: 3,
                building: 1,
                prs_waiting: 2
            }),
            Ok(())
        );
    }

    #[test]
    fn two_failed_fixes_give_one_step_up_then_stuck() {
        assert_eq!(next_fix(0, 0, 1), FixStep::Fix);
        assert_eq!(next_fix(1, 0, 2), FixStep::Fix);
        assert_eq!(next_fix(2, 0, 3), FixStep::StepUp);
        assert_eq!(next_fix(2, 1, 4), FixStep::Stuck);
    }

    #[test]
    fn writer_runs_are_capped_at_three() {
        assert!(may_write(2));
        assert!(!may_write(3));
        assert_eq!(next_fix(1, 0, 3), FixStep::StepUp);
    }

    #[test]
    fn scope_is_400_lines_and_15_files() {
        assert!(Scope {
            files: 15,
            lines: 400
        }
        .fits());
        assert!(!Scope {
            files: 16,
            lines: 10
        }
        .fits());
        assert!(!Scope {
            files: 1,
            lines: 401
        }
        .fits());
    }

    #[test]
    fn paths_must_sit_inside_where_adds_or_changes() {
        let w = vec!["crates/engine/".to_string()];
        let a = vec!["docs/x.md".to_string()];
        assert!(inside("crates/engine/src/a.rs", &w, &a));
        assert!(inside("docs/x.md", &w, &a));
        assert!(inside("changes/1.md", &w, &a));
        assert!(!inside("crates/engine2/a.rs", &w, &a));
        assert!(!inside("tools/x.py", &w, &a));
    }

    #[test]
    fn docs_only_needs_every_path_to_be_docs() {
        assert!(docs_only(&["docs/a.txt".into(), "README.md".into()]));
        assert!(!docs_only(&["docs/a.md".into(), "src/a.rs".into()]));
        assert!(!docs_only(&[]));
    }

    #[test]
    fn checks_budget_is_45_minutes() {
        assert!(!checks_spent(CHECK_MS - 1));
        assert!(checks_spent(CHECK_MS));
    }
}
