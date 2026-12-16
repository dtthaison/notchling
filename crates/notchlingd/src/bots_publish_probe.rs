use crate::bots_build_ports::{
    BuildFailure, BuildItem, ProofV1, Publish, PublishAction, PublishRequest, PublishResult,
};
use crate::bots_ops::{bad, text_of};
use crate::bots_publish::ProbePush;
use crate::switches::SwitchFlag;
use notchling_engine::bots::machine::{Detail, State};
use notchling_engine::bots::publish_text::word;
use notchling_engine::bots::BotStore;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::sync::Arc;

const LABEL: &str = "notchling:needs-you";
const FALLBACK_ORGANIZATION: &str = "probe";

pub const ACTIONS: [&str; 8] = [
    "label",
    "unlabel",
    "status_comment_create",
    "status_comment_edit",
    "child_issue",
    "push",
    "draft_pr",
    "ready",
];

pub trait ProbePort: Publish {
    fn probe_push(
        &self,
        item: &BuildItem,
        repo: &str,
        issue: u64,
        ordinal: u32,
    ) -> Result<ProbePush, BuildFailure>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub organization: String,
    pub project: String,
    pub repo: String,
}

pub trait Targets: Send + Sync {
    fn pick(&self, project: Option<&str>) -> Result<Target, &'static str>;
}

pub struct StoreTargets {
    store: Arc<BotStore>,
}

impl StoreTargets {
    pub fn new(store: Arc<BotStore>) -> StoreTargets {
        StoreTargets { store }
    }
}

impl Targets for StoreTargets {
    fn pick(&self, project: Option<&str>) -> Result<Target, &'static str> {
        let instances = self
            .store
            .list_instances(project, None)
            .map_err(|_| "publish_ledger")?;
        let mut found: Vec<Target> = Vec::new();
        for instance in instances {
            if found.iter().any(|t| t.project == instance.project) {
                continue;
            }
            let Ok(Some(row)) = self.store.project_repo(&instance.project) else {
                continue;
            };
            found.push(Target {
                organization: instance.organization,
                project: instance.project,
                repo: row.repo,
            });
        }
        match found.len() {
            0 => Err("no_project"),
            1 => Ok(found.remove(0)),
            _ => Err("which_project"),
        }
    }
}

pub struct PublishProbe {
    port: Arc<dyn ProbePort>,
    targets: Arc<dyn Targets>,
    switch: Arc<SwitchFlag>,
}

fn proof(item: &str, issue: u64, base: &str, head: &str) -> Result<ProofV1, BuildFailure> {
    serde_json::from_value(json!({
        "item": item, "issue": issue, "spec": {"sha256": "probe"}, "base": base, "head": head,
        "commits": [{"sha": head, "role": "test"}],
        "checks": [], "zone": {"result": "pass", "protected": []},
        "scope": {"files": 1, "lines": 1},
        "review": {"model": "probe", "verdict": "merge", "rounds": 1,
                   "findings": {"must": 0, "should": 0}},
        "writer": {"tool": "probe", "model": "probe", "effort": "none", "runs": 1,
                   "stepUp": false},
        "cost": {"units": 0.0, "tokens": 0}, "outputs": []
    }))
    .map_err(|_| BuildFailure {
        reason: "bad_probe_proof",
    })
}

impl PublishProbe {
    pub fn new(
        port: Arc<dyn ProbePort>,
        targets: Arc<dyn Targets>,
        switch: Arc<SwitchFlag>,
    ) -> PublishProbe {
        PublishProbe {
            port,
            targets,
            switch,
        }
    }

    pub fn target(&self, project: &str) -> Result<Target, &'static str> {
        self.targets.pick(Some(project))
    }

    pub fn call(&self, args: &Value) -> Result<Value, ApiError> {
        self.switch.check()?;
        let usage =
            "bots.publish.probe takes {\"issue\": number, \"live\": bool, \"project\": text}";
        let issue = args
            .get("issue")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0 && i64::try_from(*n).is_ok())
            .ok_or_else(|| bad(usage))?;
        let live = match args.get("live") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(live)) => *live,
            Some(_) => return Err(bad(usage)),
        };
        let wanted = text_of(args, "project");
        let target = self.targets.pick(wanted);
        if !live {
            let (project, repo) = match &target {
                Ok(t) => (Some(t.project.as_str()), Some(t.repo.as_str())),
                Err(_) => (None, None),
            };
            return Ok(json!({
                "live": false, "issue": issue, "project": project, "repo": repo,
                "actions": ACTIONS, "acted": false,
            }));
        }
        let target = target.map_err(|reason| {
            bad("There is no single project with a repository for this probe.").with_reason(reason)
        })?;
        let results = self.live(&target, issue);
        let ok = results.iter().all(|r| r["ok"] == true) && results.len() == ACTIONS.len();
        Ok(json!({
            "live": true, "issue": issue, "project": target.project, "repo": target.repo,
            "results": results, "ok": ok,
        }))
    }

    fn live(&self, target: &Target, issue: u64) -> Vec<Value> {
        let organization = if target.organization.is_empty() {
            FALLBACK_ORGANIZATION.to_string()
        } else {
            target.organization.clone()
        };
        let item = BuildItem {
            organization,
            project: target.project.clone(),
            item: format!("probe-{issue}"),
            run: None,
        };
        let request = |action: PublishAction, ordinal: u32| PublishRequest {
            item: item.clone(),
            repo: target.repo.clone(),
            state: State::Building,
            attempt: 1,
            step: Detail::Writing,
            ordinal: Some(ordinal),
            action,
        };
        let mut results = Vec::new();
        let mut pushed: Option<ProbePush> = None;
        let mut draft: Option<u64> = None;
        for (index, name) in ACTIONS.iter().enumerate() {
            let ordinal = index as u32 + 1;
            let outcome: Result<PublishResult, BuildFailure> = match *name {
                "label" => self.port.publish(request(
                    PublishAction::Label {
                        number: issue,
                        label: LABEL.into(),
                    },
                    ordinal,
                )),
                "unlabel" => self.port.publish(request(
                    PublishAction::Unlabel {
                        number: issue,
                        label: LABEL.into(),
                    },
                    ordinal,
                )),
                "status_comment_create" | "status_comment_edit" => {
                    let key = if *name == "status_comment_create" {
                        "bots-publish-probe-comment"
                    } else {
                        "bots-publish-probe-updated"
                    };
                    self.port.publish(request(
                        PublishAction::Comment {
                            number: issue,
                            body: word(key).into(),
                        },
                        ordinal,
                    ))
                }
                "child_issue" => self.port.publish(request(
                    PublishAction::Child {
                        parent: issue,
                        title: word("bots-publish-probe-title").into(),
                        body: word("bots-publish-probe-file").into(),
                    },
                    ordinal,
                )),
                "push" => self
                    .port
                    .probe_push(&item, &target.repo, issue, ordinal)
                    .map(|p| {
                        let sha = p.sha.clone();
                        pushed = Some(p);
                        PublishResult {
                            sha: Some(sha),
                            number: None,
                            url: None,
                        }
                    }),
                "draft_pr" => match &pushed {
                    None => Err(BuildFailure {
                        reason: "no_probe_push",
                    }),
                    Some(p) => proof(&item.item, issue, &p.base, &p.sha).and_then(|proof| {
                        self.port.publish(request(
                            PublishAction::DraftPr {
                                branch: p.branch.clone(),
                                title: word("bots-publish-probe-title").into(),
                                proof: Box::new(proof),
                            },
                            ordinal,
                        ))
                    }),
                },
                _ => match draft {
                    None => Err(BuildFailure {
                        reason: "no_probe_draft",
                    }),
                    Some(number) => self
                        .port
                        .publish(request(PublishAction::Ready { number }, ordinal)),
                },
            };
            match outcome {
                Ok(result) => {
                    if *name == "draft_pr" {
                        draft = result.number;
                    }
                    results.push(json!({
                        "action": name, "ok": true,
                        "number": result.number, "url": result.url,
                    }));
                }
                Err(failure) => {
                    results.push(json!({"action": name, "ok": false, "reason": failure.reason}));
                    break;
                }
            }
        }
        results
    }
}

#[cfg(test)]
#[path = "bots_publish_probe_tests.rs"]
pub(crate) mod tests;
