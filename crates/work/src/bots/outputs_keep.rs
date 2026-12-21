use std::collections::{HashMap, HashSet};

use super::outputs::{parse_id, OutputError, OutputStore};
use super::outputs_scan::{IMAGE_KIND, VIDEO_KIND};
use super::store::BotStore;

pub const DAY_MS: i64 = 86_400_000;
pub const RETENTION_MS: i64 = 30 * DAY_MS;
pub const IMAGE_RETENTION_MS: i64 = 14 * DAY_MS;
pub const VIDEO_RETENTION_MS: i64 = 7 * DAY_MS;
pub const PROJECT_QUOTA: u64 = 2 * 1024 * 1024 * 1024;
pub const TOTAL_QUOTA: u64 = 10 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keep {
    pub retention_ms: i64,
    pub image_ms: i64,
    pub video_ms: i64,
    pub project_quota: u64,
    pub total_quota: u64,
}

impl Keep {
    pub const fn standard() -> Keep {
        Keep {
            retention_ms: RETENTION_MS,
            image_ms: IMAGE_RETENTION_MS,
            video_ms: VIDEO_RETENTION_MS,
            project_quota: PROJECT_QUOTA,
            total_quota: TOTAL_QUOTA,
        }
    }

    pub fn retention_of(&self, kind: &str) -> i64 {
        match kind {
            IMAGE_KIND => self.image_ms,
            VIDEO_KIND => self.video_ms,
            _ => self.retention_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub expired: u32,
    pub trimmed: u32,
}

struct Live {
    n: i64,
    sha: String,
    size: u64,
    project: String,
    pinned: bool,
}

fn usage(rows: &[&Live], gone: &HashSet<i64>) -> u64 {
    let mut seen: HashMap<&str, u64> = HashMap::new();
    for row in rows.iter().filter(|r| !gone.contains(&r.n)) {
        seen.insert(row.sha.as_str(), row.size);
    }
    seen.values().sum()
}

fn trim(rows: &[&Live], quota: u64, gone: &mut HashSet<i64>) {
    while usage(rows, gone) > quota {
        let Some(oldest) = rows.iter().find(|r| !r.pinned && !gone.contains(&r.n)) else {
            break;
        };
        gone.insert(oldest.n);
    }
}

impl OutputStore {
    pub fn sweep(&self, store: &BotStore, now: i64, keep: &Keep) -> Result<Swept, OutputError> {
        let db = store.lock();
        let named: HashSet<i64> = {
            let mut query = db.prepare(
                "SELECT preview FROM bot_outputs
                 WHERE pinned = 1 AND removed_ms IS NULL AND preview IS NOT NULL",
            )?;
            let rows = query.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
                .iter()
                .filter_map(|id| parse_id(id))
                .collect()
        };
        let expired: Vec<i64> = {
            let mut query = db.prepare(
                "SELECT o.n, o.kind,
                        CASE WHEN w.id IS NULL THEN o.created_ms
                             WHEN w.state IN ('done', 'closed')
                                 THEN COALESCE(w.closed_ms, w.updated_ms) END
                 FROM bot_outputs o LEFT JOIN work_items w ON w.id = o.item
                 WHERE o.removed_ms IS NULL AND o.pinned = 0
                 ORDER BY o.n",
            )?;
            let rows = query.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|(n, kind, basis)| {
                    !named.contains(n)
                        && basis.is_some_and(|at| at <= now.saturating_sub(keep.retention_of(kind)))
                })
                .map(|(n, _, _)| n)
                .collect()
        };
        let mut swept = Swept::default();
        for n in &expired {
            if self.remove_row(&db, *n, now)? {
                swept.expired += 1;
            }
        }
        let live: Vec<Live> = {
            let mut query = db.prepare(
                "SELECT n, sha, size, project, pinned FROM bot_outputs
                 WHERE removed_ms IS NULL ORDER BY created_ms, n",
            )?;
            let rows = query.query_map([], |r| {
                Ok(Live {
                    n: r.get(0)?,
                    sha: r.get(1)?,
                    size: r.get::<_, i64>(2)?.max(0) as u64,
                    project: r.get(3)?,
                    pinned: r.get::<_, bool>(4)? || named.contains(&r.get::<_, i64>(0)?),
                })
            })?;
            rows.collect::<Result<_, _>>()?
        };
        let mut gone: HashSet<i64> = HashSet::new();
        let mut projects: Vec<&str> = live.iter().map(|r| r.project.as_str()).collect();
        projects.sort_unstable();
        projects.dedup();
        for project in projects {
            let scope: Vec<&Live> = live.iter().filter(|r| r.project == project).collect();
            trim(&scope, keep.project_quota, &mut gone);
        }
        let all: Vec<&Live> = live.iter().collect();
        trim(&all, keep.total_quota, &mut gone);
        let mut order: Vec<&Live> = live.iter().filter(|r| gone.contains(&r.n)).collect();
        order.sort_by_key(|r| r.n);
        for row in order {
            if self.remove_row(&db, row.n, now)? {
                swept.trimmed += 1;
            }
        }
        Ok(swept)
    }
}
