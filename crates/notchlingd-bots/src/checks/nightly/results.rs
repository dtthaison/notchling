use super::{remote::Fleet, store::Run, worker::MAX_FINDINGS};
use crate::checks_ops::ChecksOps;
use notchling_cluster::blob;
use notchling_engine::bridge::net::crypto::base64_decode;
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::last_runs::LastRun;
use notchling_work::checks::ledger::{Example, Hit, Source, DAY_MS};
use notchling_work::checks::nightly::{Finding, MAX_CRASH, MAX_CRASHES, SET};
use serde_json::{json, Value};
use std::path::Path;

fn crash(fleet: &dyn Fleet, run: &Run, hash: &str) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    for _ in 0..MAX_CRASH.div_ceil(blob::CHUNK) {
        let reply = fleet.call(
            &run.node,
            json!({"job":run.job,"crash":hash,"offset":data.len()}),
        )?;
        let size = usize::try_from(reply["size"].as_u64()?).ok()?;
        let block = base64_decode(reply["data"].as_str()?)?;
        if size > MAX_CRASH || block.len() > blob::CHUNK || data.len() + block.len() > size {
            return None;
        }
        data.extend(block);
        if data.len() == size {
            return (sha256_hex(&data) == hash).then_some(data);
        }
    }
    None
}

fn keep(data: &Path, job: &str, hash: &str, bytes: &[u8]) -> Option<()> {
    if !notchling_engine::text::safe_name(job) || sha256_hex(bytes) != hash {
        return None;
    }
    let mut path = data.to_owned();
    for name in ["checks", "runs", job, "crashes"] {
        path.push(name);
        ensure_private_dir(&path).ok()?;
        if !path.symlink_metadata().ok()?.is_dir() {
            return None;
        }
    }
    write_private_no_follow(&path.join(hash), bytes).ok()
}

fn verified(run: &Run, reply: &Value) -> Option<(LastRun, Vec<Finding>)> {
    let result: LastRun = serde_json::from_value(reply["result"].clone()).ok()?;
    let findings: Vec<Finding> = serde_json::from_value(reply["findings"].clone()).ok()?;
    let verdict = |s: &str| matches!(s, "pass" | "fail" | "timeout" | "error" | "skipped");
    if !verdict(&result.verdict)
        || result.hash != run.hash
        || result.steps.len() != run.steps.len()
        || !result
            .steps
            .iter()
            .zip(&run.steps)
            .all(|(s, id)| s.id == *id && verdict(&s.verdict))
        || findings.len() > MAX_FINDINGS
        || findings.iter().any(|f| f.print().is_none())
        || findings
            .iter()
            .filter(|f| matches!(f, Finding::Fuzz { .. }))
            .count()
            > MAX_CRASHES
    {
        return None;
    }
    Some((result, findings))
}

impl ChecksOps {
    pub(super) fn gather(&self, fleet: &dyn Fleet) {
        let Some(store) = &self.nightly.store else {
            return;
        };
        let Ok(rows) = store.pending() else { return };
        let now = (self.clock)();
        for mut run in rows {
            if now.saturating_sub(run.started_ms) >= DAY_MS {
                run.state = "lost".into();
            } else {
                let root = Path::new(&run.project);
                if !self
                    .nightly
                    .scope(root)
                    .is_ok_and(|s| s.org == run.organization && s.repo == run.repo)
                    || fleet.organization(&run.machine).as_deref() != Some(&run.organization)
                    || !fleet.verify(&run.machine, &run.node)
                {
                    continue;
                }
                let Some(reply) = fleet.call(&run.node, json!({"job":run.job})) else {
                    continue;
                };
                match reply["state"].as_str() {
                    Some("running") => continue,
                    Some("finished") => {
                        let Some((mut result, findings)) = verified(&run, &reply) else {
                            continue;
                        };
                        if !self.record_findings(fleet, &run, &findings) {
                            continue;
                        }
                        result.at = self.now_iso();
                        run.state = result.verdict.clone();
                        self.sets.keep_run(&run.project, SET, result.clone());
                        run.result = Some(result);
                        run.findings = findings;
                    }
                    Some(
                        s @ ("scratch"
                        | "checkout_failed"
                        | "hash_changed"
                        | "no_sandbox"
                        | "no_network_isolation"
                        | "not_ready"
                        | "outside_window"),
                    ) => run.state = s.into(),
                    _ => run.state = "invalid_result".into(),
                }
            }
            run.finished_ms = Some(now);
            if store.finish(&run).is_ok() && run.state != "lost" {
                fleet.call(&run.node, json!({"job":run.job,"ack":true}));
            }
        }
    }

    fn record_findings(&self, fleet: &dyn Fleet, run: &Run, findings: &[Finding]) -> bool {
        let Some(store) = &self.nightly.store else {
            return false;
        };
        let Some(ledger) = &self.mistakes.ledger else {
            return false;
        };
        for finding in findings {
            let Some(print) = finding.print() else {
                return false;
            };
            let file = match finding {
                Finding::Mutant { file, .. } => Some(file.clone()),
                Finding::Fuzz { hash, .. } => {
                    let Some(bytes) = crash(fleet, run, hash) else {
                        return false;
                    };
                    if keep(&store.data, &run.job, hash, &bytes).is_none() {
                        return false;
                    }
                    None
                }
            };
            let hit = Hit {
                session: run.job.clone(),
                source: Source::Nightly,
                at_ms: run.started_ms,
                example: Example {
                    run: Some(run.job.clone()),
                    file,
                    line: None,
                },
            };
            if ledger.record_quiet(&run.project, &print, hit).is_err() {
                return false;
            }
        }
        true
    }
}
